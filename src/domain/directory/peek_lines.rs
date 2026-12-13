//! Safe preview line for one event of a room the user hasn't joined. The line is plain text only,
//! with no markup, links, images or text-direction marks.

use serde_json::Value;

pub(crate) const BODY_CHARS: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PeekLine {
    pub sender: String,
    pub text: String,
    pub time_ms: Option<u64>,
    /// The text is Breve's own, not the sender's, and is shown dimmed.
    pub stands_in: bool,
}

/// `None` if the section skips the event, such as a state event, reaction or edit.
pub(crate) fn line_of(event: &Value) -> Option<PeekLine> {
    let sender = event.get("sender")?.as_str()?;
    let kind = event.get("type")?.as_str()?;
    if event.get("state_key").is_some() {
        return None;
    }
    let content = event.get("content").and_then(Value::as_object);
    let redacted = event
        .get("unsigned")
        .and_then(|unsigned| unsigned.get("redacted_because"))
        .is_some()
        || content.is_none_or(serde_json::Map::is_empty);
    let words = |text: String| (text, true);
    let (text, stands_in) = match kind {
        _ if redacted && matches!(kind, "m.room.message" | "m.room.encrypted" | "m.sticker") => {
            words(gettextrs::gettext("A deleted message"))
        }
        "m.room.encrypted" => words(gettextrs::gettext("An encrypted message")),
        "m.sticker" => words(gettextrs::gettext("Sent a sticker")),
        "m.room.message" => message_text(content?)?,
        "org.matrix.msc3381.poll.start" | "m.poll.start" => {
            words(gettextrs::gettext("Started a poll"))
        }
        _ => return None,
    };
    if !stands_in && content.is_some_and(is_edit) {
        return None;
    }
    Some(PeekLine {
        sender: crate::support::chars::visible(crate::support::chars::prefix(sender, 255)),
        text,
        time_ms: event.get("origin_server_ts").and_then(Value::as_u64),
        stands_in,
    })
}

fn message_text(content: &serde_json::Map<String, Value>) -> Option<(String, bool)> {
    let msgtype = content
        .get("msgtype")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let words = |text: String| Some((text, true));
    match msgtype {
        "m.image" => return words(gettextrs::gettext("Sent a picture")),
        "m.video" => return words(gettextrs::gettext("Sent a video")),
        "m.audio" => return words(gettextrs::gettext("Sent audio")),
        "m.file" => return words(gettextrs::gettext("Sent a file")),
        "m.location" => return words(gettextrs::gettext("Shared a location")),
        _ => {}
    }
    let body = content
        .get("body")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let clean = safe_body(body);
    if clean.is_empty() {
        return words(gettextrs::gettext("Unsupported message"));
    }
    let clean = if msgtype == "m.emote" {
        format!("* {clean}")
    } else {
        clean
    };
    Some((clean, false))
}

/// `body` as one line of plain text: control and text-direction characters removed,
/// whitespace collapsed, and cut at [`BODY_CHARS`] with an ellipsis.
pub(crate) fn safe_body(body: &str) -> String {
    let visible = crate::support::chars::visible_with_breaks(body, true);
    let collapsed = visible.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut = crate::support::chars::prefix(&collapsed, BODY_CHARS);
    if cut.len() < collapsed.len() {
        format!("{cut}…")
    } else {
        cut.to_owned()
    }
}

// An edit gets no line of its own.
fn is_edit(content: &serde_json::Map<String, Value>) -> bool {
    content
        .get("m.relates_to")
        .and_then(|relation| relation.get("rel_type"))
        .and_then(Value::as_str)
        == Some("m.replace")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{line_of, safe_body, BODY_CHARS};

    fn message(content: &serde_json::Value) -> serde_json::Value {
        json!({
            "type": "m.room.message",
            "sender": "@alice:example.org",
            "origin_server_ts": 1_700_000_000_000_u64,
            "event_id": "$e",
            "content": content,
        })
    }

    #[test]
    fn text_message_shows_body_only() {
        let line = line_of(&message(&json!({
            "msgtype": "m.text",
            "body": "hello there",
            "format": "org.matrix.custom.html",
            "formatted_body": "<a href='https://evil'>hello</a>"
        })))
        .expect("a line");
        assert_eq!(line.text, "hello there");
        assert_eq!(line.sender, "@alice:example.org");
        assert_eq!(line.time_ms, Some(1_700_000_000_000));
        assert!(!line.stands_in);
    }

    #[test]
    fn media_encrypted_become_placeholder() {
        for (msgtype, words) in [
            ("m.image", "Sent a picture"),
            ("m.video", "Sent a video"),
            ("m.audio", "Sent audio"),
            ("m.file", "Sent a file"),
            ("m.location", "Shared a location"),
        ] {
            let line = line_of(&message(
                &json!({"msgtype": msgtype, "body": "secret.png", "url": "mxc://a/b"}),
            ))
            .expect("a line");
            assert_eq!(line.text, words);
            assert!(line.stands_in);
        }
        let encrypted = json!({"type": "m.room.encrypted", "sender": "@bob:example.org", "content": {"algorithm": "m.megolm.v1.aes-sha2", "ciphertext": "x"}});
        assert_eq!(
            line_of(&encrypted).expect("a line").text,
            "An encrypted message"
        );
    }

    #[test]
    fn redacted_event_says_deleted() {
        let redacted = json!({
            "type": "m.room.message", "sender": "@bob:example.org", "content": {},
            "unsigned": {"redacted_because": {"type": "m.room.redaction"}}
        });
        assert_eq!(
            line_of(&redacted).expect("a line").text,
            "A deleted message"
        );
        let empty = json!({"type": "m.room.message", "sender": "@bob:example.org", "content": {}});
        assert_eq!(line_of(&empty).expect("a line").text, "A deleted message");
    }

    #[test]
    fn html_only_body_no_markup() {
        let line = line_of(&message(&json!({
            "msgtype": "m.text",
            "format": "org.matrix.custom.html",
            "formatted_body": "<b>bold</b>"
        })))
        .expect("a line");
        assert_eq!(line.text, "Unsupported message");
        assert!(line.stands_in);
    }

    #[test]
    fn direction_mark_and_controls_removed() {
        let line = line_of(&message(&json!({
            "msgtype": "m.text",
            "body": "abc\u{202e}fed\u{0007}\nnext   line"
        })))
        .expect("a line");
        assert_eq!(line.text, "abcfed next line");
        let sender = json!({"type": "m.room.message", "sender": "@bob\u{202e}:example.org", "content": {"msgtype": "m.text", "body": "x"}});
        assert_eq!(line_of(&sender).expect("a line").sender, "@bob:example.org");
    }

    #[test]
    fn long_body_cut_with_ellipsis() {
        let long = "a".repeat(10_000);
        let text = safe_body(&long);
        assert_eq!(text.chars().count(), BODY_CHARS + 1);
        assert!(text.ends_with('…'));
        assert_eq!(safe_body(&"b".repeat(BODY_CHARS)), "b".repeat(BODY_CHARS));
    }

    #[test]
    fn state_reactions_edits_skipped() {
        let state = json!({"type": "m.room.name", "sender": "@bob:example.org", "state_key": "", "content": {"name": "x"}});
        assert!(line_of(&state).is_none());
        let reaction = json!({"type": "m.reaction", "sender": "@bob:example.org", "content": {"m.relates_to": {}}});
        assert!(line_of(&reaction).is_none());
        let edit = message(
            &json!({"msgtype": "m.text", "body": "* new", "m.relates_to": {"rel_type": "m.replace", "event_id": "$o"}}),
        );
        assert!(line_of(&edit).is_none());
        assert!(
            line_of(&json!({"type": "m.room.message"})).is_none(),
            "no sender"
        );
    }

    #[test]
    fn emote_reads_as_action() {
        let line =
            line_of(&message(&json!({"msgtype": "m.emote", "body": "waves"}))).expect("a line");
        assert_eq!(line.text, "* waves");
    }
}
