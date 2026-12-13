//! Reads the bridges (MSC2346) of an unjoined room with one `/messages` request for bridge events.
//! No member message is sent. Bridge events are often old, so the search follows a few pages.

use matrix_sdk::ruma::api::client::message::get_message_events::v3::Request;
use matrix_sdk::ruma::{OwnedRoomId, UInt};
use matrix_sdk::Client;
use serde_json::Value;

use super::history::{bridge_name, BRIDGES_MAX};
use super::{failure, with_one_retry, Preview};

// Current and legacy event types.
const BRIDGE_TYPES: [&str; 2] = ["m.bridge", "uk.half-shot.bridge"];
const PAGES: usize = 3;
const PAGE: u32 = 20;

pub(crate) async fn bridges(client: &Client, room_id: OwnedRoomId) -> Preview<Vec<String>> {
    let mut found: Vec<String> = Vec::new();
    let mut from: Option<String> = None;
    for page in 0..PAGES {
        let answer = with_one_retry(|| {
            let mut request = Request::backward(room_id.clone()).from(from.clone());
            request.limit = UInt::from(PAGE);
            request.filter.types =
                Some(BRIDGE_TYPES.iter().map(|kind| (*kind).to_owned()).collect());
            let client = client.clone();
            async move { client.send(request).await }
        })
        .await;
        let response = match answer {
            Ok(response) => response,
            Err(error) if page == 0 => {
                tracing::debug!(%error, "no bridges available before joining the room");
                return failure(&error);
            }
            Err(_) => break,
        };
        let events: Vec<Value> = response
            .chunk
            .iter()
            .map(|raw| raw.json().get())
            .chain(response.state.iter().map(|raw| raw.json().get()))
            .filter_map(|json| serde_json::from_str(json).ok())
            .collect();
        add_names(&mut found, &events);
        if found.len() >= BRIDGES_MAX {
            break;
        }
        // No `end`, or the same token again, means the start of the history.
        match response.end {
            Some(end) if Some(&end) != from.as_ref() => from = Some(end),
            _ => break,
        }
    }
    Preview::Read(found)
}

fn add_names(found: &mut Vec<String>, events: &[Value]) {
    for event in events {
        if let Some(name) = bridge_name(event) {
            if !found.contains(&name) && found.len() < BRIDGES_MAX {
                found.push(name);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::add_names;

    #[test]
    fn bridge_networks_named_once() {
        let mut found = Vec::new();
        add_names(
            &mut found,
            &[
                json!({"type": "m.bridge", "state_key": "a", "content": {"protocol": {"displayname": "IRC"}}}),
                json!({"type": "m.bridge", "state_key": "b", "content": {"protocol": {"displayname": "IRC"}}}),
                json!({"type": "m.bridge", "content": {"protocol": {"displayname": "Posted by a member"}}}),
                json!({"type": "m.room.message", "content": {"body": "secret", "protocol": {"id": "x"}}}),
            ],
        );
        assert_eq!(found, ["IRC"]);
    }
}

#[cfg(test)]
mod sdk_tests {
    use matrix_sdk::ruma::owned_room_id;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;
    use serde_json::json;
    use wiremock::matchers::{method, path_regex, query_param};
    use wiremock::{Mock, ResponseTemplate};

    use super::super::Preview;
    use super::bridges;

    fn bridge_event(name: &str) -> serde_json::Value {
        json!({
            "type": "m.bridge", "state_key": format!("bridge/{name}"), "event_id": format!("${name}"),
            "room_id": "!r:example.org", "sender": "@bot:example.org", "origin_server_ts": 1,
            "content": {"protocol": {"id": name, "displayname": name}}
        })
    }

    #[async_test]
    async fn test_bridge_request_filters_follows_pages() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path_regex(r"/messages$"))
            .and(query_param("from", "p2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "start": "p2", "chunk": [bridge_event("Discord")]
            })))
            .mount(server.server())
            .await;
        Mock::given(method("GET"))
            .and(path_regex(r"/messages$"))
            .respond_with(|request: &wiremock::Request| {
                let filter = request
                    .url
                    .query_pairs()
                    .find(|(key, _)| key == "filter")
                    .map(|(_, value)| value.to_string())
                    .unwrap_or_default();
                assert!(
                    filter.contains("m.bridge"),
                    "bridge type in filter: {filter}"
                );
                ResponseTemplate::new(200).set_body_json(json!({
                    "start": "p1", "end": "p2", "chunk": []
                }))
            })
            .mount(server.server())
            .await;
        let Preview::Read(names) = bridges(&client, owned_room_id!("!r:example.org")).await else {
            panic!("a read");
        };
        assert_eq!(names, ["Discord"], "empty page skipped");
    }

    #[async_test]
    async fn test_closed_room_is_not_readable() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path_regex(r"/messages$"))
            .respond_with(
                ResponseTemplate::new(403)
                    .set_body_json(json!({"errcode": "M_FORBIDDEN", "error": "no"})),
            )
            .mount(server.server())
            .await;
        assert_eq!(
            bridges(&client, owned_room_id!("!r:example.org")).await,
            Preview::NotReadable
        );
    }

    #[async_test]
    async fn test_no_bridge_history_gives_none() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path_regex(r"/messages$"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"start": "s", "chunk": []})),
            )
            .expect(1)
            .mount(server.server())
            .await;
        assert_eq!(
            bridges(&client, owned_room_id!("!r:example.org")).await,
            Preview::Read(Vec::new())
        );
    }
}
