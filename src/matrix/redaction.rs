//! Who deleted an event, and when, from `unsigned.redacted_because` of an already deleted event.
//! No request is made and no reason is kept: it can hold a user's words.

use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::serde::Raw;
use serde::Deserialize;

use crate::domain::deletion::Redaction;

#[derive(Deserialize)]
struct Unsigned {
    redacted_because: Option<Because>,
}

/// The deleting event. For a deleting ban (MSC4293) it is a member event with the same two fields.
#[derive(Deserialize)]
struct Because {
    sender: String,
    origin_server_ts: u64,
}

pub(super) fn of(event: &Raw<AnySyncTimelineEvent>) -> Option<Redaction> {
    let unsigned = event.get_field::<Unsigned>("unsigned").ok()??;
    let because = unsigned.redacted_because?;
    Some(Redaction {
        by: because.sender,
        at_ms: because.origin_server_ts,
    })
}

#[derive(Deserialize)]
struct Content {
    #[serde(rename = "m.relates_to")]
    relates_to: Option<Relates>,
}

#[derive(Deserialize)]
struct Relates {
    rel_type: String,
    event_id: String,
}

/// Stable room versions strip `m.relates_to` on redaction. Only MSC3389 rooms keep it.
pub(super) fn edit_of(event: &Raw<AnySyncTimelineEvent>) -> Option<String> {
    let content = event.get_field::<Content>("content").ok()??;
    let relates = content.relates_to?;
    (relates.rel_type == "m.replace").then_some(relates.event_id)
}

/// No stable room version keeps `m.relates_to` in a redaction, so the hint is read only for a
/// version this build has no rules for.
pub(crate) fn relations_kept(version: Option<&matrix_sdk::ruma::RoomVersionId>) -> bool {
    version.is_some_and(|version| version.rules().is_none())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn raw(event: &serde_json::Value) -> Raw<AnySyncTimelineEvent> {
        Raw::new(event).expect("raw json").cast_unchecked()
    }

    #[test]
    fn redaction_names_who_and_when() {
        let event = raw(&json!({
            "type": "m.room.message", "event_id": "$a", "sender": "@alice:example.org",
            "origin_server_ts": 1, "content": {},
            "unsigned": {"age": 5, "redacted_because": {
                "type": "m.room.redaction", "event_id": "$r", "sender": "@mod:example.org",
                "origin_server_ts": 9_000, "content": {"reason": "spam"}
            }}
        }));
        assert_eq!(
            of(&event),
            Some(Redaction {
                by: "@mod:example.org".to_owned(),
                at_ms: 9_000,
            })
        );
    }

    #[test]
    fn member_redaction_names_sender() {
        let event = raw(&json!({
            "type": "m.room.message", "event_id": "$a", "sender": "@alice:example.org",
            "origin_server_ts": 1, "content": {},
            "unsigned": {"redacted_because": {
                "type": "m.room.member", "state_key": "@alice:example.org", "sender": "@mod:example.org",
                "origin_server_ts": 7, "content": {"membership": "ban"}
            }}
        }));
        assert_eq!(
            of(&event).map(|redaction| redaction.by).as_deref(),
            Some("@mod:example.org")
        );
    }

    #[test]
    fn unusable_redaction_yields_none() {
        for event in [
            json!({"type": "m.room.message", "content": {}}),
            json!({"type": "m.room.message", "content": {}, "unsigned": {}}),
            json!({"type": "m.room.message", "content": {}, "unsigned": {"age": 1}}),
            json!({"type": "m.room.message", "content": {}, "unsigned": "text"}),
            json!({"type": "m.room.message", "content": {}, "unsigned": {"redacted_because": 4}}),
            json!({"type": "m.room.message", "content": {}, "unsigned": {"redacted_because": {
                "sender": "@mod:example.org"
            }}}),
            json!({"type": "m.room.message", "content": {}, "unsigned": {"redacted_because": {
                "origin_server_ts": 5
            }}}),
        ] {
            assert_eq!(of(&raw(&event)), None, "{event}");
        }
    }

    #[test]
    fn deleted_edit_names_original_message() {
        let event = raw(&json!({
            "type": "m.room.message", "event_id": "$e", "sender": "@alice:example.org",
            "origin_server_ts": 2, "content": {
                "m.relates_to": {"rel_type": "m.replace", "event_id": "$a"}
            }
        }));
        assert_eq!(edit_of(&event).as_deref(), Some("$a"));
    }

    #[test]
    fn no_edit_relation_no_message() {
        for content in [
            json!({}),
            json!({"m.relates_to": {"rel_type": "m.thread", "event_id": "$a"}}),
            json!({"m.relates_to": {"rel_type": "m.replace"}}),
            json!({"m.relates_to": {"event_id": "$a"}}),
            json!({"m.relates_to": "text"}),
        ] {
            let event = raw(&json!({"type": "m.room.message", "content": content}));
            assert_eq!(edit_of(&event), None, "{content}");
        }
    }

    #[test]
    fn edit_hint_needs_relations_kept() {
        use matrix_sdk::ruma::RoomVersionId;
        for stable in [
            RoomVersionId::V1,
            RoomVersionId::V10,
            RoomVersionId::V11,
            RoomVersionId::V12,
        ] {
            assert!(!relations_kept(Some(&stable)), "{stable}");
        }
        let unstable = RoomVersionId::try_from("org.matrix.msc3389.11").expect("version");
        assert!(relations_kept(Some(&unstable)));
        assert!(!relations_kept(None));
    }
}
