//! Reads the state of an unjoined room with one request per event type, a few at a time. Every room
//! has `m.room.create`, and its answer decides readability. Any other missing event is just absent.

use futures_util::StreamExt;
use matrix_sdk::ruma::api::client::state::get_state_event_for_key::v3::{
    Request, StateEventFormat,
};
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::Client;
use serde_json::Value;

use super::{failure, with_one_retry, Preview};
use crate::matrix::room_settings::Retention;

const AT_ONCE: usize = 4;

const TYPES: [&str; 10] = [
    "m.room.create",
    "m.room.power_levels",
    "m.room.tombstone",
    "m.room.canonical_alias",
    "m.room.topic",
    "m.room.retention",
    "m.room.policy",
    "org.matrix.msc4284.policy",
    "m.room.history_visibility",
    "m.room.encryption",
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PreviewState {
    pub creator: Option<String>,
    /// Other creators of a room version 12 (MSC4289).
    pub additional_creators: Vec<String>,
    pub room_version: Option<String>,
    pub power_users: Vec<(String, i64)>,
    pub replacement: Option<String>,
    pub alias: Option<String>,
    pub alt_aliases: Vec<String>,
    /// Plain topic and the HTML part of `m.topic` (MSC3765).
    pub topic: Option<String>,
    pub topic_html: Option<String>,
    pub retention: Option<Retention>,
    /// The room names a policy server (MSC4284).
    pub policy_server: bool,
    /// `joined`, `invited`, `shared` or `world_readable`; `None` where the room doesn't say.
    pub history: Option<String>,
    pub encrypted: bool,
}

impl PreviewState {
    pub(crate) fn owners(&self) -> Vec<String> {
        if !privileges_creators(self.room_version.as_deref()) {
            return Vec::new();
        }
        self.creator
            .iter()
            .chain(self.additional_creators.iter())
            .cloned()
            .collect()
    }
}

fn privileges_creators(version: Option<&str>) -> bool {
    version.is_some_and(|v| v.parse::<u32>().is_ok_and(|n| n >= 12) || v.contains("hydra"))
}

pub(crate) async fn room_state(client: &Client, room_id: OwnedRoomId) -> Preview<PreviewState> {
    let answers: Vec<(usize, Result<Value, matrix_sdk::HttpError>)> =
        futures_util::stream::iter(0..TYPES.len())
            .map(|at: usize| {
                let kind = TYPES[at];
                let client = client.clone();
                let room_id = room_id.clone();
                async move { (at, event(&client, room_id, kind).await) }
            })
            .buffer_unordered(AT_ONCE)
            .collect()
            .await;
    let mut events: Vec<Option<Value>> = vec![None; TYPES.len()];
    for (at, answer) in answers {
        match answer {
            Ok(value) => events[at] = Some(value),
            Err(error) if at == 0 => {
                tracing::debug!(%error, "no room state available before joining");
                return failure(&error);
            }
            Err(_) => {}
        }
    }
    Preview::Read(read_state(&events))
}

async fn event(
    client: &Client,
    room_id: OwnedRoomId,
    kind: &str,
) -> Result<Value, matrix_sdk::HttpError> {
    let response = with_one_retry(|| {
        let mut request = Request::new(room_id.clone(), StateEventType::from(kind), String::new());
        request.format = StateEventFormat::Event;
        let client = client.clone();
        async move { client.send(request).await }
    })
    .await?;
    Ok(serde_json::from_str(response.event_or_content.get()).unwrap_or(Value::Null))
}

// A homeserver that ignores `format` returns the content alone. Both shapes are read.
fn read_state(events: &[Option<Value>]) -> PreviewState {
    let content = |at: usize| -> Option<&Value> {
        let value = events.get(at)?.as_ref()?;
        match value.get("content") {
            Some(inner) if value.get("type").is_some() => Some(inner),
            _ => Some(value),
        }
    };
    let text = |value: Option<&Value>, key: &str| -> Option<String> {
        value?.get(key)?.as_str().map(ToOwned::to_owned)
    };
    let create = content(0);
    let alias = content(3);
    let topic = content(4);
    PreviewState {
        creator: events
            .first()
            .and_then(Option::as_ref)
            .and_then(|event| event.get("sender"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        additional_creators: strings(create.and_then(|c| c.get("additional_creators"))),
        room_version: text(create, "room_version").or_else(|| create.map(|_| "1".to_owned())),
        power_users: power_users(content(1)),
        replacement: text(content(2), "replacement_room"),
        alias: text(alias, "alias"),
        alt_aliases: strings(alias.and_then(|a| a.get("alt_aliases"))),
        topic: text(topic, "topic").filter(|t| !t.trim().is_empty()),
        topic_html: topic.and_then(topic_html),
        retention: content(5).and_then(retention),
        history: text(content(8), "history_visibility"),
        encrypted: content(9).is_some_and(|c| c.get("algorithm").is_some()),
        policy_server: [6, 7]
            .into_iter()
            .any(|at| content(at).is_some_and(|c| c.as_object().is_some_and(|o| !o.is_empty()))),
    }
}

fn strings(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(ToOwned::to_owned)
        .collect()
}

// Levels can be strings before room version 10.
fn power_users(content: Option<&Value>) -> Vec<(String, i64)> {
    content
        .and_then(|c| c.get("users"))
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(user, level)| {
            let level = level
                .as_i64()
                .or_else(|| level.as_str().and_then(|s| s.trim().parse().ok()))?;
            Some((user.clone(), level))
        })
        .collect()
}

/// Reads `m.topic` as a list, or as an object with `m.text` (Matrix 1.15).
fn topic_html(content: &Value) -> Option<String> {
    let block = content.get("m.topic")?;
    let list = block.get("m.text").unwrap_or(block).as_array()?;
    list.iter()
        .find(|part| part.get("mimetype").and_then(Value::as_str) == Some("text/html"))
        .and_then(|part| part.get("body"))
        .and_then(Value::as_str)
        .filter(|body| !body.trim().is_empty())
        .map(ToOwned::to_owned)
}

fn retention(content: &Value) -> Option<Retention> {
    let read = |key: &str| content.get(key).and_then(Value::as_u64);
    let retention = Retention {
        max_lifetime_ms: read("max_lifetime"),
        min_lifetime_ms: read("min_lifetime"),
    };
    (retention.max_lifetime_ms.is_some() || retention.min_lifetime_ms.is_some())
        .then_some(retention)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{privileges_creators, read_state, PreviewState};

    fn state(events: &[Option<serde_json::Value>]) -> PreviewState {
        read_state(events)
    }

    #[test]
    fn history_encryption_read_before_join() {
        let mut events: Vec<Option<serde_json::Value>> = vec![None; 10];
        events[0] = Some(json!({"room_version": "11"}));
        events[8] = Some(json!({"history_visibility": "shared"}));
        events[9] = Some(json!({"algorithm": "m.megolm.v1.aes-sha2"}));
        let read = state(&events);
        assert_eq!(read.history.as_deref(), Some("shared"));
        assert!(read.encrypted);
        let bare = state(&[Some(json!({"room_version": "11"}))]);
        assert_eq!(bare.history, None, "no claim");
        assert!(!bare.encrypted);
    }

    #[test]
    fn each_event_gives_its_fact() {
        let read = state(&[
            Some(
                json!({"type": "m.room.create", "sender": "@maker:example.org", "content": {"room_version": "12", "additional_creators": ["@dave:example.org"]}}),
            ),
            Some(
                json!({"type": "m.room.power_levels", "content": {"users": {"@alice:example.org": 100, "@bob:example.org": "50", "@carol:example.org": "x"}}}),
            ),
            Some(
                json!({"type": "m.room.tombstone", "content": {"replacement_room": "!new:example.org", "body": "moved"}}),
            ),
            Some(
                json!({"type": "m.room.canonical_alias", "content": {"alias": "#a:example.org", "alt_aliases": ["#b:example.org", 7]}}),
            ),
            Some(
                json!({"type": "m.room.topic", "content": {"topic": "plain", "m.topic": [{"mimetype": "text/html", "body": "<b>rich</b>"}]}}),
            ),
            Some(json!({"type": "m.room.retention", "content": {"max_lifetime": 86_400_000}})),
            None,
            Some(json!({"type": "org.matrix.msc4284.policy", "content": {"via": "policy.hs"}})),
        ]);
        assert_eq!(read.creator.as_deref(), Some("@maker:example.org"));
        assert_eq!(read.owners(), ["@maker:example.org", "@dave:example.org"]);
        let mut users = read.power_users.clone();
        users.sort();
        assert_eq!(
            users,
            [
                ("@alice:example.org".to_owned(), 100),
                ("@bob:example.org".to_owned(), 50)
            ]
        );
        assert_eq!(read.replacement.as_deref(), Some("!new:example.org"));
        assert_eq!(read.alias.as_deref(), Some("#a:example.org"));
        assert_eq!(read.alt_aliases, ["#b:example.org"]);
        assert_eq!(read.topic.as_deref(), Some("plain"));
        assert_eq!(read.topic_html.as_deref(), Some("<b>rich</b>"));
        assert_eq!(
            read.retention.and_then(|r| r.max_lifetime_ms),
            Some(86_400_000)
        );
        assert!(read.policy_server);
    }

    #[test]
    fn content_only_answer_reads_too() {
        let read = state(&[
            Some(json!({"room_version": "10"})),
            None,
            None,
            None,
            Some(
                json!({"topic": "t", "m.topic": {"m.text": [{"mimetype": "text/html", "body": "<i>t</i>"}]}}),
            ),
            None,
            None,
            None,
        ]);
        assert_eq!(read.room_version.as_deref(), Some("10"));
        assert_eq!(read.creator, None);
        assert_eq!(read.topic_html.as_deref(), Some("<i>t</i>"));
        assert!(read.owners().is_empty(), "no owners in v10");
    }

    #[test]
    fn create_without_version_is_v1() {
        let read = state(&[
            Some(json!({"type": "m.room.create", "sender": "@alice:example.org", "content": {}})),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        ]);
        assert_eq!(read.room_version.as_deref(), Some("1"));
        assert!(!read.policy_server);
        assert!(read.retention.is_none());
        assert!(read.topic.is_none() && read.topic_html.is_none());
    }

    #[test]
    fn empty_policy_names_no_server() {
        let read = state(&[
            None,
            None,
            None,
            None,
            None,
            None,
            Some(json!({"type": "m.room.policy", "content": {}})),
            None,
        ]);
        assert!(!read.policy_server);
    }

    #[test]
    fn creators_rank_as_owners_v12() {
        assert!(!privileges_creators(Some("11")));
        assert!(privileges_creators(Some("12")));
        assert!(privileges_creators(Some("13")));
        assert!(privileges_creators(Some("org.matrix.hydra.11")));
        assert!(!privileges_creators(Some("org.example.custom")));
        assert!(!privileges_creators(None));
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
    use super::room_state;

    async fn mount(server: &MatrixMockServer, kind: &str, template: ResponseTemplate) {
        Mock::given(method("GET"))
            .and(path_regex(format!(r"/state/{}/?$", regex_escape(kind))))
            .respond_with(template)
            .mount(server.server())
            .await;
    }

    fn regex_escape(text: &str) -> String {
        text.replace('.', r"\.")
    }

    fn not_found() -> ResponseTemplate {
        ResponseTemplate::new(404).set_body_json(json!({"errcode": "M_NOT_FOUND", "error": "no"}))
    }

    #[async_test]
    async fn test_readable_state_missing_event_absent() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        mount(&server, "m.room.create", ResponseTemplate::new(200).set_body_json(json!({
            "type": "m.room.create", "sender": "@maker:example.org", "state_key": "", "content": {"room_version": "11"}
        }))).await;
        Mock::given(method("GET"))
            .and(path_regex(r"/state/"))
            .respond_with(not_found())
            .mount(server.server())
            .await;
        let Preview::Read(state) = room_state(&client, owned_room_id!("!r:example.org")).await
        else {
            panic!("a read");
        };
        assert_eq!(state.creator.as_deref(), Some("@maker:example.org"));
        assert!(state.power_users.is_empty());
    }

    #[async_test]
    async fn test_state_errors_map_to_kinds() {
        for (template, expected) in [
            (
                ResponseTemplate::new(403)
                    .set_body_json(json!({"errcode": "M_FORBIDDEN", "error": "not in room"})),
                Preview::NotReadable,
            ),
            (not_found(), Preview::NoCopy),
            (
                ResponseTemplate::new(500)
                    .set_body_json(json!({"errcode": "M_UNKNOWN", "error": "x"})),
                Preview::Unavailable,
            ),
        ] {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            Mock::given(method("GET"))
                .and(path_regex(r"/state/"))
                .respond_with(template)
                .mount(server.server())
                .await;
            assert_eq!(
                room_state(&client, owned_room_id!("!r:example.org")).await,
                expected
            );
        }
    }

    #[async_test]
    async fn test_rate_limit_is_retried_once() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path_regex(r"/state/m\.room\.create/?$"))
            .respond_with(
                ResponseTemplate::new(429)
                    .set_body_json(json!({"errcode": "M_LIMIT_EXCEEDED", "error": "slow"})),
            )
            .up_to_n_times(1)
            .mount(server.server())
            .await;
        mount(
            &server,
            "m.room.create",
            ResponseTemplate::new(200).set_body_json(json!({"room_version": "9"})),
        )
        .await;
        Mock::given(method("GET"))
            .and(path_regex(r"/state/"))
            .respond_with(not_found())
            .mount(server.server())
            .await;
        let state = room_state(&client, owned_room_id!("!r:example.org"))
            .await
            .read()
            .expect("a read");
        assert_eq!(state.room_version.as_deref(), Some("9"));
    }

    #[async_test]
    async fn test_non_json_body_reads_absent() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path_regex(r"/state/"))
            .respond_with(ResponseTemplate::new(200).set_body_string("{cut"))
            .mount(server.server())
            .await;
        // A body that doesn't parse is a request error, and the create event decides.
        let answer = room_state(&client, owned_room_id!("!r:example.org")).await;
        assert!(
            matches!(answer, Preview::Unavailable | Preview::Read(_)),
            "{answer:?}"
        );
    }
}
