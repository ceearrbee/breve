//! Reads one backward page of `/messages` from a room the user hasn't joined. Only safe text leaves
//! this module. `m.bridge` events in the page also name bridge networks (MSC2346).

use matrix_sdk::ruma::api::client::message::get_message_events::v3::Request;
use matrix_sdk::ruma::{OwnedRoomId, UInt};
use matrix_sdk::Client;
use serde_json::Value;

use super::{failure, with_one_retry, Preview};
use crate::domain::directory::peek_lines::{line_of, PeekLine};

const PAGE: u32 = 20;
pub(super) const BRIDGES_MAX: usize = 5;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Peek {
    pub lines: Vec<PeekLine>,
    pub bridges: Vec<String>,
}

pub(crate) async fn recent_messages(client: &Client, room_id: OwnedRoomId) -> Preview<Peek> {
    let answer = with_one_retry(|| {
        let mut request = Request::backward(room_id.clone());
        request.limit = UInt::from(PAGE);
        let client = client.clone();
        async move { client.send(request).await }
    })
    .await;
    match answer {
        Ok(response) => {
            let chunk: Vec<Value> = response
                .chunk
                .iter()
                .filter_map(|raw| serde_json::from_str(raw.json().get()).ok())
                .collect();
            let state: Vec<Value> = response
                .state
                .iter()
                .filter_map(|raw| serde_json::from_str(raw.json().get()).ok())
                .collect();
            Preview::Read(peek_of(&chunk, &state))
        }
        Err(error) => {
            tracing::debug!(%error, "no recent messages available before joining the room");
            failure(&error)
        }
    }
}

// Oldest first; `chunk` arrives newest first. Also collects bridges from `chunk` and `state`.
fn peek_of(chunk: &[Value], state: &[Value]) -> Peek {
    let mut lines: Vec<PeekLine> = chunk.iter().filter_map(line_of).collect();
    lines.reverse();
    let mut bridges: Vec<String> = Vec::new();
    for event in chunk.iter().chain(state) {
        if let Some(name) = bridge_name(event) {
            if !bridges.contains(&name) && bridges.len() < BRIDGES_MAX {
                bridges.push(name);
            }
        }
    }
    Peek { lines, bridges }
}

/// A message event of the same type is not a bridge: any member can send one.
pub(crate) fn bridge_name(event: &Value) -> Option<String> {
    let kind = event.get("type")?.as_str()?;
    if !matches!(kind, "m.bridge" | "uk.half-shot.bridge") {
        return None;
    }
    event.get("state_key")?.as_str()?;
    let protocol = event.get("content")?.get("protocol")?;
    let name = protocol
        .get("displayname")
        .and_then(Value::as_str)
        .or_else(|| protocol.get("id").and_then(Value::as_str))?;
    let name = crate::support::chars::visible(crate::support::chars::prefix(name.trim(), 64));
    (!name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{bridge_name, peek_of};

    #[test]
    fn lines_read_oldest_first() {
        let chunk = [
            json!({"type": "m.room.message", "sender": "@bob:example.org", "content": {"msgtype": "m.text", "body": "second"}}),
            json!({"type": "m.room.message", "sender": "@alice:example.org", "content": {"msgtype": "m.text", "body": "first"}}),
            json!({"type": "m.room.member", "sender": "@alice:example.org", "state_key": "@alice:example.org", "content": {"membership": "join"}}),
        ];
        let peek = peek_of(&chunk, &[]);
        let texts: Vec<&str> = peek.lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["first", "second"]);
        assert!(peek.bridges.is_empty());
    }

    #[test]
    fn bridge_event_names_network_once() {
        let bridge = |name: &str| json!({"type": "m.bridge", "state_key": "x", "sender": "@bot:example.org", "content": {"protocol": {"id": "irc", "displayname": name}}});
        let posted = json!({"type": "m.bridge", "sender": "@member:example.org", "content": {"protocol": {"displayname": "Fake"}}});
        assert_eq!(bridge_name(&posted), None, "message is no bridge");
        let peek = peek_of(&[bridge("IRC")], &[bridge("IRC"), bridge("Discord")]);
        assert_eq!(peek.bridges, ["IRC", "Discord"]);
    }

    #[test]
    fn bridge_name_falls_back_id() {
        let id_only = json!({"type": "uk.half-shot.bridge", "state_key": "s", "content": {"protocol": {"id": "slack"}}});
        assert_eq!(bridge_name(&id_only).as_deref(), Some("slack"));
        let blank = json!({"type": "m.bridge", "state_key": "b", "content": {"protocol": {"displayname": "  \u{202e} "}}});
        assert_eq!(bridge_name(&blank), None);
        let other = json!({"type": "m.room.name", "content": {"protocol": {"id": "x"}}});
        assert_eq!(bridge_name(&other), None);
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

    use super::super::Preview;
    use super::recent_messages;

    async fn answer(template: ResponseTemplate) -> Preview<super::Peek> {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path_regex(r"/messages$"))
            .respond_with(template)
            .mount(server.server())
            .await;
        recent_messages(&client, owned_room_id!("!r:example.org")).await
    }

    #[async_test]
    async fn test_page_gives_safe_lines() {
        let long = "x".repeat(10_000);
        let peek = answer(ResponseTemplate::new(200).set_body_json(json!({
            "start": "s", "end": "e",
            "chunk": [
                {"type": "m.room.message", "event_id": "$1", "room_id": "!r:example.org", "origin_server_ts": 2, "sender": "@alice:example.org", "content": {"msgtype": "m.text", "body": long}},
                {"type": "m.room.encrypted", "event_id": "$2", "room_id": "!r:example.org", "origin_server_ts": 1, "sender": "@alice:example.org", "content": {"algorithm": "m.megolm.v1.aes-sha2", "ciphertext": "c", "sender_key": "k", "device_id": "D", "session_id": "S"}},
                {"type": "m.room.message", "event_id": "$3", "room_id": "!r:example.org", "origin_server_ts": 0, "sender": "@alice:example.org", "content": {}, "unsigned": {"redacted_because": {"type": "m.room.redaction"}}}
            ]
        })))
        .await
        .read()
        .expect("a read");
        assert_eq!(peek.lines.len(), 3);
        assert_eq!(peek.lines[0].text, "A deleted message");
        assert_eq!(peek.lines[1].text, "An encrypted message");
        assert_eq!(peek.lines[2].text.chars().count(), 301);
    }

    #[async_test]
    async fn test_refusal_unknown_room_error() {
        assert_eq!(
            answer(
                ResponseTemplate::new(403)
                    .set_body_json(json!({"errcode": "M_FORBIDDEN", "error": "no"}))
            )
            .await,
            Preview::NotReadable
        );
        assert_eq!(
            answer(
                ResponseTemplate::new(404)
                    .set_body_json(json!({"errcode": "M_NOT_FOUND", "error": "no"}))
            )
            .await,
            Preview::NoCopy
        );
        assert_eq!(
            answer(ResponseTemplate::new(200).set_body_string("{cut")).await,
            Preview::Unavailable
        );
    }
}
