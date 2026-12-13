//! Reads `io.element.widgets.layout` room state (empty state key): where each widget shows.
//! Entries parse untyped and bad ones are skipped, as the content is attacker-controlled.

use std::collections::BTreeMap;

use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevels;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::UserId;
use matrix_sdk::Room;
use serde_json::{Map, Value};

use super::state::LAYOUT_TYPE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Container {
    Top,
    Right,
    /// The main area, in place of the timeline.
    Center,
}

impl Container {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Right => "right",
            Self::Center => "center",
        }
    }

    fn parse(raw: &str) -> Option<Self> {
        match raw {
            "top" => Some(Self::Top),
            "right" => Some(Self::Right),
            "center" => Some(Self::Center),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Placement {
    pub container: Option<Container>,
    pub index: Option<u32>,
    /// Share of the top container's width, in percent.
    pub width: Option<u32>,
    /// Height of the top container, in percent of the room view.
    pub height: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Layout {
    pub widgets: BTreeMap<String, Placement>,
}

impl Layout {
    pub(crate) fn parse(content: &Value) -> Self {
        let widgets = content
            .get("widgets")
            .and_then(Value::as_object)
            .map(|map| {
                map.iter()
                    .filter(|(id, _)| !id.is_empty())
                    .filter_map(|(id, entry)| Some((id.clone(), placement(entry)?)))
                    .collect()
            })
            .unwrap_or_default();
        Self { widgets }
    }

    /// IDs in the top container, in index order. An entry with no index goes last, and equal
    /// indexes keep ID order.
    pub(crate) fn top(&self) -> Vec<&str> {
        let mut top: Vec<(&str, u32)> = self
            .widgets
            .iter()
            .filter(|(_, p)| p.container == Some(Container::Top))
            .map(|(id, p)| (id.as_str(), p.index.unwrap_or(u32::MAX)))
            .collect();
        top.sort_by_key(|(_, index)| *index);
        top.into_iter().map(|(id, _)| id).collect()
    }

    #[cfg(any(test, feature = "web-embed"))]
    pub(crate) fn top_height(&self) -> Option<u32> {
        self.top()
            .into_iter()
            .find_map(|id| self.widgets.get(id).and_then(|placement| placement.height))
    }
}

fn placement(entry: &Value) -> Option<Placement> {
    let object = entry.as_object()?;
    Some(Placement {
        container: object
            .get("container")
            .and_then(Value::as_str)
            .and_then(Container::parse),
        index: number(object.get("index")),
        width: percent(object.get("width")),
        height: percent(object.get("height")),
    })
}

// A non-negative whole number. Other clients can write a float.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the range is checked first"
)]
fn number(value: Option<&Value>) -> Option<u32> {
    let value = value?;
    if let Some(n) = value.as_u64() {
        return u32::try_from(n).ok();
    }
    let f = value.as_f64()?;
    (f.is_finite() && f >= 0.0 && f <= f64::from(u32::MAX)).then_some(f as u32)
}

fn percent(value: Option<&Value>) -> Option<u32> {
    number(value).filter(|n| (1..=100).contains(n))
}

// Only that widget's entry changes, and only its container and index. Other keys and widgets stay.
fn place(raw: Value, widget_id: &str, container: Container, index: u32) -> Value {
    let mut root = match raw {
        Value::Object(map) => map,
        _ => Map::new(),
    };
    let widgets = root
        .entry("widgets")
        .or_insert_with(|| Value::Object(Map::new()));
    if !widgets.is_object() {
        *widgets = Value::Object(Map::new());
    }
    let Some(widgets) = widgets.as_object_mut() else {
        return Value::Object(root);
    };
    let entry = widgets
        .entry(widget_id.to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    if !entry.is_object() {
        *entry = Value::Object(Map::new());
    }
    if let Some(entry) = entry.as_object_mut() {
        entry.insert("container".into(), container.as_str().into());
        entry.insert("index".into(), index.into());
    }
    Value::Object(root)
}

pub(crate) async fn can_edit_layout(room: &Room) -> bool {
    let levels = room.power_levels_or_default().await;
    can_send_layout(&levels, room.own_user_id())
}

pub(crate) fn can_send_layout(power_levels: &RoomPowerLevels, user: &UserId) -> bool {
    power_levels.user_can_send_state(user, StateEventType::from(LAYOUT_TYPE))
}

pub(crate) fn next_top_index(layout: &Layout) -> u32 {
    layout
        .widgets
        .values()
        .filter(|placement| placement.container == Some(Container::Top))
        .filter_map(|placement| placement.index)
        .max()
        .map_or(0, |index| index.saturating_add(1))
}

/// Pins `widget_id` after the other pinned widgets, or moves it to the side panel, for every
/// member. One write per room at a time. It reads the layout from the homeserver, takes the
/// index from that read and patches the raw JSON. State has no compare-and-swap, and reading the
/// store could undo a newer change.
pub(crate) async fn set_pinned(
    room: &Room,
    widget_id: &str,
    pin: bool,
) -> Result<(), crate::domain::error_text::Failure> {
    let _turn = super::lock::hold(super::lock::room_key(room.room_id().as_str())).await;
    let current = super::state::fetch_state(room, LAYOUT_TYPE, "").await?;
    let (container, index) = if pin {
        (Container::Top, next_top_index(&Layout::parse(&current)))
    } else {
        (Container::Right, 0)
    };
    let content = place(current, widget_id, container, index);
    room.send_state_event_raw(LAYOUT_TYPE, "", content).await?;
    super::cache::forget(room.room_id());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn empty_or_bad_layout_default() {
        assert_eq!(Layout::parse(&json!({})), Layout::default());
        assert_eq!(Layout::parse(&Value::Null), Layout::default());
        assert_eq!(
            Layout::parse(&json!({ "widgets": [1, 2] })),
            Layout::default()
        );
        assert_eq!(Layout::parse(&json!("text")), Layout::default());
    }

    #[test]
    fn layout_reads_fields_skips_unknown() {
        let layout = Layout::parse(&json!({
            "extra": true,
            "widgets": { "w1": {
                "container": "top", "index": 2, "width": 50, "height": 30, "x": "y"
            } }
        }));
        assert_eq!(
            layout.widgets["w1"],
            Placement {
                container: Some(Container::Top),
                index: Some(2),
                width: Some(50),
                height: Some(30),
            }
        );
        assert!(!layout.widgets.contains_key("missing"));
    }

    #[test]
    fn malformed_entry_skipped_field_absent() {
        let layout = Layout::parse(&json!({ "widgets": {
            "text": "top",
            "list": [1],
            "": { "container": "top" },
            "bad": { "container": "left", "index": -1, "height": "big", "width": 1e20 },
            "float": { "index": 1.7 },
        } }));
        assert_eq!(layout.widgets.len(), 2);
        assert_eq!(layout.widgets["bad"], Placement::default());
        assert_eq!(layout.widgets["float"].index, Some(1));
    }

    #[test]
    fn size_percent_one_to_hundred() {
        let layout = Layout::parse(&json!({ "widgets": {
            "a": { "container": "top", "height": 0, "width": 101 },
            "b": { "container": "top", "height": 100, "width": 1 },
            "c": { "container": "top", "height": 33.6, "width": -5 },
        } }));
        assert_eq!(
            (layout.widgets["a"].height, layout.widgets["a"].width),
            (None, None)
        );
        assert_eq!(
            (layout.widgets["b"].height, layout.widgets["b"].width),
            (Some(100), Some(1))
        );
        assert_eq!(
            (layout.widgets["c"].height, layout.widgets["c"].width),
            (Some(33), None)
        );
    }

    #[test]
    fn top_height_is_first_pinned() {
        let layout = Layout::parse(&json!({ "widgets": {
            "a": { "container": "top", "index": 0 },
            "b": { "container": "top", "index": 1, "height": 40 },
            "c": { "container": "top", "index": 2, "height": 70 },
            "d": { "container": "right", "height": 90 },
        } }));
        assert_eq!(layout.top_height(), Some(40));
        assert_eq!(Layout::default().top_height(), None);
    }

    #[test]
    fn top_index_order_none_last() {
        let layout = Layout::parse(&json!({ "widgets": {
            "a": { "container": "top" },
            "b": { "container": "top", "index": 1 },
            "c": { "container": "right", "index": 0 },
            "d": { "container": "top", "index": 0 },
            "e": { "index": 0 },
        } }));
        assert_eq!(layout.top(), vec!["d", "b", "a"]);
    }

    #[test]
    fn place_change_preserves_other_widgets() {
        let raw = json!({
            "other": 1,
            "widgets": {
                "w1": { "container": "right", "height": 40, "custom": "keep" },
                "w2": { "container": "top", "index": 0 },
            }
        });
        let out = place(raw, "w1", Container::Top, 1);
        assert_eq!(
            out,
            json!({
                "other": 1,
                "widgets": {
                    "w1": { "container": "top", "index": 1, "height": 40, "custom": "keep" },
                    "w2": { "container": "top", "index": 0 },
                }
            })
        );
    }

    #[test]
    fn place_change_adds_missing_entry() {
        let out = place(json!({}), "w1", Container::Right, 0);
        assert_eq!(
            out,
            json!({ "widgets": { "w1": { "container": "right", "index": 0 } } })
        );
    }

    #[test]
    fn bad_raw_content_replaced() {
        let expected = json!({ "widgets": { "w": { "container": "top", "index": 2 } } });
        let at = |raw| place(raw, "w", Container::Top, 2);
        assert_eq!(at(Value::Null), expected);
        assert_eq!(at(json!([1])), expected);
        assert_eq!(at(json!({ "widgets": 3 })), expected);
        assert_eq!(at(json!({ "widgets": { "w": "x" } })), expected);
    }

    #[test]
    fn patched_layout_reads_back() {
        let out = place(json!({}), "w", Container::Center, 0);
        assert_eq!(
            Layout::parse(&out).widgets["w"].container,
            Some(Container::Center)
        );
    }

    #[test]
    fn low_power_cannot_write_layout() {
        use matrix_sdk::ruma::events::room::power_levels::{
            RoomPowerLevelsEventContent, RoomPowerLevelsSource,
        };
        use matrix_sdk::ruma::room_version_rules::AuthorizationRules;
        use matrix_sdk::ruma::{int, user_id};

        let alice = user_id!("@alice:localhost");
        let levels = |content| {
            RoomPowerLevels::new(
                RoomPowerLevelsSource::Original(content),
                &AuthorizationRules::V11,
                Vec::new(),
            )
        };
        let content = RoomPowerLevelsEventContent::new(&AuthorizationRules::V11);
        assert!(!can_send_layout(&levels(content), alice));

        let mut content = RoomPowerLevelsEventContent::new(&AuthorizationRules::V11);
        content.users.insert(alice.to_owned(), int!(50));
        assert!(can_send_layout(&levels(content), alice));
    }

    // Mounts the layout read and the expected write, then pins or unpins `w`. A `None` write
    // expects no PUT.
    async fn pin_against(
        room_id: &str,
        read: wiremock::ResponseTemplate,
        written: Option<Value>,
        pin: bool,
    ) -> Result<(), crate::domain::error_text::Failure> {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use wiremock::matchers::{body_json, method, path_regex};
        use wiremock::{Mock, ResponseTemplate};

        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room_id = matrix_sdk::ruma::RoomId::parse(room_id).expect("a room id");
        let room = server.sync_joined_room(&client, &room_id).await;
        let path = r"/rooms/[^/]+/state/io\.element\.widgets\.layout/?$";
        Mock::given(method("GET"))
            .and(path_regex(path))
            .respond_with(read)
            .expect(if written.is_some() { 1..2 } else { 1..u64::MAX })
            .mount(server.server())
            .await;
        let put = Mock::given(method("PUT")).and(path_regex(path));
        let put = match &written {
            Some(body) => put.and(body_json(body)),
            None => put,
        };
        put.respond_with(ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$l" })))
            .expect(u64::from(written.is_some()))
            .mount(server.server())
            .await;
        set_pinned(&room, "w", pin).await
    }

    #[matrix_sdk_test::async_test]
    async fn test_write_adds_to_stored_layout() {
        let read = wiremock::ResponseTemplate::new(200).set_body_json(json!({
            "keep": 1,
            "widgets": { "other": { "container": "top", "index": 0 } },
        }));
        let written = json!({
            "keep": 1,
            "widgets": {
                "other": { "container": "top", "index": 0 },
                "w": { "container": "top", "index": 1 },
            },
        });
        pin_against("!layout:localhost", read, Some(written), true)
            .await
            .expect("the layout goes out");
    }

    #[matrix_sdk_test::async_test]
    async fn test_missing_layout_starts_empty() {
        let read = wiremock::ResponseTemplate::new(404).set_body_json(json!({
            "errcode": "M_NOT_FOUND", "error": "no event",
        }));
        let written = json!({ "widgets": { "w": { "container": "right", "index": 0 } } });
        pin_against("!none:localhost", read, Some(written), false)
            .await
            .expect("the layout goes out");
    }

    #[test]
    fn next_index_follows_last_pin() {
        assert_eq!(next_top_index(&Layout::default()), 0);
        let pinned = Layout::parse(&json!({ "widgets": {
            "a": { "container": "top", "index": 4 },
            "b": { "container": "top", "index": 1 },
            "c": { "container": "right", "index": 9 },
        }}));
        assert_eq!(next_top_index(&pinned), 5);
        let full = Layout::parse(&json!({ "widgets": {
            "a": { "container": "top", "index": u32::MAX },
        }}));
        assert_eq!(next_top_index(&full), u32::MAX, "no overflow");
    }

    // The pin index comes from the read just before the write: another member can pin in between.
    #[matrix_sdk_test::async_test]
    async fn test_pin_takes_fresh_index() {
        let read = wiremock::ResponseTemplate::new(200).set_body_json(json!({
            "widgets": { "late": { "container": "top", "index": 4 } },
        }));
        let written = json!({
            "widgets": {
                "late": { "container": "top", "index": 4 },
                "w": { "container": "top", "index": 5 },
            },
        });
        pin_against("!fresh:localhost", read, Some(written), true)
            .await
            .expect("the layout goes out");
    }

    #[matrix_sdk_test::async_test]
    async fn test_failed_read_sends_nothing() {
        let read = wiremock::ResponseTemplate::new(500);
        assert!(pin_against("!fail:localhost", read, None, true)
            .await
            .is_err());
    }
}
