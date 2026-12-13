//! A room message as it reads after its last edit. The raw event has no edit in its content;
//! surfaces that read it (a pin's line, a forward's text) take the newest edit from here.

use matrix_sdk::ruma::events::room::message::{
    MessageType, OriginalSyncRoomMessageEvent, Relation, RoomMessageEventContentWithoutRelation,
};
use matrix_sdk::ruma::events::{AnySyncMessageLikeEvent, AnySyncTimelineEvent};

pub(super) fn room_message(
    raw: &matrix_sdk::ruma::serde::Raw<AnySyncTimelineEvent>,
) -> Option<OriginalSyncRoomMessageEvent> {
    match raw.deserialize().ok()? {
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(message)) => {
            message.as_original().cloned()
        }
        _ => None,
    }
}

/// `None` if `sender` sent an edit this device can't decrypt. The earlier text is out of date
/// then. A sealed event from another user isn't an edit of it.
pub(super) fn readable_edits(
    sender: &matrix_sdk::ruma::UserId,
    events: &[matrix_sdk::ruma::serde::Raw<AnySyncTimelineEvent>],
) -> Option<Vec<OriginalSyncRoomMessageEvent>> {
    let mut edits = Vec::new();
    for raw in events {
        match room_message(raw) {
            Some(edit) => edits.push(edit),
            None if is_sealed_from(raw, sender) => return None,
            None => {}
        }
    }
    Some(edits)
}

fn is_sealed_from(
    raw: &matrix_sdk::ruma::serde::Raw<AnySyncTimelineEvent>,
    sender: &matrix_sdk::ruma::UserId,
) -> bool {
    matches!(
        raw.deserialize(),
        Ok(AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomEncrypted(
            matrix_sdk::ruma::events::SyncMessageLikeEvent::Original(event)
        ))) if event.sender == sender
    )
}

// New content of the newest edit of `original` that counts: only the sender can edit, and an edit
// names the message it replaces. The new content may change the message type (an action into
// text). Newest is the latest time, with the larger event ID breaking a tie.
fn latest_edit<'a>(
    original: &OriginalSyncRoomMessageEvent,
    edits: impl Iterator<Item = &'a OriginalSyncRoomMessageEvent>,
) -> Option<&'a RoomMessageEventContentWithoutRelation> {
    edits
        .filter(|edit| edit.sender == original.sender)
        .filter_map(|edit| match edit.content.relates_to.as_ref()? {
            Relation::Replacement(replacement) if replacement.event_id == original.event_id => {
                Some((edit, &replacement.new_content))
            }
            _ => None,
        })
        .max_by(|(a, _), (b, _)| {
            (a.origin_server_ts, &a.event_id).cmp(&(b.origin_server_ts, &b.event_id))
        })
        .map(|(_, new_content)| new_content)
}

/// The type of `original` after its last edit, from `edits` that can replace it and the edit the
/// homeserver bundles with it, or its own type if unedited.
pub(super) fn current_msgtype(
    original: &OriginalSyncRoomMessageEvent,
    edits: &[OriginalSyncRoomMessageEvent],
) -> MessageType {
    let bundled = original.unsigned.relations.replace.as_deref();
    latest_edit(original, edits.iter().chain(bundled)).map_or_else(
        || original.content.msgtype.clone(),
        |new_content| new_content.msgtype.clone(),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn sealed_author_edit_hides_edits() {
        use matrix_sdk::ruma::serde::Raw;
        let raw = |value: serde_json::Value| -> Raw<super::AnySyncTimelineEvent> {
            Raw::new(&value).expect("json").cast_unchecked()
        };
        let sealed = |sender: &str| {
            raw(serde_json::json!({
                "type": "m.room.encrypted", "event_id": "$s", "sender": sender,
                "origin_server_ts": 5,
                "content": {
                    "algorithm": "m.megolm.v1.aes-sha2", "ciphertext": "x",
                    "session_id": "s", "sender_key": "k", "device_id": "D",
                    "m.relates_to": { "rel_type": "m.replace", "event_id": "$a" },
                },
            }))
        };
        let readable = raw(serde_json::json!({
            "type": "m.room.message", "event_id": "$e", "sender": "@carol:example.org",
            "origin_server_ts": 6,
            "content": {
                "msgtype": "m.text", "body": "* new",
                "m.new_content": { "msgtype": "m.text", "body": "new" },
                "m.relates_to": { "rel_type": "m.replace", "event_id": "$a" },
            },
        }));
        let ana = matrix_sdk::ruma::user_id!("@carol:example.org");
        assert!(super::readable_edits(ana, &[sealed("@carol:example.org")]).is_none());
        assert_eq!(
            super::readable_edits(ana, &[sealed("@bob:example.org"), readable.clone()])
                .map(|e| e.len()),
            Some(1)
        );
    }

    use serde_json::{json, Value};

    use super::{current_msgtype, latest_edit, OriginalSyncRoomMessageEvent};

    const ME: &str = "@alice:example.org";

    fn event(
        event_id: &str,
        sender: &str,
        ts: u64,
        content: &Value,
    ) -> OriginalSyncRoomMessageEvent {
        serde_json::from_value(json!({
            "type": "m.room.message",
            "event_id": event_id,
            "sender": sender,
            "origin_server_ts": ts,
            "content": content,
        }))
        .expect("a message event")
    }

    fn emote(event_id: &str, body: &str) -> OriginalSyncRoomMessageEvent {
        event(
            event_id,
            ME,
            1,
            &json!({ "msgtype": "m.emote", "body": body }),
        )
    }

    fn edit(
        event_id: &str,
        ts: u64,
        target: &str,
        new_content: &Value,
    ) -> OriginalSyncRoomMessageEvent {
        event(
            event_id,
            ME,
            ts,
            &json!({
                "msgtype": "m.text",
                "body": "* edited",
                "m.new_content": new_content,
                "m.relates_to": { "rel_type": "m.replace", "event_id": target },
            }),
        )
    }

    #[test]
    fn no_edits_returns_original_type() {
        let original = emote("$a", "waves");
        let msgtype = current_msgtype(&original, &[]);
        assert_eq!(msgtype.msgtype(), "m.emote");
        assert_eq!(msgtype.body(), "waves");
    }

    #[test]
    fn edit_of_action_stays_action() {
        let original = emote("$a", "waves");
        let edits = [edit(
            "$e",
            5,
            "$a",
            &json!({ "msgtype": "m.emote", "body": "bows" }),
        )];
        let msgtype = current_msgtype(&original, &edits);
        assert_eq!(msgtype.msgtype(), "m.emote");
        assert_eq!(msgtype.body(), "bows");
    }

    #[test]
    fn edit_turns_action_into_text() {
        let original = emote("$a", "waves");
        let edits = [edit(
            "$e",
            5,
            "$a",
            &json!({ "msgtype": "m.text", "body": "hello" }),
        )];
        let msgtype = current_msgtype(&original, &edits);
        assert_eq!(msgtype.msgtype(), "m.text");
        assert_eq!(msgtype.body(), "hello");
    }

    #[test]
    fn foreign_edit_counts_for_nothing() {
        let original = emote("$a", "waves");
        let forged = event(
            "$f",
            "@bob:example.org",
            9,
            &json!({
                "msgtype": "m.emote",
                "body": "* forged",
                "m.new_content": { "msgtype": "m.emote", "body": "forged" },
                "m.relates_to": { "rel_type": "m.replace", "event_id": "$a" },
            }),
        );
        let elsewhere = edit(
            "$o",
            9,
            "$other",
            &json!({ "msgtype": "m.emote", "body": "elsewhere" }),
        );
        assert!(latest_edit(&original, [forged, elsewhere].iter()).is_none());
    }

    #[test]
    fn newest_edit_wins() {
        let original = emote("$a", "waves");
        let edits = [
            edit(
                "$b",
                10,
                "$a",
                &json!({ "msgtype": "m.emote", "body": "two" }),
            ),
            edit(
                "$c",
                10,
                "$a",
                &json!({ "msgtype": "m.emote", "body": "three" }),
            ),
            edit(
                "$d",
                3,
                "$a",
                &json!({ "msgtype": "m.emote", "body": "one" }),
            ),
        ];
        assert_eq!(current_msgtype(&original, &edits).body(), "three");
    }

    #[test]
    fn bundled_edit_counts() {
        let mut value = json!({
            "type": "m.room.message",
            "event_id": "$a",
            "sender": ME,
            "origin_server_ts": 1,
            "content": { "msgtype": "m.emote", "body": "waves" },
        });
        value["unsigned"] = json!({
            "m.relations": { "m.replace": {
                "type": "m.room.message",
                "event_id": "$e",
                "sender": ME,
                "origin_server_ts": 5,
                "content": {
                    "msgtype": "m.emote",
                    "body": "* bows",
                    "m.new_content": { "msgtype": "m.emote", "body": "bows" },
                    "m.relates_to": { "rel_type": "m.replace", "event_id": "$a" },
                },
            } }
        });
        let original: OriginalSyncRoomMessageEvent = serde_json::from_value(value).expect("event");
        assert_eq!(current_msgtype(&original, &[]).body(), "bows");
    }
}
