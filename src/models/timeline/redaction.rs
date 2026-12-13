//! Who deleted a message and why, read from `unsigned.redacted_because`. A live deletion drops
//! the raw event. That row only says the message is deleted. No request is made.

use matrix_sdk_ui::timeline::EventTimelineItem;
use serde_json::Value;

const REASON_CHARS: usize = 120;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Redaction {
    by: Option<String>,
    reason: Option<String>,
}

fn redaction_in(json: &str) -> Option<Redaction> {
    let event: Value = serde_json::from_str(json).ok()?;
    let because = event.get("unsigned")?.get("redacted_because")?;
    let text = |value: Option<&Value>| value.and_then(Value::as_str).map(str::to_owned);
    Some(Redaction {
        by: text(because.get("sender")),
        reason: text(
            because
                .get("content")
                .and_then(|content| content.get("reason")),
        ),
    })
}

// One line, hidden characters removed, cut at [`REASON_CHARS`]. `None` if nothing is left.
fn tidy_reason(reason: &str) -> Option<String> {
    let one_line = reason.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = crate::matrix::shown_name(Some(&one_line))?;
    let clean = clean.trim();
    let head = crate::support::chars::prefix(clean, REASON_CHARS);
    Some(if head.len() < clean.len() {
        format!("{head}…")
    } else {
        clean.to_owned()
    })
}

/// `by` is the user who deleted it, if not the sender. `reason` is the one they gave.
pub(super) fn deleted_line(by: Option<&str>, reason: Option<&str>) -> String {
    let mut line = match by {
        Some(by) => gettextrs::gettext("Message deleted by {name}").replace("{name}", by),
        None => gettextrs::gettext("Message deleted"),
    };
    if let Some(reason) = reason {
        line.push_str(": ");
        line.push_str(reason);
    }
    format!("🗑 {line}")
}

// `deleted_line` for the JSON of a deleted event from `sender`. `None` if it names no redaction.
fn line_in(json: &str, sender: &str, name_of: impl Fn(&str) -> Option<String>) -> Option<String> {
    let redaction = redaction_in(json)?;
    let by = redaction
        .by
        .filter(|id| id != sender)
        .map(|id| name_of(&id).unwrap_or(id));
    let reason = redaction.reason.as_deref().and_then(tidy_reason);
    Some(deleted_line(by.as_deref(), reason.as_deref()))
}

/// `None` if the SDK kept no raw event, as for a deletion that arrived live.
pub(super) fn deleted_line_of(event: &EventTimelineItem) -> Option<String> {
    let json = event.original_json()?.json().get();
    line_in(
        json,
        event.sender().as_str(),
        crate::matrix::user_display_name,
    )
}

#[cfg(test)]
mod tests {
    use super::{deleted_line, line_in, redaction_in, tidy_reason, Redaction, REASON_CHARS};

    const SENDER: &str = "@alice:example.org";

    fn deleted(by: &str, reason: Option<&str>) -> String {
        let content = reason.map_or_else(
            || serde_json::json!({}),
            |r| serde_json::json!({"reason": r}),
        );
        serde_json::json!({
            "type": "m.room.message",
            "sender": SENDER,
            "content": {},
            "unsigned": {"redacted_because": {
                "type": "m.room.redaction",
                "sender": by,
                "content": content,
            }},
        })
        .to_string()
    }

    fn names(id: &str) -> Option<String> {
        (id == "@mod:example.org").then(|| "Mo".to_owned())
    }

    #[test]
    fn redaction_read_from_unsigned() {
        assert_eq!(
            redaction_in(&deleted("@mod:example.org", Some("spam"))),
            Some(Redaction {
                by: Some("@mod:example.org".to_owned()),
                reason: Some("spam".to_owned()),
            })
        );
        assert_eq!(
            redaction_in(&deleted("@mod:example.org", None)).map(|r| r.reason),
            Some(None)
        );
    }

    #[test]
    fn event_without_redaction_yields_none() {
        for json in [
            r#"{"type":"m.room.message","content":{}}"#,
            r#"{"unsigned":{}}"#,
            r#"{"unsigned":{"age":1}}"#,
            "not json",
            "",
        ] {
            assert_eq!(redaction_in(json), None, "{json}");
            assert_eq!(line_in(json, SENDER, names), None, "{json}");
        }
    }

    #[test]
    fn deleted_line_has_four_forms() {
        assert_eq!(deleted_line(None, None), "🗑 Message deleted");
        assert_eq!(deleted_line(Some("Mo"), None), "🗑 Message deleted by Mo");
        assert_eq!(deleted_line(None, Some("spam")), "🗑 Message deleted: spam");
        assert_eq!(
            deleted_line(Some("Mo"), Some("spam")),
            "🗑 Message deleted by Mo: spam"
        );
    }

    #[test]
    fn deletion_by_other_names_them() {
        assert_eq!(
            line_in(&deleted("@mod:example.org", None), SENDER, names).as_deref(),
            Some("🗑 Message deleted by Mo")
        );
        // A user with no known name shows the user ID.
        assert_eq!(
            line_in(&deleted("@new:example.org", Some("spam")), SENDER, names).as_deref(),
            Some("🗑 Message deleted by @new:example.org: spam")
        );
    }

    #[test]
    fn deletion_by_sender_names_nobody() {
        assert_eq!(
            line_in(&deleted(SENDER, None), SENDER, names).as_deref(),
            Some("🗑 Message deleted")
        );
        assert_eq!(
            line_in(&deleted(SENDER, Some("typo")), SENDER, names).as_deref(),
            Some("🗑 Message deleted: typo")
        );
    }

    #[test]
    fn blank_reason_is_no_reason() {
        for reason in ["", "   ", "\n\t", "\u{200b}"] {
            assert_eq!(tidy_reason(reason), None, "{reason:?}");
        }
        assert_eq!(
            line_in(&deleted("@mod:example.org", Some("  ")), SENDER, names).as_deref(),
            Some("🗑 Message deleted by Mo")
        );
    }

    #[test]
    fn tidy_reason_flattens_and_cuts() {
        assert_eq!(
            tidy_reason("  two\n lines\t here ").as_deref(),
            Some("two lines here")
        );
        assert_eq!(tidy_reason("a\u{202e}b\u{200b}c").as_deref(), Some("abc"));
        let long = "x".repeat(REASON_CHARS + 30);
        let cut = tidy_reason(&long).expect("a reason");
        assert_eq!(cut.chars().count(), REASON_CHARS + 1);
        assert!(cut.ends_with('…'));
        let exact = "y".repeat(REASON_CHARS);
        assert_eq!(tidy_reason(&exact).as_deref(), Some(exact.as_str()));
    }
}
