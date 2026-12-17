//! Finds the successor or predecessor of an upgraded room and joins it. The SDK reads the
//! tombstone and create event.

use matrix_sdk::config::RequestConfig;
use matrix_sdk::ruma::{OwnedRoomId, OwnedServerName};
use matrix_sdk::{Room, RoomState};
use tokio::sync::mpsc;

const LOOKUP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Sends the successor now and on each change (`None` if not upgraded). Ends when the receiver
/// drops.
pub(crate) fn watch_successor(room: Room) -> mpsc::UnboundedReceiver<Option<OwnedRoomId>> {
    let (tx, rx) = mpsc::unbounded_channel();
    crate::support::runtime::spawn_detached(async move {
        let mut last = room.successor_room().map(|successor| successor.room_id);
        if tx.send(last.clone()).is_err() {
            return;
        }
        let mut stream = room.subscribe_info();
        while let Some(Some(_)) = crate::support::runtime::unless_closed(&tx, stream.next()).await {
            let now = room.successor_room().map(|successor| successor.room_id);
            if now != last {
                last.clone_from(&now);
                if tx.send(now).is_err() {
                    break;
                }
            }
        }
    });
    rx
}

pub(crate) async fn follow_successor(
    room: &Room,
) -> Result<Option<OwnedRoomId>, matrix_sdk::Error> {
    let Some(successor) = room.successor_room() else {
        return Ok(None);
    };
    let client = room.client();
    let joined = client
        .get_room(&successor.room_id)
        .is_some_and(|room| room.state() == RoomState::Joined);
    if !joined {
        let via = via(room, &successor.room_id);
        client
            .join_room_by_id_or_alias(
                <&matrix_sdk::ruma::RoomOrAliasId>::from(&*successor.room_id),
                &via,
            )
            .await?;
    }
    Ok(Some(successor.room_id))
}

pub(crate) fn predecessor(room: &Room) -> Option<OwnedRoomId> {
    room.predecessor_room()
        .map(|predecessor| predecessor.room_id)
}

/// The predecessor, only if its tombstone names `room`. A create event can name any room. The
/// old room must agree. Checked in the store, then at the homeserver.
pub(crate) async fn verified_predecessor(room: &Room) -> Option<OwnedRoomId> {
    let old = predecessor(room)?;
    let target = match room
        .client()
        .get_room(&old)
        .and_then(|old| old.successor_room())
    {
        Some(successor) => Some(successor.room_id),
        None => held_successor(&room.client(), &old).await,
    };
    (target.as_deref() == Some(room.room_id())).then_some(old)
}

/// The verified predecessor, if this account joined it. Its log shows above `room`'s. See
/// [`crate::domain::earlier_room::is_showing_earlier_room`].
pub(crate) async fn predecessor_above(room: &Room) -> Option<Room> {
    // A room this account isn't in needs no request.
    let earlier = room.client().get_room(&predecessor(room)?);
    let earlier = earlier.filter(|old| old.state() == RoomState::Joined)?;
    let verified = verified_predecessor(room).await;
    let facts = crate::domain::earlier_room::EarlierRoomFacts {
        room: room.room_id().as_str(),
        verified_earlier: verified.as_deref().map(matrix_sdk::ruma::RoomId::as_str),
        earlier_joined: true,
    };
    crate::domain::earlier_room::is_showing_earlier_room(facts).then_some(earlier)
}

/// The room of a list row: `room`, or the earlier room that the row names.
pub(crate) fn room_of_row(room: &Room, earlier_room: Option<&str>) -> Option<Room> {
    match earlier_room {
        Some(id) => super::room_by_id(&room.client(), id),
        None => Some(room.clone()),
    }
}

// Tombstone target of `old` as the homeserver holds it. `None` if there is none or the read
// failed.
async fn held_successor(
    client: &matrix_sdk::Client,
    old: &matrix_sdk::ruma::RoomId,
) -> Option<OwnedRoomId> {
    use matrix_sdk::ruma::api::client::state::get_state_event_for_key;
    use matrix_sdk::ruma::events::StateEventType;
    let request = get_state_event_for_key::v3::Request::new(
        old.to_owned(),
        StateEventType::RoomTombstone,
        String::new(),
    );
    // Search and the pins wait for this answer, and they work with no network. The limit covers
    // the retries too.
    let request = client
        .send(request)
        .with_request_config(RequestConfig::short_retry());
    let answer = tokio::time::timeout(LOOKUP_TIMEOUT, request).await;
    let Ok(Ok(response)) = answer else {
        return None;
    };
    let content: serde_json::Value =
        serde_json::from_str(response.into_content().json().get()).ok()?;
    OwnedRoomId::try_from(content.get("replacement_room")?.as_str()?).ok()
}

/// Joins the predecessor unless already joined and returns its ID. The predecessor holds the
/// pre-upgrade history.
pub(crate) async fn follow_predecessor(
    room: &Room,
) -> Result<Option<OwnedRoomId>, matrix_sdk::Error> {
    let Some(old) = verified_predecessor(room).await else {
        return Ok(None);
    };
    let client = room.client();
    let joined = client
        .get_room(&old)
        .is_some_and(|room| room.state() == RoomState::Joined);
    if !joined {
        let via = via(room, &old);
        client
            .join_room_by_id_or_alias(<&matrix_sdk::ruma::RoomOrAliasId>::from(&*old), &via)
            .await?;
    }
    Ok(Some(old))
}

#[derive(Debug, Clone, Default)]
pub(crate) struct LinkFacts {
    pub joined: bool,
    pub name: Option<String>,
    pub server: Option<String>,
    pub members: Option<u64>,
}

async fn facts_of(room: &Room, target: &matrix_sdk::ruma::RoomId) -> LinkFacts {
    let client = room.client();
    let joined = client
        .get_room(target)
        .is_some_and(|room| room.state() == RoomState::Joined);
    let server = target.server_name().map(ToString::to_string);
    if joined {
        return LinkFacts {
            joined,
            server,
            ..LinkFacts::default()
        };
    }
    let summary = super::room_summary(
        &client,
        <&matrix_sdk::ruma::RoomOrAliasId>::from(target),
        via(room, target),
    )
    .await;
    match summary {
        super::SummaryResult::Summary(summary) => LinkFacts {
            joined,
            name: Some(summary.name),
            server,
            members: Some(summary.members),
        },
        _ => LinkFacts {
            joined,
            server,
            ..LinkFacts::default()
        },
    }
}

pub(crate) async fn successor_facts(room: &Room) -> Option<LinkFacts> {
    let successor = room.successor_room()?;
    Some(facts_of(room, &successor.room_id).await)
}

pub(crate) async fn predecessor_facts(room: &Room) -> Option<LinkFacts> {
    let old = verified_predecessor(room).await?;
    Some(facts_of(room, &old).await)
}

// The successor's server (from its ID) plus the old room's, where the members who moved were.
fn via(old: &Room, new: &matrix_sdk::ruma::RoomId) -> Vec<OwnedServerName> {
    let mut servers: Vec<OwnedServerName> = [new.server_name(), old.room_id().server_name()]
        .into_iter()
        .flatten()
        .map(ToOwned::to_owned)
        .collect();
    servers.dedup();
    servers
}

#[cfg(test)]
mod sdk_tests {
    use matrix_sdk::ruma::{room_id, RoomId};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::{async_test, JoinedRoomBuilder};
    use serde_json::json;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::test_support::mock_continued_room as continued;

    const OLD: &str = "!old:localhost";
    const NEW: &str = "!new:other.org";

    async fn upgraded(server: &MatrixMockServer) -> (matrix_sdk::Client, Room) {
        let client = server.client_builder().build().await;
        let old = <&RoomId>::try_from(OLD).expect("a room id");
        let f = EventFactory::new().room(old);
        let room = server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(old).add_state_event(
                    f.room_tombstone("moved", room_id!("!new:other.org"))
                        .sender(matrix_sdk::ruma::user_id!("@admin:localhost")),
                ),
            )
            .await;
        (client, room)
    }

    async fn join_answers(server: &MatrixMockServer, status: u16, times: u64) {
        let body = if status == 200 {
            json!({"room_id": NEW})
        } else {
            json!({"errcode": "M_FORBIDDEN", "error": "You are not invited"})
        };
        Mock::given(method("POST"))
            .and(path_regex(r"/join/(!|%21)new(:|%3A)other\.org"))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .expect(times)
            .mount(server.server())
            .await;
    }

    #[async_test]
    async fn test_upgrade_joins_via_both_servers() {
        let server = MatrixMockServer::new().await;
        let (_client, room) = upgraded(&server).await;
        join_answers(&server, 200, 1).await;

        let followed = follow_successor(&room).await.expect("the join");
        assert_eq!(followed.as_deref().map(RoomId::as_str), Some(NEW));
        let requests = server
            .server()
            .received_requests()
            .await
            .unwrap_or_default();
        let join = requests
            .iter()
            .find(|request| request.url.path().contains("/join/"))
            .expect("a join request");
        let servers: Vec<String> = join
            .url
            .query_pairs()
            .filter(|(key, _)| key == "server_name" || key == "via")
            .map(|(_, value)| value.into_owned())
            .collect();
        assert!(servers.contains(&"other.org".to_owned()), "{servers:?}");
        assert!(servers.contains(&"localhost".to_owned()), "{servers:?}");
    }

    #[async_test]
    async fn test_joined_successor_not_rejoined() {
        let server = MatrixMockServer::new().await;
        let (client, room) = upgraded(&server).await;
        server
            .sync_joined_room(&client, room_id!("!new:other.org"))
            .await;
        join_answers(&server, 200, 0).await;

        let followed = follow_successor(&room).await.expect("no join");
        assert_eq!(followed.as_deref().map(RoomId::as_str), Some(NEW));
    }

    #[async_test]
    async fn test_refused_join_is_error() {
        let server = MatrixMockServer::new().await;
        let (_client, room) = upgraded(&server).await;
        join_answers(&server, 403, 1).await;

        assert!(follow_successor(&room).await.is_err());
    }

    #[async_test]
    async fn test_no_tombstone_no_successor() {
        let server = MatrixMockServer::new().await;
        let room =
            crate::test_support::mock_joined_room(&server, room_id!("!plain:localhost")).await;
        join_answers(&server, 200, 0).await;

        assert_eq!(follow_successor(&room).await.expect("nothing"), None);
        assert_eq!(predecessor(&room), None);
    }

    #[async_test]
    async fn test_watcher_sees_tombstone() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let old = <&RoomId>::try_from(OLD).expect("a room id");
        let room = server.sync_joined_room(&client, old).await;
        let mut successor = watch_successor(room);
        assert_eq!(successor.recv().await, Some(None));

        let f = EventFactory::new().room(old);
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(old).add_state_event(
                    f.room_tombstone("moved", room_id!("!new:other.org"))
                        .sender(matrix_sdk::ruma::user_id!("@admin:localhost")),
                ),
            )
            .await;
        let next = tokio::time::timeout(std::time::Duration::from_secs(5), successor.recv())
            .await
            .expect("the watcher answers");
        assert_eq!(next, Some(Some(room_id!("!new:other.org").to_owned())));
    }

    #[async_test]
    async fn test_one_server_is_named_once() {
        let server = MatrixMockServer::new().await;
        let (_client, room) = upgraded(&server).await;
        let servers = via(&room, room_id!("!next:localhost"));
        assert_eq!(servers, ["localhost"]);
    }

    async fn old_tombstone_answers(server: &MatrixMockServer, answer: ResponseTemplate) {
        Mock::given(method("GET"))
            .and(path_regex(
                r"/rooms/(!|%21)old(:|%3A)localhost/state/m\.room\.tombstone",
            ))
            .respond_with(answer)
            .mount(server.server())
            .await;
    }

    #[async_test]
    async fn test_predecessor_naming_room_is_offered() {
        let server = MatrixMockServer::new().await;
        let room = continued(&server, Some(room_id!("!next:localhost"))).await;
        assert_eq!(
            verified_predecessor(&room)
                .await
                .as_deref()
                .map(RoomId::as_str),
            Some("!old:localhost")
        );
    }

    #[async_test]
    async fn test_forged_predecessor_not_joined() {
        let server = MatrixMockServer::new().await;
        let room = continued(&server, Some(room_id!("!elsewhere:far.org"))).await;
        Mock::given(method("POST"))
            .and(path_regex(r"/join/"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"room_id": "!old:localhost"})),
            )
            .expect(0)
            .mount(server.server())
            .await;
        assert_eq!(verified_predecessor(&room).await, None);
        assert_eq!(follow_predecessor(&room).await.expect("no error"), None);
    }

    #[async_test]
    async fn test_joined_predecessor_is_found() {
        let server = MatrixMockServer::new().await;
        let room = continued(&server, Some(room_id!("!next:localhost"))).await;
        let earlier = predecessor_above(&room).await.expect("a join");
        assert_eq!(earlier.room_id().as_str(), "!old:localhost");
    }

    #[async_test]
    async fn test_unjoined_forged_predecessor_none() {
        let server = MatrixMockServer::new().await;
        let forged = continued(&server, Some(room_id!("!elsewhere:far.org"))).await;
        assert!(predecessor_above(&forged).await.is_none(), "forged");

        // Verified at the homeserver, but this account is not in it.
        let server = MatrixMockServer::new().await;
        let room = continued(&server, None).await;
        old_tombstone_answers(
            &server,
            ResponseTemplate::new(200)
                .set_body_json(json!({"body": "x", "replacement_room": "!next:localhost"})),
        )
        .await;
        assert!(verified_predecessor(&room).await.is_some());
        assert!(predecessor_above(&room).await.is_none(), "not joined");
    }

    #[async_test]
    async fn test_unknown_predecessor_checked_at_homeserver() {
        for (answer, offered) in [
            (
                ResponseTemplate::new(200)
                    .set_body_json(json!({"body": "x", "replacement_room": "!next:localhost"})),
                true,
            ),
            (
                ResponseTemplate::new(200)
                    .set_body_json(json!({"body": "x", "replacement_room": "!other:far.org"})),
                false,
            ),
            (
                ResponseTemplate::new(404)
                    .set_body_json(json!({"errcode": "M_NOT_FOUND", "error": "none"})),
                false,
            ),
            (ResponseTemplate::new(500), false),
        ] {
            let server = MatrixMockServer::new().await;
            let room = continued(&server, None).await;
            old_tombstone_answers(&server, answer).await;
            assert_eq!(verified_predecessor(&room).await.is_some(), offered);
        }
    }

    // The clock jumps to the next timer while the request waits, so no real time passes.
    #[async_test]
    async fn test_stalled_lookup_ends_once() {
        let server = MatrixMockServer::new().await;
        let room = continued(&server, None).await;
        let stalled = ResponseTemplate::new(200).set_delay(LOOKUP_TIMEOUT * 10);
        old_tombstone_answers(&server, stalled).await;
        tokio::time::pause();
        let start = tokio::time::Instant::now();
        assert_eq!(verified_predecessor(&room).await, None);
        let waited = start.elapsed();
        let limits = LOOKUP_TIMEOUT..LOOKUP_TIMEOUT * 3 / 2;
        assert!(limits.contains(&waited), "{waited:?}");
    }

    #[async_test]
    async fn test_left_predecessor_asks_nothing() {
        let server = MatrixMockServer::new().await;
        let room = continued(&server, None).await;
        Mock::given(method("GET"))
            .and(path_regex(r"/state/m\.room\.tombstone"))
            .respond_with(ResponseTemplate::new(500))
            .expect(0)
            .mount(server.server())
            .await;
        assert!(predecessor_above(&room).await.is_none(), "never joined");
        server
            .sync_room(
                &room.client(),
                matrix_sdk_test::LeftRoomBuilder::new(room_id!("!old:localhost")),
            )
            .await;
        assert!(predecessor_above(&room).await.is_none(), "left");
    }

    #[async_test]
    async fn test_row_names_its_room() {
        let server = MatrixMockServer::new().await;
        let room = continued(&server, Some(room_id!("!next:localhost"))).await;
        let of = |id| room_of_row(&room, id).map(|room| room.room_id().to_string());
        assert_eq!(of(None).as_deref(), Some("!next:localhost"));
        assert_eq!(
            of(Some("!old:localhost")).as_deref(),
            Some("!old:localhost")
        );
        assert_eq!(of(Some("!gone:localhost")), None, "never the wrong room");
    }
}
