use matrix_sdk::ruma::events::room::message::{MessageFormat, MessageType};
use matrix_sdk::Room;

const PREVIEW_CHARS: usize = 512;

// A longer formatted body shows as its plain body.
const PREVIEW_HTML_BYTES: usize = 4096;

/// `sender` is the full user ID, used to look up the display name.
#[derive(Clone)]
pub(super) struct LatestMessage {
    pub(super) sender: matrix_sdk::ruma::OwnedUserId,
    pub(super) body: String,
    pub(super) time: String,
    pub(super) ts: u64,
    pub(super) image: Option<matrix_sdk::ruma::events::room::MediaSource>,
    pub(super) in_thread: bool,
    /// Formatted body as one line of Pango markup; `None` for a plain body.
    pub(super) markup: Option<String>,
    /// `m.emote` (from `/me`), whose markup is italic.
    pub(super) emote: bool,
}

fn is_thread_reply(
    content: &matrix_sdk::ruma::events::room::message::RoomMessageEventContent,
) -> bool {
    matches!(
        content.relates_to,
        Some(matrix_sdk::ruma::events::room::message::Relation::Thread(_))
    )
}

/// Latest message and the event it came from, kept by a row.
pub(super) type Memo = std::cell::RefCell<Option<(matrix_sdk::ruma::OwnedEventId, LatestMessage)>>;

/// True when the row still `kept` a line but the room reports no latest event. The SDK drops a
/// deleted latest message and never keeps a redacted event as the latest one.
pub(crate) fn erased(kept: bool, no_latest: bool) -> bool {
    kept && no_latest
}

/// [`erased`] for `room` against `memo`. Also clears the memo, which could bring the line back.
/// It reads no event. A room diff arrives for every receipt.
pub(super) fn latest_erased(room: &Room, memo: &Memo) -> bool {
    use matrix_sdk::latest_events::LatestEventValue;

    let kept = memo.borrow().is_some();
    let gone = erased(kept, matches!(room.latest_event(), LatestEventValue::None));
    if gone {
        memo.replace(None);
    }
    gone
}

/// Parses again only when the event changes. A room diff arrives for each receipt and unread
/// count. An unsent message of ours is also the latest one, read from the send queue.
pub(super) fn latest_message_memo(room: &Room, memo: &Memo) -> Option<LatestMessage> {
    use matrix_sdk::latest_events::LatestEventValue;

    let event = match room.latest_event() {
        LatestEventValue::Remote(event) => event,
        LatestEventValue::LocalIsSending(local)
        | LatestEventValue::LocalHasBeenSent { value: local, .. } => {
            memo.replace(None);
            return local_parts(room.own_user_id(), &local, false);
        }
        LatestEventValue::LocalCannotBeSent(local) => {
            memo.replace(None);
            return local_parts(room.own_user_id(), &local, true);
        }
        _ => {
            memo.replace(None);
            return None;
        }
    };
    let id = event.event_id();
    if let (Some(id), Some((kept, parts))) = (&id, memo.borrow().as_ref()) {
        if id == kept {
            return Some(parts.clone());
        }
    }
    let parts = parts_of(&event);
    memo.replace(id.map(ToOwned::to_owned).zip(parts.clone()));
    parts
}

/// If the message `cannot_go`, the body says so before the text.
pub(super) fn local_parts(
    own: &matrix_sdk::ruma::UserId,
    local: &matrix_sdk::latest_events::LocalLatestEventValue,
    cannot_go: bool,
) -> Option<LatestMessage> {
    use matrix_sdk::ruma::events::AnyMessageLikeEventContent;

    let Ok(AnyMessageLikeEventContent::RoomMessage(content)) = local.content.deserialize() else {
        return None;
    };
    let mut parts = parts_from(own.to_owned(), u64::from(local.timestamp.0), &content);
    if cannot_go {
        parts.body = unsent_body(&parts.body);
        parts.markup = None;
    }
    Some(parts)
}

pub(super) fn unsent_body(body: &str) -> String {
    // Translators: Preview of your message that the homeserver didn't receive.
    // {} is the message text.
    gettextrs::gettext("Not sent: {}").replace("{}", body)
}

fn parts_of(event: &matrix_sdk::deserialized_responses::TimelineEvent) -> Option<LatestMessage> {
    use matrix_sdk::ruma::events::{AnySyncMessageLikeEvent, AnySyncTimelineEvent};

    let Ok(AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(message))) =
        event.raw().deserialize()
    else {
        return None;
    };
    let original = message.as_original()?;
    Some(parts_from(
        original.sender.clone(),
        u64::from(original.origin_server_ts.0),
        &original.content,
    ))
}

fn parts_from(
    sender: matrix_sdk::ruma::OwnedUserId,
    ts: u64,
    content: &matrix_sdk::ruma::events::room::message::RoomMessageEventContent,
) -> LatestMessage {
    // The SDK gives an edit in place of the message it replaces. The edit's own body
    // is the `* text` fallback. Use the text in `m.new_content`.
    let (msgtype, in_thread) = match &content.relates_to {
        Some(matrix_sdk::ruma::events::room::message::Relation::Replacement(edit)) => {
            (&edit.new_content.msgtype, false)
        }
        _ => (&content.msgtype, is_thread_reply(content)),
    };
    let emote = matches!(msgtype, MessageType::Emote(_));
    // `body()` is the plain-text fallback of each msgtype (a caption or file name for media).
    LatestMessage {
        sender,
        body: crate::matrix::markdown_to_plain(crate::support::chars::prefix(
            msgtype.body(),
            PREVIEW_CHARS,
        )),
        time: crate::support::time::format_ms(ts, crate::support::time::hour_minute()),
        ts,
        image: match msgtype {
            MessageType::Image(image) => Some(image.source.clone()),
            _ => None,
        },
        in_thread,
        markup: emote_markup(
            emote,
            formatted_html(msgtype)
                .filter(|html| html.len() <= PREVIEW_HTML_BYTES)
                .map(super::markup::preview_markup)
                .filter(|markup| !markup.is_empty()),
            msgtype.body(),
        ),
        emote,
    }
}

fn emote_markup(emote: bool, markup: Option<String>, plain: &str) -> Option<String> {
    if !emote {
        return markup;
    }
    let body = markup.unwrap_or_else(|| {
        let plain =
            crate::matrix::markdown_to_plain(crate::support::chars::prefix(plain, PREVIEW_CHARS));
        glib::markup_escape_text(&plain).to_string()
    });
    Some(format!("<i>{body}</i>"))
}

/// "You" for the user's own message, else the localpart until the display name arrives.
/// Also returns whether a name lookup replaces it.
pub(super) fn preview_lead(
    sender: &matrix_sdk::ruma::UserId,
    own: &matrix_sdk::ruma::UserId,
) -> (String, bool) {
    if sender == own {
        (gettextrs::gettext("You"), false)
    } else {
        (sender.localpart().to_owned(), true)
    }
}

/// An `action` from another user reads "* name action".
pub(super) fn preview_line(sender: &str, body: &str, action: bool) -> String {
    if action {
        crate::domain::action::action_text(sender, body)
    } else {
        format!("{sender}: {body}")
    }
}

/// Inverse of [`preview_line`] for a non-action message. An action line has no sender to split
/// off. The caller keeps it whole. A line with no separator is all body.
pub(crate) fn split_preview(line: &str) -> (&str, &str) {
    match line.split_once(": ") {
        Some((sender, body)) if !sender.is_empty() => (sender, body),
        _ => ("", line),
    }
}

/// [`split_preview`] when the lead is known. A name that contains ": " stays whole.
pub(crate) fn split_preview_at<'a>(line: &'a str, lead: &str) -> (&'a str, &'a str) {
    match line
        .strip_prefix(lead)
        .and_then(|rest| rest.strip_prefix(": "))
    {
        Some(body) if !lead.is_empty() => (&line[..lead.len()], body),
        _ => split_preview(line),
    }
}

fn formatted_html(msgtype: &MessageType) -> Option<&str> {
    let formatted = match msgtype {
        MessageType::Text(content) => content.formatted.as_ref(),
        MessageType::Notice(content) => content.formatted.as_ref(),
        MessageType::Emote(content) => content.formatted.as_ref(),
        _ => None,
    }?;
    (formatted.format == MessageFormat::Html).then_some(formatted.body.as_str())
}

/// [`preview_line`] as Pango markup, with an escaped lead and a formatted or escaped plain body.
pub(super) fn preview_line_markup(
    sender: &str,
    body: &str,
    markup: Option<&str>,
    action: bool,
) -> String {
    let body = markup.map_or_else(|| glib::markup_escape_text(body).to_string(), str::to_owned);
    if action {
        super::markup::emote_line(sender, &body)
    } else {
        format!("{}: {body}", glib::markup_escape_text(sender))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        is_thread_reply, local_parts, parts_of, preview_line, preview_line_markup, unsent_body,
    };

    #[test]
    fn edit_previews_its_new_text() {
        let raw = matrix_sdk::ruma::serde::Raw::from_json(
            serde_json::value::to_raw_value(&serde_json::json!({
                "type": "m.room.message",
                "event_id": "$edit",
                "sender": "@alice:example.org",
                "origin_server_ts": 1,
                "content": {
                    "msgtype": "m.text",
                    "body": "* new words",
                    "m.new_content": { "msgtype": "m.text", "body": "new words" },
                    "m.relates_to": { "rel_type": "m.replace", "event_id": "$first" }
                }
            }))
            .expect("raw json"),
        );
        let event = matrix_sdk::deserialized_responses::TimelineEvent::from_plaintext(raw);
        let parts = parts_of(&event).expect("a preview");
        assert_eq!(parts.body, "new words");
        assert!(!parts.in_thread);
    }

    fn content(
        json: serde_json::Value,
    ) -> matrix_sdk::ruma::events::room::message::RoomMessageEventContent {
        serde_json::from_value(json).expect("a message content")
    }

    #[test]
    fn only_thread_relation_marks_reply() {
        let threaded = content(serde_json::json!({
            "msgtype": "m.text",
            "body": "in the thread",
            "m.relates_to": {
                "rel_type": "m.thread",
                "event_id": "$root",
                "is_falling_back": true,
                "m.in_reply_to": { "event_id": "$root" }
            }
        }));
        assert!(is_thread_reply(&threaded));
        let reply = content(serde_json::json!({
            "msgtype": "m.text",
            "body": "a reply",
            "m.relates_to": { "m.in_reply_to": { "event_id": "$other" } }
        }));
        assert!(!is_thread_reply(&reply));
        let plain = content(serde_json::json!({ "msgtype": "m.text", "body": "hi" }));
        assert!(!is_thread_reply(&plain));
    }

    #[test]
    fn preview_line_sender_colon_body() {
        assert_eq!(preview_line("vest", "hello", false), "vest: hello");
        assert_eq!(preview_line("Vest 🦺", "hi", false), "Vest 🦺: hi");
        assert_eq!(preview_line("", "", false), ": ");
    }

    #[test]
    fn action_line_starts_with_star() {
        assert_eq!(preview_line("Ed", "is going", true), "* Ed is going");
        assert_eq!(preview_line("Ed", "says: hi", true), "* Ed says: hi");
    }

    #[test]
    fn markup_preview_escapes_lead() {
        assert_eq!(
            preview_line_markup("A & B", "x", Some("<i>hi</i>"), false),
            "A &amp; B: <i>hi</i>"
        );
        assert_eq!(
            preview_line_markup("You", "a < b", None, false),
            "You: a &lt; b"
        );
    }

    #[test]
    fn action_line_names_sender() {
        assert_eq!(
            preview_line_markup("Ed", "is going", Some("<i>is going</i>"), true),
            "<i>* Ed <i>is going</i></i>"
        );
        assert_eq!(
            preview_line_markup("A&B", "waves", None, true),
            "<i>* A&amp;B waves</i>"
        );
    }

    #[test]
    fn action_is_in_italic() {
        let emote = content(serde_json::json!({ "msgtype": "m.emote", "body": "is <going>" }));
        let markup = super::emote_markup(true, None, emote.msgtype.body());
        assert_eq!(markup.as_deref(), Some("<i>is &lt;going&gt;</i>"));
        assert_eq!(
            super::emote_markup(true, Some("<b>runs</b>".into()), "runs").as_deref(),
            Some("<i><b>runs</b></i>")
        );
        assert_eq!(super::emote_markup(false, None, "hi"), None);
    }

    fn local(json: serde_json::Value) -> matrix_sdk::latest_events::LocalLatestEventValue {
        use matrix_sdk::ruma::events::AnyMessageLikeEventContent;
        let content: matrix_sdk::ruma::events::room::message::RoomMessageEventContent =
            serde_json::from_value(json).expect("a message content");
        matrix_sdk::latest_events::LocalLatestEventValue {
            timestamp: matrix_sdk::ruma::MilliSecondsSinceUnixEpoch(42_u32.into()),
            content: matrix_sdk::store::SerializableEventContent::new(
                &AnyMessageLikeEventContent::RoomMessage(content),
            )
            .expect("serializable"),
        }
    }

    #[test]
    fn queued_send_is_latest() {
        let own = matrix_sdk::ruma::user_id!("@me:example.org");
        let value = local(serde_json::json!({
            "msgtype": "m.image",
            "body": "cat.png",
            "url": "mxc://localhost/abc"
        }));
        let parts = local_parts(own, &value, false).expect("a preview");
        assert_eq!(parts.sender, own);
        assert_eq!(parts.body, "cat.png");
        assert_eq!(parts.ts, 42);
        assert!(parts.image.is_some());
    }

    #[test]
    fn unsendable_marked_not_sent() {
        let own = matrix_sdk::ruma::user_id!("@me:example.org");
        let value = local(serde_json::json!({
            "msgtype": "m.text",
            "body": "hello",
            "format": "org.matrix.custom.html",
            "formatted_body": "<b>hello</b>"
        }));
        let parts = local_parts(own, &value, true).expect("a preview");
        assert_eq!(parts.body, unsent_body("hello"));
        assert!(parts.body.contains("hello"));
        assert!(parts.markup.is_none(), "mark in plain text");
    }
}
