//! Reads one page of `/hierarchy` (MSC2946) for a space the user hasn't joined. The SDK's
//! `SpaceRoomList` needs a joined space.

use matrix_sdk::ruma::api::client::space::get_hierarchy;
use matrix_sdk::ruma::room::{JoinRuleSummary, RoomSummary, RoomType};
use matrix_sdk::ruma::{OwnedRoomId, UInt};
use matrix_sdk::Client;
use serde_json::Value;

use crate::domain::directory::{JoinRule, PublicRoom};

const PAGE: u32 = 50;

#[derive(Debug, Clone, Default)]
pub(crate) struct HierarchyPage {
    /// Each room with its suggested flag, and suggested rooms lead.
    pub rooms: Vec<(PublicRoom, bool)>,
    pub next_batch: Option<String>,
    /// `via` of each room's `m.space.child` event, by room ID.
    pub routes: std::collections::HashMap<String, Vec<matrix_sdk::ruma::OwnedServerName>>,
}

pub(crate) async fn public_hierarchy(
    client: &Client,
    space_id: OwnedRoomId,
    from: Option<String>,
) -> Result<HierarchyPage, matrix_sdk::HttpError> {
    let mut request = get_hierarchy::v1::Request::new(space_id.clone());
    request.from = from;
    request.limit = Some(UInt::from(PAGE));
    request.max_depth = Some(UInt::from(1u8));
    let response = client.send(request).await?;
    let mut suggested: Vec<String> = Vec::new();
    let mut routes = std::collections::HashMap::new();
    let mut rooms = Vec::new();
    for chunk in response.rooms {
        if chunk.summary.room_id == space_id {
            let children: Vec<Value> = chunk
                .children_state
                .iter()
                .filter_map(|raw| serde_json::from_str::<Value>(raw.json().get()).ok())
                .collect();
            suggested = children.iter().filter_map(suggested_child).collect();
            routes = children.iter().filter_map(child_route).collect();
            continue;
        }
        rooms.push(room_of(&chunk.summary));
    }
    let mut rooms: Vec<(PublicRoom, bool)> = rooms
        .into_iter()
        .map(|room| {
            let is_suggested = suggested.iter().any(|id| id == room.room_id.as_str());
            (room, is_suggested)
        })
        .collect();
    rooms.sort_by_key(|(_, is_suggested)| !is_suggested);
    Ok(HierarchyPage {
        rooms,
        next_batch: response.next_batch.filter(|token| !token.is_empty()),
        routes,
    })
}

fn child_route(event: &Value) -> Option<(String, Vec<matrix_sdk::ruma::OwnedServerName>)> {
    let id = event.get("state_key")?.as_str()?.to_owned();
    let via: Vec<matrix_sdk::ruma::OwnedServerName> = event
        .get("content")?
        .get("via")?
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .filter_map(|server| matrix_sdk::ruma::OwnedServerName::try_from(server).ok())
        .take(crate::domain::directory::looked_at::ROUTES)
        .collect();
    (!via.is_empty()).then_some((id, via))
}

fn suggested_child(event: &Value) -> Option<String> {
    let content = event.get("content")?;
    (content.get("suggested").and_then(Value::as_bool) == Some(true)
        && content
            .get("via")
            .and_then(Value::as_array)
            .is_some_and(|via| !via.is_empty()))
    .then(|| event.get("state_key")?.as_str().map(ToOwned::to_owned))
    .flatten()
}

fn room_of(summary: &RoomSummary) -> PublicRoom {
    let display_name = crate::matrix::shown_name(summary.name.as_deref())
        .or_else(|| summary.canonical_alias.as_ref().map(ToString::to_string))
        .unwrap_or_else(|| summary.room_id.to_string());
    PublicRoom {
        room_id: summary.room_id.clone(),
        alias: summary.canonical_alias.clone(),
        display_name,
        topic: crate::matrix::clean_topic(summary.topic.as_deref().unwrap_or_default()),
        members: summary.num_joined_members.into(),
        avatar_url: summary.avatar_url.clone(),
        world_readable: summary.world_readable,
        guest_can_join: summary.guest_can_join,
        join_rule: match summary.join_rule {
            JoinRuleSummary::Public => JoinRule::Public,
            JoinRuleSummary::Invite => JoinRule::Invite,
            JoinRuleSummary::Knock => JoinRule::Knock,
            JoinRuleSummary::Restricted(_) => JoinRule::Restricted,
            JoinRuleSummary::KnockRestricted(_) => JoinRule::KnockRestricted,
            _ => JoinRule::Unknown,
        },
        is_space: summary.room_type == Some(RoomType::Space),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{child_route, suggested_child};

    #[test]
    fn child_route_filters_via_servers() {
        let event = json!({"type": "m.space.child", "state_key": "!c:example.org", "content": {"via": ["a.org", "bad server", "b.org"]}});
        let (id, via) = child_route(&event).expect("a route");
        assert_eq!(id, "!c:example.org");
        assert_eq!(
            via.iter().map(ToString::to_string).collect::<Vec<_>>(),
            ["a.org", "b.org"]
        );
        assert_eq!(
            child_route(&json!({"state_key": "!c:example.org", "content": {"via": []}})),
            None
        );
    }

    #[test]
    fn only_suggested_routed_child_counts() {
        let child = |suggested: bool, via: serde_json::Value| json!({"type": "m.space.child", "state_key": "!c:example.org", "content": {"suggested": suggested, "via": via}});
        assert_eq!(
            suggested_child(&child(true, json!(["hs"]))).as_deref(),
            Some("!c:example.org")
        );
        assert_eq!(suggested_child(&child(false, json!(["hs"]))), None);
        assert_eq!(
            suggested_child(&child(true, json!([]))),
            None,
            "a removed child"
        );
        assert_eq!(
            suggested_child(&json!({"content": {"suggested": true, "via": ["hs"]}})),
            None
        );
    }
}

#[cfg(test)]
mod sdk_tests {
    use matrix_sdk::ruma::owned_room_id;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;
    use serde_json::json;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::public_hierarchy;

    fn room(id: &str, name: &str) -> serde_json::Value {
        json!({
            "room_id": id, "name": name, "num_joined_members": 1, "world_readable": false,
            "guest_can_join": false, "join_rule": "public", "children_state": []
        })
    }

    #[async_test]
    async fn test_suggested_leads_space_not_child() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let mut space = room("!space:example.org", "Space");
        space["room_type"] = json!("m.space");
        space["children_state"] = json!([
            {"type": "m.space.child", "state_key": "!b:example.org", "sender": "@alice:example.org", "origin_server_ts": 1, "content": {"via": ["hs"], "suggested": true}},
            {"type": "m.space.child", "state_key": "!a:example.org", "sender": "@alice:example.org", "origin_server_ts": 1, "content": {"via": ["hs"]}}
        ]);
        Mock::given(method("GET"))
            .and(path_regex(r"/hierarchy$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "rooms": [space, room("!a:example.org", "A"), room("!b:example.org", "B")],
                "next_batch": "n2"
            })))
            .mount(server.server())
            .await;
        let page = public_hierarchy(&client, owned_room_id!("!space:example.org"), None)
            .await
            .expect("a page");
        let names: Vec<(&str, bool)> = page
            .rooms
            .iter()
            .map(|(room, suggested)| (room.display_name.as_str(), *suggested))
            .collect();
        assert_eq!(names, [("B", true), ("A", false)]);
        assert_eq!(page.next_batch.as_deref(), Some("n2"));
        assert_eq!(
            page.routes.get("!b:example.org").map(Vec::len),
            Some(1),
            "child via kept"
        );
    }

    #[async_test]
    async fn test_refusal_is_error() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path_regex(r"/hierarchy$"))
            .respond_with(
                ResponseTemplate::new(403)
                    .set_body_json(json!({"errcode": "M_FORBIDDEN", "error": "no"})),
            )
            .mount(server.server())
            .await;
        assert!(
            public_hierarchy(&client, owned_room_id!("!space:example.org"), None)
                .await
                .is_err()
        );
    }
}
