//! Nicknames and notes about other users, in global account data under our own event type.
//! The spec has no such event. Other users can't read it, but the homeserver stores it unencrypted.

use std::cell::RefCell;
use std::collections::BTreeMap;

use matrix_sdk::ruma::events::macros::EventContent;
use matrix_sdk::Client;
use serde::{Deserialize, Serialize};

use crate::support::account_data::{self, Synced};

pub(crate) mod editor;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ContactCard {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) nickname: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) note: Option<String>,
    /// Sound-theme cue for this user's messages. See [`crate::shell::sound::CONTACT_SOUNDS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) sound: Option<String>,
}

/// Cards by user ID. A card stays after you stop sharing a room with that user.
#[derive(Clone, Debug, Default, Serialize, Deserialize, EventContent)]
#[ruma_event(type = "io.github.ceearrbee.contacts", kind = GlobalAccountData)]
pub(crate) struct ContactsEventContent {
    #[serde(default)]
    cards: BTreeMap<String, ContactCard>,
}

thread_local! {
    // Synchronous copy for the widgets, backed by account data.
    static STORE: RefCell<Synced<ContactsEventContent>> = RefCell::default();
}

pub(crate) fn set_client(client: Client) {
    account_data::attach(&STORE, client, || {
        crate::application::emit(crate::application::Signal::Contacts);
    });
}

/// Clears the cards on logout so the next account can't read them.
pub(crate) fn clear_client() {
    account_data::detach(&STORE);
}

fn cards<T>(f: impl FnOnce(&BTreeMap<String, ContactCard>) -> T) -> T {
    account_data::read(&STORE, |content| f(&content.cards))
}

pub(crate) fn display_name(user_id: &str, fallback: &str) -> String {
    cards(|cards| resolved_name(cards, user_id, fallback))
}

pub(crate) fn note(user_id: &str) -> Option<String> {
    cards(|cards| {
        cards
            .get(user_id)
            .and_then(|card| card.note.as_deref())
            .map(str::trim)
            .filter(|note| !note.is_empty())
            .map(ToOwned::to_owned)
    })
}

/// `None` means the general cue, also for a stored name this build doesn't offer.
pub(crate) fn sound(user_id: &str) -> Option<String> {
    cards(|cards| {
        cards
            .get(user_id)
            .and_then(|card| card.sound.as_deref())
            .filter(|name| crate::shell::sound::contact_sound_label(name).is_some())
            .map(ToOwned::to_owned)
    })
}

pub(crate) fn card(user_id: &str) -> ContactCard {
    cards(|cards| cards.get(user_id).cloned().unwrap_or_default())
}

/// Sets and persists the card, then notifies windows. Empty fields, and an empty card, are
/// removed. Returns `false` while the cards haven't loaded.
#[must_use]
pub(crate) fn set_card(user_id: &str, nickname: &str, note: &str, sound: Option<&str>) -> bool {
    let saved = account_data::edit(&STORE, "contact cards", |content| {
        apply_edit(&mut content.cards, user_id, nickname, note, sound);
    });
    if saved {
        crate::application::emit(crate::application::Signal::Contacts);
    }
    saved
}

fn resolved_name(cards: &BTreeMap<String, ContactCard>, user_id: &str, fallback: &str) -> String {
    cards
        .get(user_id)
        .and_then(|card| card.nickname.as_deref())
        .map(str::trim)
        .filter(|nickname| !nickname.is_empty())
        .map_or_else(|| fallback.to_owned(), ToOwned::to_owned)
}

// Trims the fields into `cards`. An empty field becomes `None`, and an empty card is removed.
fn apply_edit(
    cards: &mut BTreeMap<String, ContactCard>,
    user_id: &str,
    nickname: &str,
    note: &str,
    sound: Option<&str>,
) {
    let field = |text: &str| {
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    };
    let card = ContactCard {
        nickname: field(nickname),
        note: field(note),
        sound: sound.and_then(field),
    };
    if card == ContactCard::default() {
        cards.remove(user_id);
    } else {
        cards.insert(user_id.to_owned(), card);
    }
}

#[cfg(test)]
mod tests {
    use super::{apply_edit, resolved_name, ContactCard, ContactsEventContent};
    use std::collections::BTreeMap;

    fn cards(entries: &[(&str, Option<&str>, Option<&str>)]) -> BTreeMap<String, ContactCard> {
        entries
            .iter()
            .map(|(id, nickname, note)| {
                (
                    (*id).to_owned(),
                    ContactCard {
                        nickname: nickname.map(ToOwned::to_owned),
                        note: note.map(ToOwned::to_owned),
                        sound: None,
                    },
                )
            })
            .collect()
    }

    #[test]
    fn nickname_replaces_name_from_homeserver() {
        let cards = cards(&[("@alice:example.org", Some("Ana"), None)]);
        assert_eq!(
            resolved_name(&cards, "@alice:example.org", "Anastasia"),
            "Ana"
        );
    }

    #[test]
    fn no_card_keeps_fallback() {
        let cards = cards(&[("@alice:example.org", Some("Ana"), None)]);
        assert_eq!(resolved_name(&cards, "@bob:example.org", "Bob"), "Bob");
        assert_eq!(
            resolved_name(&BTreeMap::new(), "@bob:example.org", "Bob"),
            "Bob"
        );
    }

    #[test]
    fn empty_nickname_falls_back() {
        let cards = cards(&[
            ("@alice:example.org", None, Some("Met at work")),
            ("@bob:example.org", Some(""), None),
            ("@carol:example.org", Some("   "), None),
        ]);
        assert_eq!(resolved_name(&cards, "@alice:example.org", "Ana"), "Ana");
        assert_eq!(resolved_name(&cards, "@bob:example.org", "Bob"), "Bob");
        assert_eq!(resolved_name(&cards, "@carol:example.org", "Cai"), "Cai");
    }

    #[test]
    fn edit_trims_and_round_trips() {
        let mut cards = BTreeMap::new();
        apply_edit(
            &mut cards,
            "@alice:example.org",
            "  Ana  ",
            "  Met at work  ",
            None,
        );
        let card = cards.get("@alice:example.org").expect("the card is stored");
        assert_eq!(card.nickname.as_deref(), Some("Ana"));
        assert_eq!(card.note.as_deref(), Some("Met at work"));
    }

    #[test]
    fn emptying_both_fields_removes_card() {
        let mut cards = cards(&[("@alice:example.org", Some("Ana"), Some("Met at work"))]);
        apply_edit(&mut cards, "@alice:example.org", "", "   ", None);
        assert!(cards.is_empty());
    }

    #[test]
    fn one_field_edit_retains_card() {
        let mut cards = cards(&[("@alice:example.org", Some("Ana"), Some("Met at work"))]);
        apply_edit(&mut cards, "@alice:example.org", "", "Met at work", None);
        let card = cards
            .get("@alice:example.org")
            .expect("the note keeps the card");
        assert_eq!(card.nickname, None);
        assert_eq!(card.note.as_deref(), Some("Met at work"));
    }

    #[test]
    fn card_without_shared_room_kept() {
        let mut cards = cards(&[("@gone:example.org", Some("Ana"), Some("Met at work"))]);
        apply_edit(&mut cards, "@bob:example.org", "Bob", "", None);
        assert_eq!(cards.len(), 2);
        assert_eq!(
            cards
                .get("@gone:example.org")
                .and_then(|card| card.nickname.as_deref()),
            Some("Ana")
        );
    }

    #[test]
    fn store_reads_back_edit() {
        use super::{card, display_name, note, set_card, sound};
        // With no client, nothing is persisted, but the cache still answers.
        assert!(set_card(
            "@alice:example.org",
            "Ana",
            "  Met at work  ",
            Some("bell")
        ));
        assert_eq!(display_name("@alice:example.org", "Anastasia"), "Ana");
        assert_eq!(note("@alice:example.org").as_deref(), Some("Met at work"));
        assert_eq!(card("@alice:example.org").nickname.as_deref(), Some("Ana"));
        assert_eq!(sound("@alice:example.org").as_deref(), Some("bell"));

        assert!(set_card("@alice:example.org", "Ana", "   ", None));
        assert_eq!(note("@alice:example.org"), None);
        assert_eq!(sound("@alice:example.org"), None);

        assert!(set_card(
            "@alice:example.org",
            "Ana",
            "",
            Some("a-sound-we-never-offer")
        ));
        assert_eq!(sound("@alice:example.org"), None);

        assert_eq!(note("@bob:example.org"), None);
        assert_eq!(card("@bob:example.org"), ContactCard::default());
    }

    #[matrix_sdk_test::async_test]
    async fn test_edit_before_load_refused() {
        use super::{card, set_card, STORE};
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        crate::support::account_data::hold_unloaded(&STORE, server.client_builder().build().await);
        // No PUT is mounted, and a write of the empty copy would replace the cards.
        assert!(!set_card("@alice:example.org", "Ana", "", None));
        assert_eq!(card("@alice:example.org"), ContactCard::default());
    }

    #[test]
    fn stored_form_json_round_trip() {
        let mut content = ContactsEventContent::default();
        apply_edit(
            &mut content.cards,
            "@alice:example.org",
            "Ana",
            "Met at work",
            None,
        );
        let json = serde_json::to_string(&content).expect("the content serializes");
        assert!(!json.contains("null"), "no nulls: {json}");
        let back: ContactsEventContent =
            serde_json::from_str(&json).expect("the content deserializes");
        assert_eq!(back.cards, content.cards);
    }

    #[test]
    fn unknown_card_field_ignored() {
        // A card written by a later version of Breve still reads.
        let json =
            r#"{"cards":{"@alice:example.org":{"nickname":"Ana","sound":"bell"}},"extra":1}"#;
        let content: ContactsEventContent =
            serde_json::from_str(json).expect("unknown fields are tolerated");
        assert_eq!(
            resolved_name(&content.cards, "@alice:example.org", "Anastasia"),
            "Ana"
        );
    }
}
