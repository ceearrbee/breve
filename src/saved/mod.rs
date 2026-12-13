//! Saved messages, kept in private global account data so the list follows the account.
//! Entries hold no message text (account data is unencrypted), so [`window`] reads the event cache.

use std::cell::RefCell;

use matrix_sdk::ruma::events::macros::EventContent;
use matrix_sdk::Client;
use serde::{Deserialize, Serialize};

use crate::support::account_data::{self, Synced};

pub(crate) mod window;

// Saving past this many entries drops the oldest.
const MOST: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Saved {
    pub(crate) room_id: String,
    pub(crate) event_id: String,
    /// Unix milliseconds.
    #[serde(default, rename = "saved_ms")]
    pub(crate) at_ms: u64,
}

/// Newest first.
#[derive(Clone, Debug, Default, Serialize, Deserialize, EventContent)]
#[ruma_event(type = "io.github.ceearrbee.saved", kind = GlobalAccountData)]
pub(crate) struct SavedEventContent {
    #[serde(default)]
    saved: Vec<Saved>,
}

thread_local! {
    // Synchronous copy for the UI, kept in sync with account data.
    static STORE: RefCell<Synced<SavedEventContent>> = RefCell::default();
}

pub(crate) fn set_client(client: Client) {
    account_data::attach(&STORE, client, || {});
}

pub(crate) fn clear_client() {
    account_data::detach(&STORE);
}

/// Newest first.
pub(crate) fn list() -> Vec<Saved> {
    account_data::read(&STORE, |content| content.saved.clone())
}

pub(crate) fn is_saved(event_id: &str) -> bool {
    account_data::read(&STORE, |content| {
        content.saved.iter().any(|saved| saved.event_id == event_id)
    })
}

fn drops_oldest(saved: &[Saved], event_id: &str) -> bool {
    saved.len() >= MOST && !saved.iter().any(|one| one.event_id == event_id)
}

pub(crate) fn would_drop_oldest(event_id: &str) -> bool {
    account_data::read(&STORE, |content| drops_oldest(&content.saved, event_id))
}

/// Saves or unsaves the message. Returns `false` while the list hasn't loaded.
#[must_use]
pub(crate) fn toggle(room_id: &str, event_id: &str, now_ms: u64) -> bool {
    account_data::edit(&STORE, "saved messages", |content| {
        apply_toggle(&mut content.saved, room_id, event_id, now_ms);
    })
}

/// Returns `false` while the list hasn't loaded.
#[must_use]
pub(crate) fn remove(event_id: &str) -> bool {
    account_data::edit(&STORE, "saved messages", |content| {
        content.saved.retain(|saved| saved.event_id != event_id);
    })
}

fn apply_toggle(saved: &mut Vec<Saved>, room_id: &str, event_id: &str, now_ms: u64) {
    let before = saved.len();
    saved.retain(|one| one.event_id != event_id);
    if saved.len() != before {
        return;
    }
    saved.insert(
        0,
        Saved {
            room_id: room_id.to_owned(),
            event_id: event_id.to_owned(),
            at_ms: now_ms,
        },
    );
    saved.truncate(MOST);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_save_removes_saved_message() {
        let mut saved = Vec::new();
        apply_toggle(&mut saved, "!r:h", "$a", 1);
        apply_toggle(&mut saved, "!r:h", "$b", 2);
        assert_eq!(saved[0].event_id, "$b");
        apply_toggle(&mut saved, "!r:h", "$a", 3);
        assert_eq!(saved.len(), 1, "second save removes");
        assert_eq!(saved[0].event_id, "$b");
    }

    #[test]
    fn only_new_save_drops_oldest() {
        let mut saved = Vec::new();
        for index in 0..MOST {
            apply_toggle(&mut saved, "!r:h", &format!("${index}"), 0);
        }
        assert!(drops_oldest(&saved, "$new"));
        assert!(!drops_oldest(&saved, "$7"), "second save removes");
        saved.pop();
        assert!(!drops_oldest(&saved, "$new"), "room is left");
    }

    #[test]
    fn saved_list_caps_and_omits_text() {
        let mut saved = Vec::new();
        for index in 0..=MOST {
            apply_toggle(&mut saved, "!r:h", &format!("${index}"), 0);
        }
        assert_eq!(saved.len(), MOST);
        assert_eq!(saved[0].event_id, format!("${MOST}"));
        let content = SavedEventContent { saved };
        let json = serde_json::to_value(&content).expect("json");
        let keys: Vec<&String> = json["saved"][0]
            .as_object()
            .expect("an object")
            .keys()
            .collect();
        assert_eq!(
            keys,
            ["event_id", "room_id", "saved_ms"],
            "IDs and time only"
        );
    }
}
