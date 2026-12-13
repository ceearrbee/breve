//! Moderator removal of another user's reaction. The SDK timeline keeps no event ID for it.
//! Reactions come from the cache, else `/relations`. The match on user and key is redacted.

use matrix_sdk::ruma::events::relation::RelationType;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{EventId, OwnedEventId, UserId};
use matrix_sdk::Room;

#[derive(Debug, thiserror::Error)]
pub(crate) enum RemoveError {
    #[error("the reaction was not found")]
    NotFound,
    #[error("{0}")]
    Failed(String),
}

from_panicked!(RemoveError, |panicked| Self::Failed(panicked.to_string()));

pub(crate) async fn remove_reaction(
    room: &Room,
    target: &EventId,
    sender: &UserId,
    key: &str,
    reason: Option<&str>,
) -> Result<(), RemoveError> {
    let (_, relations) = room
        .load_or_fetch_event_with_relations(target, Some(vec![RelationType::Annotation]), None)
        .await
        .map_err(|error| RemoveError::Failed(error.to_string()))?;
    let id = relations
        .iter()
        .find_map(|event| reaction_id(event.raw(), sender, key))
        .ok_or(RemoveError::NotFound)?;
    room.redact(&id, reason, None)
        .await
        .map(|_| ())
        .map_err(|error| RemoveError::Failed(error.to_string()))
}

fn reaction_id(
    raw: &Raw<AnySyncTimelineEvent>,
    sender: &UserId,
    key: &str,
) -> Option<OwnedEventId> {
    let value: serde_json::Value = serde_json::from_str(raw.json().get()).ok()?;
    let is_it = value.get("type")?.as_str()? == "m.reaction"
        && value.get("sender")?.as_str()? == sender.as_str()
        && value
            .pointer("/content/m.relates_to/key")
            .and_then(serde_json::Value::as_str)
            == Some(key);
    if !is_it {
        return None;
    }
    EventId::parse(value.get("event_id")?.as_str()?).ok()
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::{owned_user_id, serde::Raw};

    fn raw(value: &serde_json::Value) -> Raw<super::AnySyncTimelineEvent> {
        Raw::new(value).expect("json").cast_unchecked()
    }

    fn reaction(sender: &str, key: &str) -> serde_json::Value {
        serde_json::json!({
            "type": "m.reaction",
            "event_id": "$r:example.org",
            "sender": sender,
            "origin_server_ts": 1,
            "content": {"m.relates_to": {"rel_type": "m.annotation", "event_id": "$m:example.org", "key": key}}
        })
    }

    #[test]
    fn match_needs_person_and_key() {
        let ann = owned_user_id!("@alice:example.org");
        assert!(
            super::reaction_id(&raw(&reaction("@alice:example.org", "👍")), &ann, "👍").is_some()
        );
        assert!(
            super::reaction_id(&raw(&reaction("@bob:example.org", "👍")), &ann, "👍").is_none()
        );
        assert!(
            super::reaction_id(&raw(&reaction("@alice:example.org", "🎉")), &ann, "👍").is_none()
        );
        let mut message = reaction("@alice:example.org", "👍");
        message["type"] = "m.room.message".into();
        assert!(super::reaction_id(&raw(&message), &ann, "👍").is_none());
    }
}
