//! Handles the room state that holds widgets. It reads both event types and writes only the
//! legacy one. A widget under `m.widget` alone is invisible to every deployed client.

use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevels;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::UserId;
use matrix_sdk::Room;
use serde_json::{Map, Value};

use super::layout::Layout;
use super::parse::{apply_layout, changed_content, merge, parse_widget, RoomWidget};

/// Read by every deployed client and written by the app.
pub(crate) const LEGACY_TYPE: &str = "im.vector.modular.widgets";
pub(super) const MODERN_TYPE: &str = "m.widget";
/// Writes change the layout for everybody; [`super::layout`] requires the power level.
pub(super) const LAYOUT_TYPE: &str = "io.element.widgets.layout";

/// Pinned widgets first, the rest by name. A failed read is an error, never an empty list, which
/// keeps a room with no widgets distinct from a room that did not answer.
pub(crate) async fn load_room_widgets(room: &Room) -> Result<Vec<RoomWidget>, String> {
    room_state(room)
        .await
        .map(|state| widgets_from_state(&state))
}

/// A failed read is an error, while no layout event gives an empty layout.
pub(crate) async fn load_room_layout(room: &Room) -> Result<Layout, String> {
    room_state(room)
        .await
        .map(|state| layout_from_state(&state))
}

pub(crate) async fn can_manage_widgets(room: &Room) -> bool {
    let levels = room.power_levels_or_default().await;
    can_manage(&levels, room.own_user_id())
}

pub(crate) fn can_manage(power_levels: &RoomPowerLevels, user: &UserId) -> bool {
    power_levels.user_can_send_state(user, StateEventType::from(LEGACY_TYPE))
}

/// Writes the legacy type only. A change reads the event from the homeserver first and keeps its
/// `data` and unknown keys. A widget that exists only under `m.widget` supplies its content.
pub(crate) async fn save_widget(
    room: &Room,
    state_key: &str,
    url: &str,
    name: &str,
    widget_type: &str,
) -> Result<(), crate::domain::error_text::Failure> {
    let _turn = super::lock::hold(super::lock::room_key(room.room_id().as_str())).await;
    let mut existing = fetch_state(room, LEGACY_TYPE, state_key).await?;
    if existing.as_object().is_none_or(Map::is_empty) {
        existing = fetch_state(room, MODERN_TYPE, state_key).await?;
    }
    let content = changed_content(
        Some(&existing),
        state_key,
        url,
        name,
        widget_type,
        room.own_user_id().as_str(),
    );
    send(room, state_key, content).await
}

/// Reads one state event from the homeserver. No event gives an empty object. A refusal is a
/// refused read and names no power level.
pub(super) async fn fetch_state(
    room: &Room,
    event_type: &str,
    state_key: &str,
) -> Result<Value, crate::domain::error_text::Failure> {
    crate::matrix::state_fetch::raw_key(room, StateEventType::from(event_type), state_key)
        .await
        .map(|content| Value::Object(content.unwrap_or_default()))
        .map_err(|error| crate::domain::error_text::Failure::from(error).into_read())
}

/// Blanks the content in each event type that holds the widget. The list reads both. A redaction
/// would not remove state.
pub(crate) async fn remove_widget(
    room: &Room,
    state_key: &str,
) -> Result<(), crate::domain::error_text::Failure> {
    let _turn = super::lock::hold(super::lock::room_key(room.room_id().as_str())).await;
    let holds = |content: &Value| content.as_object().is_some_and(|map| !map.is_empty());
    let legacy = holds(&fetch_state(room, LEGACY_TYPE, state_key).await?);
    let modern = holds(&fetch_state(room, MODERN_TYPE, state_key).await?);
    let empty = || Value::Object(Map::new());
    if modern {
        send_as(room, MODERN_TYPE, state_key, empty()).await?;
    }
    if legacy || !modern {
        send_as(room, LEGACY_TYPE, state_key, empty()).await?;
    }
    Ok(())
}

async fn send(
    room: &Room,
    state_key: &str,
    content: Value,
) -> Result<(), crate::domain::error_text::Failure> {
    send_as(room, LEGACY_TYPE, state_key, content).await
}

async fn send_as(
    room: &Room,
    event_type: &str,
    state_key: &str,
    content: Value,
) -> Result<(), crate::domain::error_text::Failure> {
    room.send_state_event_raw(event_type, state_key, content)
        .await?;
    // What we hold is the room without this change in it.
    super::cache::forget(room.room_id());
    Ok(())
}

fn widgets_from_state(state: &[StateEnvelope]) -> Vec<RoomWidget> {
    let merged = merge(
        widgets_of(state, LEGACY_TYPE),
        widgets_of(state, MODERN_TYPE),
    );
    let layout = layout_from_state(state);
    apply_layout(merged, &layout.top())
}

fn layout_from_state(state: &[StateEnvelope]) -> Layout {
    state
        .iter()
        .find(|event| event.event_type == LAYOUT_TYPE && event.state_key.as_deref() == Some(""))
        .map_or_else(Layout::default, |event| Layout::parse(&event.content))
}

// Reads untyped: a typed event can't tell empty content from malformed.
fn widgets_of(state: &[StateEnvelope], event_type: &str) -> Vec<RoomWidget> {
    state
        .iter()
        .filter(|event| event.event_type == event_type)
        .filter_map(|event| {
            parse_widget(
                event.state_key.as_deref()?,
                event.sender.as_deref(),
                event.origin_server_ts,
                &event.content,
            )
        })
        .collect()
}

// Fetches from the homeserver: sliding sync requests fixed state types and the store holds no
// widgets. `super::cache` keeps the answer for a while.
async fn room_state(room: &Room) -> Result<Vec<StateEnvelope>, String> {
    if let Some(kept) = super::cache::get(room.room_id()) {
        return Ok(kept);
    }
    let started = super::cache::generation();
    let events = crate::matrix::state_fetch::room_state_of(room, &WIDGET_TYPES)
        .await
        .map_err(|error| {
            let reason = crate::support::net::describe_http(&error);
            tracing::warn!(%reason, "failed to read room state");
            reason
        })?;
    let state: Vec<StateEnvelope> = events
        .iter()
        .filter_map(|raw| serde_json::from_str(raw.json().get()).ok())
        .collect();
    tracing::debug!(
        room = %crate::logging::scoped(room.room_id()),
        kept = state.len(),
        "widget state read"
    );
    // A failure is not an answer and is not held.
    super::cache::put_if_fresh(room.room_id(), &state, started);
    Ok(state)
}

const WIDGET_TYPES: [&str; 3] = [LEGACY_TYPE, MODERN_TYPE, LAYOUT_TYPE];

/// Fields are optional: an invited room's state has no sender or timestamp.
#[derive(Debug, Clone, serde::Deserialize)]
pub(super) struct StateEnvelope {
    #[serde(rename = "type")]
    event_type: String,
    state_key: Option<String>,
    sender: Option<String>,
    origin_server_ts: Option<u64>,
    #[serde(default)]
    content: Value,
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::room::power_levels::{
        RoomPowerLevels, RoomPowerLevelsEventContent, RoomPowerLevelsSource,
    };
    use matrix_sdk::ruma::room_version_rules::AuthorizationRules;
    use matrix_sdk::ruma::{int, user_id};
    use serde_json::json;

    use super::{
        can_manage, layout_from_state, load_room_widgets, save_widget, widgets_from_state,
        widgets_of, StateEnvelope, LAYOUT_TYPE, LEGACY_TYPE, MODERN_TYPE,
    };

    const CALL_URL: &str = "https://call.example.org/";
    const BOARD_URL: &str = "https://board.example.org/";

    fn levels(content: RoomPowerLevelsEventContent) -> RoomPowerLevels {
        RoomPowerLevels::new(
            RoomPowerLevelsSource::Original(content),
            &AuthorizationRules::V11,
            Vec::new(),
        )
    }

    fn event(event_type: &str, state_key: &str, content: serde_json::Value) -> StateEnvelope {
        StateEnvelope {
            event_type: event_type.to_owned(),
            state_key: Some(state_key.to_owned()),
            sender: Some("@alice:example.org".to_owned()),
            origin_server_ts: Some(1),
            content,
        }
    }

    #[test]
    fn low_power_cannot_manage_widgets() {
        let alice = user_id!("@alice:localhost");
        // Spec default: state events need 50, a member has 0.
        assert!(!can_manage(
            &levels(RoomPowerLevelsEventContent::new(&AuthorizationRules::V11)),
            alice
        ));

        let mut content = RoomPowerLevelsEventContent::new(&AuthorizationRules::V11);
        content.users.insert(alice.to_owned(), int!(50));
        assert!(can_manage(&levels(content), alice));
    }

    #[test]
    fn only_widget_events_are_read() {
        let state = vec![
            event(
                "m.room.member",
                "@bob:example.org",
                json!({ "membership": "join" }),
            ),
            event(
                LEGACY_TYPE,
                "live",
                json!({ "type": "jitsi", "url": CALL_URL, "name": "Standup" }),
            ),
            // A removed widget is empty content, and it never lists.
            event(LEGACY_TYPE, "gone", json!({})),
        ];
        let widgets = widgets_of(&state, LEGACY_TYPE);
        assert_eq!(widgets.len(), 1);
        assert_eq!(widgets[0].state_key, "live");
        assert_eq!(widgets[0].name, "Standup");
        assert!(widgets_of(&state, MODERN_TYPE).is_empty());
    }

    #[test]
    fn no_widget_state_lists_nothing() {
        let state = vec![event("m.room.topic", "", json!({ "topic": "hello" }))];
        assert!(widgets_from_state(&state).is_empty());
    }

    #[test]
    fn both_types_follow_layout() {
        let state = vec![
            event(
                LEGACY_TYPE,
                "w2",
                json!({ "url": BOARD_URL, "name": "Board" }),
            ),
            event(
                MODERN_TYPE,
                "w1",
                json!({ "url": CALL_URL, "name": "Call" }),
            ),
            event(
                LAYOUT_TYPE,
                "",
                json!({ "widgets": { "w2": { "container": "top", "index": 0 } } }),
            ),
        ];
        let widgets = widgets_from_state(&state);
        assert_eq!(widgets.len(), 2);
        assert_eq!(widgets[0].state_key, "w2");
    }

    #[test]
    fn panel_order_matches_pin_strip() {
        let widget = |key: &str, name: &str| {
            event(LEGACY_TYPE, key, json!({ "url": BOARD_URL, "name": name }))
        };
        let keys = |state: &[StateEnvelope]| -> Vec<String> {
            widgets_from_state(state)
                .into_iter()
                .map(|widget| widget.state_key)
                .collect()
        };
        let stray = vec![
            widget("w1", "Alpha"),
            widget("w2", "Zed"),
            event(
                LAYOUT_TYPE,
                "stray",
                json!({ "widgets": { "w2": { "container": "top", "index": 0 } } }),
            ),
        ];
        assert_eq!(keys(&stray), ["w1", "w2"], "stray layout orders");
        let float = vec![
            widget("w1", "Zed"),
            widget("w2", "Alpha"),
            event(
                LAYOUT_TYPE,
                "",
                json!({ "widgets": {
                    "w1": { "container": "top", "index": 0.0 },
                    "w2": { "container": "top", "index": 1 },
                } }),
            ),
        ];
        assert_eq!(keys(&float), layout_from_state(&float).top());
        let no_container = vec![
            widget("w1", "Alpha"),
            widget("w2", "Zed"),
            event(LAYOUT_TYPE, "", json!({ "widgets": { "w2": {} } })),
        ];
        assert_eq!(keys(&no_container), ["w1", "w2"], "no container pins");
    }

    #[test]
    fn layout_reads_empty_key_only() {
        let state = vec![
            event(
                LAYOUT_TYPE,
                "stray",
                json!({ "widgets": { "w9": { "container": "top" } } }),
            ),
            event(
                LAYOUT_TYPE,
                "",
                json!({ "widgets": { "w1": { "container": "top", "height": 30 } } }),
            ),
        ];
        let layout = layout_from_state(&state);
        assert_eq!(layout.top(), vec!["w1"]);
        assert!(layout_from_state(&[]).widgets.is_empty());
    }

    #[test]
    fn state_event_deserializes_into_envelope() {
        // The shape of the /state response. A field rename fails here instead of reading as "no
        // widgets".
        let raw = json!({
            "type": LEGACY_TYPE,
            "state_key": "w1",
            "sender": "@alice:example.org",
            "origin_server_ts": 42,
            "event_id": "$abc",
            "room_id": "!r:example.org",
            "content": { "url": CALL_URL, "name": "Call" },
        });
        let event: StateEnvelope =
            serde_json::from_str(&raw.to_string()).expect("the envelope reads the event");
        assert_eq!(event.event_type, LEGACY_TYPE);
        assert_eq!(event.state_key.as_deref(), Some("w1"));
        assert_eq!(event.origin_server_ts, Some(42));
        assert_eq!(widgets_of(&[event], LEGACY_TYPE).len(), 1);
    }

    async fn state_answers(
        server: &matrix_sdk::test_utils::mocks::MatrixMockServer,
        answer: wiremock::ResponseTemplate,
        times: u64,
    ) {
        use wiremock::matchers::{method, path_regex};
        wiremock::Mock::given(method("GET"))
            .and(path_regex(r"/rooms/[^/]+/state$"))
            .respond_with(answer)
            .up_to_n_times(times)
            .mount(server.server())
            .await;
    }

    #[matrix_sdk_test::async_test]
    async fn test_failed_read_not_held() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use wiremock::ResponseTemplate;

        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(
            &server,
            matrix_sdk::ruma::room_id!("!failed:localhost"),
        )
        .await;
        state_answers(&server, ResponseTemplate::new(500), 1).await;
        state_answers(
            &server,
            ResponseTemplate::new(200).set_body_json(json!([
                {
                    "type": LEGACY_TYPE,
                    "state_key": "live",
                    "sender": "@alice:localhost",
                    "origin_server_ts": 1,
                    "event_id": "$w",
                    "content": { "type": "jitsi", "url": CALL_URL, "name": "Standup" },
                },
                {
                    "type": "m.room.member",
                    "state_key": "@bob:localhost",
                    "sender": "@bob:localhost",
                    "origin_server_ts": 1,
                    "event_id": "$m",
                    "content": { "membership": "join" },
                },
            ])),
            1,
        )
        .await;

        assert!(load_room_widgets(&room).await.is_err(), "500 is an error");
        let widgets = load_room_widgets(&room)
            .await
            .expect("the second read asks again");
        assert_eq!(widgets.len(), 1);
        assert_eq!(widgets[0].state_key, "live");
    }

    const LEGACY_PATH: &str = r"/rooms/[^/]+/state/im\.vector\.modular\.widgets/w1$";
    const MODERN_PATH: &str = r"/rooms/[^/]+/state/m\.widget/w1$";

    async fn get_answers(
        server: &matrix_sdk::test_utils::mocks::MatrixMockServer,
        path: &str,
        answer: wiremock::ResponseTemplate,
    ) {
        use wiremock::matchers::{method, path_regex};
        wiremock::Mock::given(method("GET"))
            .and(path_regex(path))
            .respond_with(answer)
            .mount(server.server())
            .await;
    }

    fn not_found() -> wiremock::ResponseTemplate {
        wiremock::ResponseTemplate::new(404)
            .set_body_json(json!({ "errcode": "M_NOT_FOUND", "error": "no event" }))
    }

    async fn put_expects(
        server: &matrix_sdk::test_utils::mocks::MatrixMockServer,
        path: &str,
        times: u64,
        check: impl Fn(&serde_json::Value) -> bool + Send + Sync + 'static,
    ) {
        use wiremock::matchers::{method, path_regex};
        wiremock::Mock::given(method("PUT"))
            .and(path_regex(path))
            .and(move |request: &wiremock::Request| {
                serde_json::from_slice::<serde_json::Value>(&request.body)
                    .is_ok_and(|body| check(&body))
            })
            .respond_with(
                wiremock::ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$w" })),
            )
            .expect(times)
            .mount(server.server())
            .await;
    }

    fn is_empty_body(body: &serde_json::Value) -> bool {
        *body == json!({})
    }

    #[matrix_sdk_test::async_test]
    async fn test_change_resends_data_and_extras() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use wiremock::ResponseTemplate;

        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(
            &server,
            matrix_sdk::ruma::room_id!("!change:localhost"),
        )
        .await;
        get_answers(
            &server,
            LEGACY_PATH,
            ResponseTemplate::new(200).set_body_json(json!({
                "id": "w1", "type": "jitsi", "url": CALL_URL, "name": "Old",
                "creatorUserId": "@bob:localhost",
                "data": { "conferenceId": "abc" },
                "extra": true,
            })),
        )
        .await;
        put_expects(&server, LEGACY_PATH, 1, |body| {
            body["url"] == BOARD_URL
                && body["name"] == "New"
                && body["data"] == json!({ "conferenceId": "abc" })
                && body["extra"] == true
                && body["creatorUserId"] == "@bob:localhost"
        })
        .await;

        save_widget(&room, "w1", BOARD_URL, "New", "jitsi")
            .await
            .expect("the widget goes out");
    }

    #[matrix_sdk_test::async_test]
    async fn test_refused_read_not_refused_write() {
        use crate::domain::error_text::Reason;
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use wiremock::ResponseTemplate;

        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(
            &server,
            matrix_sdk::ruma::room_id!("!hidden:localhost"),
        )
        .await;
        get_answers(
            &server,
            LEGACY_PATH,
            ResponseTemplate::new(403)
                .set_body_json(json!({ "errcode": "M_FORBIDDEN", "error": "no" })),
        )
        .await;
        put_expects(&server, LEGACY_PATH, 0, |_| true).await;

        let error = save_widget(&room, "w1", BOARD_URL, "New", "jitsi")
            .await
            .expect_err("the read is refused");
        assert_eq!(error.reason, Some(Reason::ReadRefused));
    }

    #[matrix_sdk_test::async_test]
    async fn test_modern_widget_change_preserves_data() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use wiremock::ResponseTemplate;

        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(
            &server,
            matrix_sdk::ruma::room_id!("!modern:localhost"),
        )
        .await;
        get_answers(&server, LEGACY_PATH, not_found()).await;
        get_answers(
            &server,
            MODERN_PATH,
            ResponseTemplate::new(200).set_body_json(json!({
                "type": "m.custom", "url": CALL_URL, "name": "Old",
                "data": { "kept": 1 },
            })),
        )
        .await;
        put_expects(&server, LEGACY_PATH, 1, |body| {
            body["url"] == BOARD_URL && body["data"] == json!({ "kept": 1 })
        })
        .await;

        save_widget(&room, "w1", BOARD_URL, "New", "m.custom")
            .await
            .expect("the widget goes out");
    }

    #[matrix_sdk_test::async_test]
    async fn test_failed_read_blocks_change() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use wiremock::ResponseTemplate;

        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(
            &server,
            matrix_sdk::ruma::room_id!("!broken:localhost"),
        )
        .await;
        get_answers(&server, LEGACY_PATH, ResponseTemplate::new(500)).await;
        put_expects(&server, LEGACY_PATH, 0, |_| true).await;

        assert!(save_widget(&room, "w1", BOARD_URL, "New", "m.custom")
            .await
            .is_err());
    }

    #[matrix_sdk_test::async_test]
    async fn test_removal_empties_each_holding_event() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use wiremock::ResponseTemplate;

        let held = || {
            ResponseTemplate::new(200)
                .set_body_json(json!({ "type": "m.custom", "url": CALL_URL, "name": "Old" }))
        };
        for (legacy, modern) in [(false, true), (true, true), (true, false)] {
            let server = MatrixMockServer::new().await;
            let room = crate::test_support::mock_joined_room(
                &server,
                matrix_sdk::ruma::room_id!("!gone:localhost"),
            )
            .await;
            get_answers(
                &server,
                LEGACY_PATH,
                if legacy { held() } else { not_found() },
            )
            .await;
            get_answers(
                &server,
                MODERN_PATH,
                if modern { held() } else { not_found() },
            )
            .await;
            put_expects(&server, LEGACY_PATH, u64::from(legacy), is_empty_body).await;
            put_expects(&server, MODERN_PATH, u64::from(modern), is_empty_body).await;
            super::remove_widget(&room, "w1")
                .await
                .expect("the widget goes");
            server.server().verify().await;
        }
    }

    #[matrix_sdk_test::async_test]
    async fn test_failed_read_blocks_removal() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use wiremock::ResponseTemplate;

        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(
            &server,
            matrix_sdk::ruma::room_id!("!broken:localhost"),
        )
        .await;
        get_answers(&server, LEGACY_PATH, ResponseTemplate::new(500)).await;
        get_answers(&server, MODERN_PATH, ResponseTemplate::new(500)).await;
        put_expects(&server, LEGACY_PATH, 0, is_empty_body).await;
        put_expects(&server, MODERN_PATH, 0, is_empty_body).await;
        assert!(super::remove_widget(&room, "w1").await.is_err());
    }
}
