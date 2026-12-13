//! The emoji the user uses most, in Element's `io.element.recent_emoji` account data. The list
//! follows the account between Breve and Element; `chat::expression_emoji` is the picker.

use std::cell::RefCell;

use matrix_sdk::ruma::events::macros::EventContent;
use matrix_sdk::Client;
use serde::{Deserialize, Serialize};

use crate::support::account_data::{self, Synced};

pub(crate) const SHOWN: usize = 24;

// Number of emoji the event keeps, matching the list size Element writes.
const KEPT: usize = 100;

/// The recent emoji with their counts, as Element writes them:
/// `{"recent_emoji": [["😀", 3], ...]}`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, EventContent)]
#[ruma_event(type = "io.element.recent_emoji", kind = GlobalAccountData)]
pub(crate) struct RecentEmojiEventContent {
    #[serde(default)]
    recent_emoji: Vec<(String, u64)>,
}

// Keeps use-count order, and an emoji goes before the others of its count.
fn bump(list: &mut Vec<(String, u64)>, emoji: &str) {
    let existing = list.iter().position(|(known, _)| known == emoji);
    let count = existing.map_or(1, |at| list.remove(at).1.saturating_add(1));
    // Another client can write a list in another order.
    list.sort_by_key(|(_, uses)| std::cmp::Reverse(*uses));
    let at = list
        .iter()
        .position(|(_, uses)| *uses <= count)
        .unwrap_or(list.len());
    list.insert(at, (emoji.to_owned(), count));
    list.truncate(KEPT);
}

fn ranked(list: &[(String, u64)], limit: usize) -> Vec<String> {
    let mut sorted: Vec<&(String, u64)> = list.iter().collect();
    sorted.sort_by_key(|(_, uses)| std::cmp::Reverse(*uses));
    sorted
        .into_iter()
        .take(limit)
        .map(|(emoji, _)| emoji.clone())
        .collect()
}

thread_local! {
    static STORE: RefCell<Synced<RecentEmojiEventContent>> = RefCell::default();
}

pub(crate) fn set_client(client: Client) {
    account_data::attach(&STORE, client, || {});
}

/// Called on sign-out so no emoji carries over to the next account.
pub(crate) fn clear_client() {
    account_data::detach(&STORE);
}

pub(crate) fn record(emoji: &str) {
    account_data::edit(&STORE, "the recent emoji were not saved", |content| {
        bump(&mut content.recent_emoji, emoji);
    });
}

pub(crate) fn shown() -> Vec<String> {
    account_data::read(&STORE, |content| ranked(&content.recent_emoji, SHOWN))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(emoji: &str, uses: u64) -> (String, u64) {
        (emoji.to_owned(), uses)
    }

    #[test]
    fn first_pick_adds_one_use() {
        let mut list = Vec::new();
        bump(&mut list, "😀");
        assert_eq!(list, [entry("😀", 1)]);
    }

    #[test]
    fn second_pick_counts_again() {
        let mut list = vec![entry("😀", 1), entry("👍", 1)];
        bump(&mut list, "👍");
        assert_eq!(list, [entry("👍", 2), entry("😀", 1)]);
    }

    #[test]
    fn newest_pick_leads_its_count() {
        let mut list = vec![entry("🎉", 3), entry("😀", 1), entry("👍", 1)];
        bump(&mut list, "😂");
        assert_eq!(
            list,
            [
                entry("🎉", 3),
                entry("😂", 1),
                entry("😀", 1),
                entry("👍", 1)
            ]
        );
    }

    #[test]
    fn unordered_list_gets_sorted() {
        let mut list = vec![entry("😀", 1), entry("🎉", 5), entry("👍", 2)];
        bump(&mut list, "👍");
        assert_eq!(list, [entry("🎉", 5), entry("👍", 3), entry("😀", 1)]);
    }

    #[test]
    fn list_capped_count_saturates() {
        let mut list = Vec::new();
        for n in 0..KEPT + 20 {
            bump(&mut list, &format!("e{n}"));
        }
        assert_eq!(list.len(), KEPT);
        assert_eq!(list[0].0, format!("e{}", KEPT + 19));
        let mut full = vec![entry("😀", u64::MAX)];
        bump(&mut full, "😀");
        assert_eq!(full, [entry("😀", u64::MAX)]);
    }

    #[test]
    fn picker_ranks_most_used_first() {
        let list = vec![entry("a", 1), entry("b", 9), entry("c", 4), entry("d", 4)];
        assert_eq!(ranked(&list, 3), ["b", "c", "d"]);
        assert_eq!(ranked(&list, 10), ["b", "c", "d", "a"]);
        assert!(ranked(&[], 5).is_empty());
    }

    #[test]
    fn event_reads_form_that_element_writes() {
        let json = r#"{"recent_emoji":[["😀",3],["👍",1]]}"#;
        let content: RecentEmojiEventContent = serde_json::from_str(json).expect("it reads");
        assert_eq!(content.recent_emoji, [entry("😀", 3), entry("👍", 1)]);
        let empty: RecentEmojiEventContent = serde_json::from_str("{}").expect("it reads");
        assert!(empty.recent_emoji.is_empty());
    }

    #[test]
    fn event_writes_form_that_element_reads() {
        let content = RecentEmojiEventContent {
            recent_emoji: vec![entry("😀", 3)],
        };
        assert_eq!(
            serde_json::to_value(&content).expect("it writes"),
            serde_json::json!({"recent_emoji": [["😀", 3]]})
        );
    }

    #[test]
    fn pick_reaches_picker_then_clears() {
        clear_client();
        record("😀");
        record("👍");
        record("👍");
        assert_eq!(shown(), ["👍", "😀"]);
        clear_client();
        assert!(shown().is_empty());
    }
}
