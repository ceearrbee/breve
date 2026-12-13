//! Writes the `order` key of a space's children. Each write reads the event from the homeserver
//! first and re-sends the whole content. Servers, the suggested mark and other keys stay.

use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::Room;
use serde_json::{Map, Value};

use crate::domain::child_order::Edit;

/// The first refusal stops the rest, and keys already sent stay.
pub(crate) async fn set_child_orders(space: &Room, edits: &[Edit]) -> Result<(), String> {
    for edit in edits {
        set_child_order(space, edit).await?;
    }
    Ok(())
}

async fn set_child_order(space: &Room, edit: &Edit) -> Result<(), String> {
    let child = RoomId::parse(&edit.id)
        .map_err(|error| crate::domain::error_text::Failure::from(error).to_string())?;
    let content = held_content(space, &child)
        .await?
        .and_then(|held| with_order(&held, &edit.order))
        .ok_or_else(|| "the space does not list this room".to_owned())?;
    space
        .send_state_event_raw("m.space.child", child.as_str(), Value::Object(content))
        .await
        .map_err(|error| crate::domain::error_text::Failure::from(error).to_string())?;
    Ok(())
}

async fn held_content(space: &Room, child: &RoomId) -> Result<Option<Map<String, Value>>, String> {
    crate::matrix::state_fetch::raw_key(space, StateEventType::SpaceChild, child.as_str())
        .await
        .map_err(|error| crate::domain::error_text::Failure::from(error).to_string())
}

// `None` if `held` has no `via` (a removal). A key on it would make the room a child again.
fn with_order(held: &Map<String, Value>, order: &str) -> Option<Map<String, Value>> {
    let linked = held
        .get("via")
        .and_then(Value::as_array)
        .is_some_and(|via| !via.is_empty());
    linked.then(|| {
        let mut content = held.clone();
        content.insert("order".to_owned(), Value::String(order.to_owned()));
        content
    })
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::StateEventType;
    use matrix_sdk::ruma::{owned_event_id, room_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::{async_test, JoinedRoomBuilder};
    use serde_json::json;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;

    fn object(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(map) => map,
            _ => panic!("an object"),
        }
    }

    #[test]
    fn with_order_changes_only_order() {
        let held = object(json!({
            "via": ["a.org", "b.org"],
            "suggested": true,
            "order": "old",
            "org.example.extra": {"kept": 1}
        }));
        let content = with_order(&held, "new").expect("a child");
        assert_eq!(
            Value::Object(content),
            json!({
                "via": ["a.org", "b.org"],
                "suggested": true,
                "order": "new",
                "org.example.extra": {"kept": 1}
            })
        );
        assert_eq!(held["order"], "old", "read event unchanged");
    }

    #[test]
    fn serverless_event_is_no_child() {
        assert_eq!(with_order(&object(json!({"via": []})), "a"), None);
        assert_eq!(with_order(&object(json!({})), "a"), None);
        assert_eq!(with_order(&object(json!({"via": "a.org"})), "a"), None);
    }

    async fn serve_child(server: &MatrixMockServer, response: ResponseTemplate) {
        Mock::given(method("GET"))
            .and(path_regex(r"/state/m\.space\.child/"))
            .respond_with(response)
            .mount(server.server())
            .await;
    }

    #[async_test]
    async fn test_order_key_send_retains_fields() {
        let space = room_id!("!space:localhost");
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room = server
            .sync_room(&client, JoinedRoomBuilder::new(space))
            .await;
        serve_child(
            &server,
            ResponseTemplate::new(200).set_body_json(json!({
                "via": ["a.org"],
                "suggested": true,
                "org.example.extra": 1
            })),
        )
        .await;
        server
            .mock_room_send_state()
            .for_type(StateEventType::SpaceChild)
            .for_key("!child:localhost".to_owned())
            .body_matches_partial_json(json!({
                "via": ["a.org"],
                "suggested": true,
                "org.example.extra": 1,
                "order": "m"
            }))
            .ok(owned_event_id!("$child"))
            .mock_once()
            .mount()
            .await;

        let edit = Edit {
            id: "!child:localhost".to_owned(),
            order: "m".to_owned(),
        };
        set_child_orders(&room, &[edit]).await.expect("the key");
    }

    #[async_test]
    async fn test_unlisted_room_no_order_key() {
        let space = room_id!("!space:localhost");
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room = server
            .sync_room(&client, JoinedRoomBuilder::new(space))
            .await;
        serve_child(
            &server,
            ResponseTemplate::new(404)
                .set_body_json(json!({"errcode": "M_NOT_FOUND", "error": "no"})),
        )
        .await;
        server
            .mock_room_send_state()
            .for_type(StateEventType::SpaceChild)
            .ok(owned_event_id!("$child"))
            .never()
            .mount()
            .await;

        let edit = Edit {
            id: "!child:localhost".to_owned(),
            order: "m".to_owned(),
        };
        assert!(set_child_orders(&room, &[edit]).await.is_err());
    }

    #[async_test]
    async fn test_refused_key_stops_rest() {
        let space = room_id!("!space:localhost");
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room = server
            .sync_room(&client, JoinedRoomBuilder::new(space))
            .await;
        serve_child(
            &server,
            ResponseTemplate::new(200).set_body_json(json!({"via": ["a.org"]})),
        )
        .await;
        server
            .mock_room_send_state()
            .for_type(StateEventType::SpaceChild)
            .error_too_large()
            .expect(1)
            .mount()
            .await;

        let edits = ["!one:localhost", "!two:localhost"].map(|id| Edit {
            id: id.to_owned(),
            order: "m".to_owned(),
        });
        assert!(set_child_orders(&room, &edits).await.is_err());
    }
}
