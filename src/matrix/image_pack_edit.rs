//! Writes room packs (`im.ponies.room_emotes`) and the packs enabled in every room. Each write
//! reads the event first and changes only its own part, and a failed read writes nothing.

use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::events::StaticEventContent as _;
use matrix_sdk::ruma::{OwnedMxcUri, OwnedRoomId, RoomId};
use matrix_sdk::{Client, Room};

use super::state_fetch::{fetch_key, Fetched};
use crate::domain::image_packs::{
    EmoteRoomsEventContent, ImagePackRoomsEventContent, PackImage, RoomImagePackEventContent,
};

// Each edit writes the whole event back, so concurrent edits would lose one.
static EDIT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub(crate) async fn can_edit_room_pack(room: &Room) -> bool {
    room.power_levels_or_default().await.user_can_send_state(
        room.own_user_id(),
        StateEventType::from(RoomImagePackEventContent::TYPE),
    )
}

// Reads from the homeserver, not the store, and returns an empty pack if absent.
async fn current_pack(room: &Room, state_key: &str) -> Result<RoomImagePackEventContent, String> {
    match fetch_key::<RoomImagePackEventContent>(room, state_key).await {
        Fetched::Present(content) => Ok(content),
        Fetched::Absent => Ok(RoomImagePackEventContent::default()),
        Fetched::Unknown => Err("the room pack is not known".to_owned()),
    }
}

/// `change` returns `false` when it changed nothing, and then nothing is written.
pub(crate) async fn edit_room_pack(
    room: &Room,
    state_key: &str,
    change: impl FnOnce(&mut std::collections::BTreeMap<String, PackImage>) -> bool,
) -> Result<(), String> {
    let _edit = EDIT.lock().await;
    let mut content = current_pack(room, state_key).await?;
    if !change(&mut content.images) {
        return Ok(());
    }
    room.send_state_event_for_key(&state_key.to_owned(), content)
        .await
        .map_err(|error| crate::domain::error_text::Failure::from(error).to_string())?;
    super::image_packs::forget(room.room_id());
    Ok(())
}

pub(crate) async fn remove_room_image(
    room: &Room,
    state_key: &str,
    url: &OwnedMxcUri,
) -> Result<(), String> {
    edit_room_pack(room, state_key, |images| {
        let before = images.len();
        images.retain(|_, image| &image.url != url);
        images.len() != before
    })
    .await
}

/// Merges `im.ponies.emote_rooms` and the stable `m.image_pack.rooms`, deduplicated, as (room ID,
/// state key).
pub(crate) async fn packs_on_everywhere(client: &Client) -> Vec<(OwnedRoomId, String)> {
    let mut out: Vec<(OwnedRoomId, String)> = Vec::new();
    let account = client.account();
    if let Ok(Some(raw)) = account
        .account_data::<EmoteRoomsEventContent>()
        .await
        .inspect_err(|error| tracing::warn!(%error, "failed to load packs enabled in all rooms"))
    {
        if let Ok(content) = raw
            .deserialize()
            .inspect_err(|error| tracing::warn!(%error, "packs enabled in all rooms invalid"))
        {
            for (room_id, keys) in content.rooms {
                out.extend(keys.into_keys().map(|key| (room_id.clone(), key)));
            }
        }
    }
    if let Ok(Some(raw)) = account
        .account_data::<ImagePackRoomsEventContent>()
        .await
        .inspect_err(
            |error| tracing::warn!(%error, "failed to load stable packs enabled in all rooms"),
        )
    {
        if let Ok(content) = raw.deserialize().inspect_err(
            |error| tracing::warn!(%error, "stable packs enabled in all rooms invalid"),
        ) {
            for (room_id, keys) in content.rooms {
                out.extend(keys.into_keys().map(|key| (room_id.clone(), key)));
            }
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    out.retain(|entry| seen.insert(entry.clone()));
    out
}

/// On writes the list of the pack's type (`im.ponies.emote_rooms` for `ponies`, else
/// `m.image_pack.rooms` via the SDK). Off clears both lists, as either turns a pack on. A failure
/// on one list doesn't stop the other.
pub(crate) async fn set_pack_everywhere(
    client: &Client,
    room_id: &RoomId,
    state_key: &str,
    ponies: bool,
    on: bool,
) -> Result<(), String> {
    let _edit = EDIT.lock().await;
    let ponies_result = if ponies || !on {
        set_ponies_everywhere(client, room_id, state_key, on).await
    } else {
        Ok(())
    };
    let stable_result = if !ponies || !on {
        client
            .account()
            .set_image_pack_enabled_globally(room_id, state_key, on)
            .await
            .map_err(|error| crate::domain::error_text::Failure::from(error).to_string())
    } else {
        Ok(())
    };
    ponies_result.and(stable_result)
}

async fn set_ponies_everywhere(
    client: &Client,
    room_id: &RoomId,
    state_key: &str,
    on: bool,
) -> Result<(), String> {
    let mut content = match client
        .account()
        .fetch_account_data_static::<EmoteRoomsEventContent>()
        .await
    {
        Ok(Some(raw)) => raw
            .deserialize()
            .map_err(|error| crate::domain::error_text::Failure::from(error).to_string())?,
        Ok(None) => EmoteRoomsEventContent::default(),
        Err(error) => return Err(error.to_string()),
    };
    content.set(&room_id.to_owned(), state_key, on);
    client
        .account()
        .set_account_data(content)
        .await
        .map_err(|error| crate::domain::error_text::Failure::from(error).to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::{mxc_uri, room_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;
    use serde_json::json;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;

    const PACK: &str = r"/state/im\.ponies\.room_emotes/?$";
    const EVERYWHERE: &str = r"/account_data/im\.ponies\.emote_rooms$";
    const STABLE_EVERYWHERE: &str = r"/account_data/m\.image_pack\.rooms$";

    async fn answer(server: &MatrixMockServer, verb: &str, path: &str, response: ResponseTemplate) {
        Mock::given(method(verb))
            .and(path_regex(path))
            .respond_with(response)
            .mount(server.server())
            .await;
    }

    async fn written(server: &MatrixMockServer) -> Vec<serde_json::Value> {
        server
            .server()
            .received_requests()
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|request| request.method.as_str() == "PUT")
            .filter_map(|request| serde_json::from_slice(&request.body).ok())
            .collect()
    }

    #[async_test]
    async fn test_unreadable_room_pack_refuses_write() {
        let server = MatrixMockServer::new().await;
        let room =
            crate::test_support::mock_joined_room(&server, room_id!("!unread:example.org")).await;
        answer(&server, "GET", PACK, ResponseTemplate::new(500)).await;
        let url = mxc_uri!("mxc://hs/a").to_owned();
        assert!(remove_room_image(&room, "", &url).await.is_err());
        assert!(written(&server).await.is_empty());
    }

    #[async_test]
    async fn test_removal_drops_only_that_image() {
        let server = MatrixMockServer::new().await;
        let room =
            crate::test_support::mock_joined_room(&server, room_id!("!pack:example.org")).await;
        answer(
            &server,
            "GET",
            PACK,
            ResponseTemplate::new(200).set_body_json(json!({
                "images": {
                    "cat": { "url": "mxc://hs/cat" },
                    "dog": { "url": "mxc://hs/dog", "net.example": 1 }
                },
                "pack": { "display_name": "Pets" }
            })),
        )
        .await;
        answer(
            &server,
            "PUT",
            PACK,
            ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$put" })),
        )
        .await;
        let url = mxc_uri!("mxc://hs/cat").to_owned();
        remove_room_image(&room, "", &url)
            .await
            .expect("the pack is written");
        let bodies = written(&server).await;
        assert_eq!(bodies.len(), 1);
        assert!(bodies[0]["images"].get("cat").is_none());
        assert_eq!(bodies[0]["images"]["dog"]["net.example"], 1);
        assert_eq!(bodies[0]["pack"]["display_name"], "Pets");
    }

    #[async_test]
    async fn test_removal_of_nothing_writes_nothing() {
        let server = MatrixMockServer::new().await;
        let room =
            crate::test_support::mock_joined_room(&server, room_id!("!none:example.org")).await;
        answer(
            &server,
            "GET",
            PACK,
            ResponseTemplate::new(404)
                .set_body_json(json!({ "errcode": "M_NOT_FOUND", "error": "none" })),
        )
        .await;
        let url = mxc_uri!("mxc://hs/cat").to_owned();
        remove_room_image(&room, "", &url)
            .await
            .expect("nothing to do");
        assert!(written(&server).await.is_empty());
    }

    // Writes `im.ponies.emote_rooms` and keeps existing entries.
    #[async_test]
    async fn test_pack_turns_on_everywhere() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        answer(
            &server,
            "GET",
            EVERYWHERE,
            ResponseTemplate::new(200).set_body_json(json!({
                "rooms": { "!old:example.org": { "": {} } }
            })),
        )
        .await;
        answer(
            &server,
            "PUT",
            EVERYWHERE,
            ResponseTemplate::new(200).set_body_json(json!({})),
        )
        .await;
        set_pack_everywhere(&client, room_id!("!new:example.org"), "cats", true, true)
            .await
            .expect("the switch is written");
        let bodies = written(&server).await;
        assert_eq!(bodies.len(), 1);
        assert_eq!(bodies[0]["rooms"]["!old:example.org"][""], json!({}));
        assert_eq!(bodies[0]["rooms"]["!new:example.org"]["cats"], json!({}));
    }

    #[async_test]
    async fn test_unreadable_switch_writes_nothing() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        answer(&server, "GET", EVERYWHERE, ResponseTemplate::new(500)).await;
        assert!(
            set_pack_everywhere(&client, room_id!("!a:example.org"), "", true, true)
                .await
                .is_err()
        );
        assert!(written(&server).await.is_empty());
    }

    #[async_test]
    async fn test_stable_pack_turns_on_list() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let none = ResponseTemplate::new(404).set_body_json(json!({
            "errcode": "M_NOT_FOUND",
            "error": "Account data not found",
        }));
        answer(&server, "GET", STABLE_EVERYWHERE, none).await;
        let ok = ResponseTemplate::new(200).set_body_json(json!({}));
        answer(&server, "PUT", STABLE_EVERYWHERE, ok).await;
        set_pack_everywhere(&client, room_id!("!new:example.org"), "cats", false, true)
            .await
            .expect("the switch is written");
        let puts: Vec<String> = server
            .server()
            .received_requests()
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|request| request.method.as_str() == "PUT")
            .map(|request| request.url.path().to_owned())
            .collect();
        assert_eq!(puts.len(), 1, "one write: {puts:?}");
        assert!(puts[0].ends_with("/account_data/m.image_pack.rooms"));
        assert_eq!(
            written(&server).await[0]["rooms"]["!new:example.org"]["cats"],
            json!({})
        );
    }

    // Another client may have listed the pack in either list.
    #[async_test]
    async fn test_pack_off_in_both_lists() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let listed = || {
            ResponseTemplate::new(200).set_body_json(json!({
                "rooms": { "!a:example.org": { "cats": {} } }
            }))
        };
        let ok = || ResponseTemplate::new(200).set_body_json(json!({}));
        answer(&server, "GET", EVERYWHERE, listed()).await;
        answer(&server, "GET", STABLE_EVERYWHERE, listed()).await;
        answer(&server, "PUT", EVERYWHERE, ok()).await;
        answer(&server, "PUT", STABLE_EVERYWHERE, ok()).await;
        set_pack_everywhere(&client, room_id!("!a:example.org"), "cats", true, false)
            .await
            .expect("the switch is written");
        let bodies = written(&server).await;
        assert_eq!(bodies.len(), 2);
        for body in bodies {
            assert!(body["rooms"].get("!a:example.org").is_none(), "{body}");
        }
    }

    #[async_test]
    async fn test_ponies_failure_clears_list_anyway() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        answer(&server, "GET", EVERYWHERE, ResponseTemplate::new(500)).await;
        let listed = ResponseTemplate::new(200).set_body_json(json!({
            "rooms": { "!a:example.org": { "cats": {} } }
        }));
        answer(&server, "GET", STABLE_EVERYWHERE, listed).await;
        let ok = ResponseTemplate::new(200).set_body_json(json!({}));
        answer(&server, "PUT", STABLE_EVERYWHERE, ok).await;
        assert!(
            set_pack_everywhere(&client, room_id!("!a:example.org"), "cats", false, false)
                .await
                .is_err()
        );
        let bodies = written(&server).await;
        assert_eq!(bodies.len(), 1);
        assert!(bodies[0]["rooms"].get("!a:example.org").is_none());
    }
}
