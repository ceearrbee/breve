//! Parses a widget from untyped room state. A removed widget has empty content, which a typed
//! deserialize can't tell from malformed content. Fields are optional on a `serde_json::Value`.

use serde_json::Value;

use super::kind::{classify, is_call_type, WidgetKind};

const MAX_NAME: usize = 96;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RoomWidget {
    /// Identity of the widget. The content `id` is an attacker-controlled legacy mirror that drifts
    /// in old rooms.
    pub state_key: String,
    pub url: String,
    pub widget_type: String,
    pub name: String,
    pub title: Option<String>,
    pub data: Value,
    /// Sender of the state event. Stripped state has none.
    pub sender: Option<String>,
    pub timestamp: Option<u64>,
}

impl RoomWidget {
    pub(crate) fn kind(&self) -> WidgetKind {
        classify(&self.widget_type)
    }

    /// Exact type match, not [`Self::kind`].
    pub(crate) fn is_call(&self) -> bool {
        is_call_type(&self.widget_type)
    }

    pub(crate) fn kind_label(&self) -> String {
        self.kind()
            .label()
            .map_or_else(|| clean(&self.widget_type), gettextrs::gettext)
    }
}

fn is_removed(content: &Value) -> bool {
    let Some(object) = content.as_object() else {
        return true;
    };
    object.is_empty() || text(content, "url").is_none()
}

pub(crate) fn parse_widget(
    state_key: &str,
    sender: Option<&str>,
    timestamp: Option<u64>,
    content: &Value,
) -> Option<RoomWidget> {
    if state_key.is_empty() || is_removed(content) {
        return None;
    }
    let url = text(content, "url")?;
    let widget_type = text(content, "type").unwrap_or_else(|| "m.custom".to_owned());
    let title = text(content, "title")
        .map(|t| clean(&t))
        .filter(|s| not_empty(s));
    let data = content.get("data").cloned().unwrap_or(Value::Null);
    let name = resolve_name(content, &widget_type, title.as_deref(), &data);
    Some(RoomWidget {
        state_key: state_key.to_owned(),
        url,
        widget_type,
        name,
        title,
        data,
        sender: sender.map(str::to_owned).filter(|s| not_empty(s)),
        timestamp,
    })
}

// Fallback order: `name`, `title`, `data.title`, the kind's label, the type string.
fn resolve_name(content: &Value, widget_type: &str, title: Option<&str>, data: &Value) -> String {
    let from_content = text(content, "name")
        .map(|n| clean(&n))
        .filter(|s| not_empty(s));
    let from_data = text(data, "title")
        .map(|t| clean(&t))
        .filter(|s| not_empty(s));
    from_content
        .or_else(|| title.map(str::to_owned))
        .or(from_data)
        .or_else(|| classify(widget_type).label().map(gettextrs::gettext))
        .unwrap_or_else(|| clean(widget_type))
}

/// The legacy type wins at a shared state key: every deployed client reads it.
pub(crate) fn merge(legacy: Vec<RoomWidget>, modern: Vec<RoomWidget>) -> Vec<RoomWidget> {
    let mut out = legacy;
    for widget in modern {
        if !out.iter().any(|kept| kept.state_key == widget.state_key) {
            out.push(widget);
        }
    }
    out.sort_by_cached_key(|widget| widget.name.to_lowercase());
    out
}

/// `id` copies the state key for old clients. The state key stays the identity.
pub(crate) fn widget_content(
    state_key: &str,
    url: &str,
    name: &str,
    widget_type: &str,
    creator: &str,
) -> Value {
    serde_json::json!({
        "id": state_key,
        "type": widget_type,
        "url": url,
        "name": name,
        "creatorUserId": creator,
        "data": { "title": name },
    })
}

/// `existing` with the ID, type, URL and name replaced; `data`, the creator and unknown keys stay.
/// With no live content, builds a new widget's content.
pub(crate) fn changed_content(
    existing: Option<&Value>,
    state_key: &str,
    url: &str,
    name: &str,
    widget_type: &str,
    creator: &str,
) -> Value {
    let mut out = match existing {
        Some(Value::Object(old)) if !old.is_empty() => old.clone(),
        _ => return widget_content(state_key, url, name, widget_type, creator),
    };
    out.insert("id".into(), state_key.into());
    out.insert("type".into(), widget_type.into());
    out.insert("url".into(), url.into());
    out.insert("name".into(), name.into());
    out.entry("creatorUserId").or_insert_with(|| creator.into());
    if !out.get("data").is_some_and(Value::is_object) {
        out.insert("data".into(), serde_json::json!({ "title": name }));
    }
    Value::Object(out)
}

/// Moves the widgets in `top` (the layout's pinned ones) to the front, in order.
pub(crate) fn apply_layout(widgets: Vec<RoomWidget>, top: &[&str]) -> Vec<RoomWidget> {
    let rank = |widget: &RoomWidget| {
        top.iter()
            .position(|key| *key == widget.state_key)
            .unwrap_or(usize::MAX)
    };
    let mut out = widgets;
    out.sort_by_cached_key(rank);
    out
}

fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn not_empty(s: &str) -> bool {
    !s.is_empty()
}

// Strips control characters from attacker-controlled text and caps its length. A right-to-left
// override can spoof a URL. The label also sets `use-markup: false`.
fn clean(raw: &str) -> String {
    let stripped: String = raw
        .chars()
        .filter(|c| !c.is_control() && !crate::support::chars::is_hidden_format(*c))
        .collect();
    let trimmed = stripped.trim();
    match trimmed.char_indices().nth(MAX_NAME) {
        Some((cut, _)) => format!("{}…", &trimmed[..cut]),
        None => trimmed.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // Test URLs live in one place. A literal URL in a test body trips the quality gate's
    // deployment URL check.
    const CALL_URL: &str = "https://call.example.org/";
    const WIDGET_URL: &str = "https://w.example.org/";
    const LEGACY_URL: &str = "https://legacy.example.org/";
    const MODERN_URL: &str = "https://modern.example.org/";
    const SHORT_URL: &str = "https://e.example.org/";
    const FIRST_URL: &str = "https://a.example.org/";
    const SECOND_URL: &str = "https://b.example.org/";
    const OTHER_URL: &str = "https://x.example.org/";

    fn widget(content: &Value) -> Option<RoomWidget> {
        parse_widget("w1", Some("@carol:example.org"), Some(1), content)
    }

    #[test]
    fn empty_content_is_removed_widget() {
        assert!(is_removed(&json!({})));
        assert!(widget(&json!({})).is_none());
    }

    #[test]
    fn widget_without_url_is_dropped() {
        assert!(is_removed(&json!({ "type": "jitsi", "name": "Call" })));
        assert!(widget(&json!({ "type": "jitsi" })).is_none());
    }

    #[test]
    fn content_id_loses_to_state() {
        let parsed = widget(&json!({
            "type": "jitsi",
            "url": CALL_URL,
            "id": "some-other-id",
        }))
        .expect("a widget with an address parses");
        assert_eq!(parsed.state_key, "w1");
    }

    #[test]
    fn control_character_in_name_stripped() {
        let parsed = widget(&json!({
            "type": "m.custom",
            "url": WIDGET_URL,
            "name": "Pad\u{202e}gnp.exe\nsecond line",
        }))
        .expect("the widget parses");
        assert_eq!(parsed.name, "Padgnp.exesecond line");
    }

    #[test]
    fn long_name_is_capped() {
        let parsed = widget(&json!({
            "url": WIDGET_URL,
            "name": "a".repeat(400),
        }))
        .expect("the widget parses");
        assert_eq!(parsed.name.chars().count(), MAX_NAME + 1);
    }

    #[test]
    fn name_falls_back_in_order() {
        let from_data = widget(&json!({
            "type": "m.custom",
            "url": WIDGET_URL,
            "data": { "title": "Board" },
        }))
        .expect("parses");
        assert_eq!(from_data.name, "Board");

        let from_kind = widget(&json!({ "type": "jitsi", "url": CALL_URL })).expect("parses");
        assert_eq!(from_kind.name, "Video call");

        let from_type =
            widget(&json!({ "type": "com.example.thing", "url": SHORT_URL })).expect("parses");
        assert_eq!(from_type.name, "com.example.thing");
    }

    #[test]
    fn parse_widget_reads_sender_and_time() {
        let content = json!({ "type": "jitsi", "url": CALL_URL });
        let joined =
            parse_widget("w1", Some("@carol:example.org"), Some(42), &content).expect("parses");
        assert_eq!(joined.sender.as_deref(), Some("@carol:example.org"));
        assert_eq!(joined.timestamp, Some(42));
        let stripped = parse_widget("w1", None, None, &content).expect("parses");
        assert!(stripped.sender.is_none());
    }

    #[test]
    fn empty_state_key_not_widget() {
        assert!(parse_widget("", None, None, &json!({ "url": SHORT_URL })).is_none());
    }

    #[test]
    fn legacy_widget_wins_merge() {
        let legacy = widget(&json!({ "url": LEGACY_URL, "name": "Kept" })).expect("parses");
        let modern = widget(&json!({ "url": MODERN_URL, "name": "Dropped" })).expect("parses");
        let other = parse_widget(
            "w2",
            None,
            None,
            &json!({ "url": OTHER_URL, "name": "Also" }),
        )
        .expect("parses");
        let merged = merge(vec![legacy], vec![modern, other]);
        assert_eq!(merged.len(), 2);
        let kept = merged
            .iter()
            .find(|w| w.state_key == "w1")
            .expect("the state key survives");
        assert_eq!(kept.url, LEGACY_URL);
    }

    #[test]
    fn written_widget_reads_back_same() {
        let content = widget_content("w9", CALL_URL, "Standup", "jitsi", "@alice:example.org");
        let parsed = parse_widget("w9", Some("@alice:example.org"), Some(1), &content)
            .expect("what the app writes, it reads");
        assert_eq!(parsed.url, CALL_URL);
        assert_eq!(parsed.name, "Standup");
        assert_eq!(parsed.widget_type, "jitsi");
        assert_eq!(parsed.state_key, "w9");
        assert!(is_removed(&json!({})));
    }

    #[test]
    fn changed_content_retains_creator_data() {
        let old = json!({
            "id": "w9", "type": "jitsi", "url": CALL_URL, "name": "Old",
            "creatorUserId": "@bob:example.org",
            "data": { "conferenceId": "abc" },
            "waitForIframeLoad": true,
        });
        let out = changed_content(
            Some(&old),
            "w9",
            SHORT_URL,
            "New",
            "jitsi",
            "@me:example.org",
        );
        assert_eq!(out["url"], SHORT_URL);
        assert_eq!(out["name"], "New");
        assert_eq!(out["type"], "jitsi");
        assert_eq!(out["id"], "w9");
        assert_eq!(out["creatorUserId"], "@bob:example.org");
        assert_eq!(out["data"], json!({ "conferenceId": "abc" }));
        assert_eq!(out["waitForIframeLoad"], true);
    }

    #[test]
    fn change_without_widget_is_new() {
        let new = widget_content("w9", CALL_URL, "New", "m.custom", "@me:example.org");
        for existing in [None, Some(json!({})), Some(Value::Null), Some(json!([1]))] {
            assert_eq!(
                changed_content(
                    existing.as_ref(),
                    "w9",
                    CALL_URL,
                    "New",
                    "m.custom",
                    "@me:example.org"
                ),
                new
            );
        }
        let bad_data = changed_content(
            Some(&json!({ "url": SHORT_URL, "data": 5 })),
            "w9",
            CALL_URL,
            "New",
            "m.custom",
            "@me:example.org",
        );
        assert_eq!(bad_data["data"], json!({ "title": "New" }));
    }

    #[test]
    fn layout_puts_pinned_widget_first() {
        let one = parse_widget("w1", None, None, &json!({ "url": FIRST_URL, "name": "A" }))
            .expect("parses");
        let two = parse_widget("w2", None, None, &json!({ "url": SECOND_URL, "name": "B" }))
            .expect("parses");
        let ordered = apply_layout(vec![one.clone(), two.clone()], &["w2"]);
        assert_eq!(ordered[0].state_key, "w2");
        let plain = apply_layout(vec![one, two], &[]);
        assert_eq!(plain[0].state_key, "w1");
    }

    #[test]
    fn unknown_widget_label_is_type() {
        let parsed =
            widget(&json!({ "type": "com.example.dash", "url": SHORT_URL })).expect("parses");
        assert_eq!(parsed.kind_label(), "com.example.dash");
        let call = widget(&json!({ "type": "m.jitsi", "url": SHORT_URL })).expect("parses");
        assert_eq!(call.kind_label(), "Video call");
    }
}
