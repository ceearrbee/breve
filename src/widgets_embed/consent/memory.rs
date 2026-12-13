//! Kept widget answers on this device, one JSON object per entry of the `widget-consents` key. The
//! key joins account, room, state key and the widget URL without its fragment.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Grant {
    #[serde(default)]
    pub(crate) capabilities: Vec<String>,
    /// `Some(true)` allowed, `Some(false)` refused, `None` not asked.
    #[serde(default)]
    pub(crate) openid: Option<bool>,
    #[serde(default)]
    pub(crate) personal: bool,
    /// Sticker permission (`m.sticker`), with the same three states as `openid`.
    #[serde(default)]
    pub(crate) sticker: Option<bool>,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    key: String,
    #[serde(flatten)]
    grant: Grant,
}

const KEY_PARTS: usize = 4;

/// Key of a widget for the account `user_id`. `url` is the state event's URL with placeholders
/// included, which keeps the key the same on each open. The query is part of the key. A changed
/// query can point the widget at other data. Another account on this device gets none of
/// these answers.
pub(crate) fn key(user_id: &str, room_id: &str, state_key: &str, url: &str) -> String {
    let address = url.split('#').next().unwrap_or_default();
    format!("{user_id}\n{room_id}\n{state_key}\n{address}")
}

pub(crate) fn key_of(room: &matrix_sdk::Room, widget: &crate::matrix::RoomWidget) -> String {
    keys_of(room, widget, false).grant_key
}

pub(crate) fn keys_of(
    room: &matrix_sdk::Room,
    widget: &crate::matrix::RoomWidget,
    of_account: bool,
) -> Keys {
    keys(
        room.client().user_id().map_or("", |user| user.as_str()),
        room.room_id().as_str(),
        widget,
        of_account,
    )
}

/// Keys of a widget. `grant_key` covers the capabilities, `OpenID` and the personal placeholders;
/// `sticker_key` covers the sticker grant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Keys {
    pub(crate) grant_key: String,
    pub(crate) sticker_key: String,
}

/// `of_account` is true for a widget from `m.widgets` rather than from the room.
pub(crate) fn keys(
    user_id: &str,
    room_id: &str,
    widget: &crate::matrix::RoomWidget,
    of_account: bool,
) -> Keys {
    let grant_key = key(user_id, room_id, &widget.state_key, &widget.url);
    // The account's sticker picker is the same in each room and asks once. A room widget is never
    // the account's, whatever its type.
    let sticker_key = if of_account {
        key(user_id, "", &widget.state_key, &widget.url)
    } else {
        grant_key.clone()
    };
    Keys {
        grant_key,
        sticker_key,
    }
}

// True when `key` has four parts. An entry of an older build has no account, and a part with a
// line break could make two keys equal. Neither matches a widget.
fn current(key: &str) -> bool {
    key.split('\n').count() == KEY_PARTS
}

pub(crate) fn new_part(asked: &[String], granted: &[String]) -> Vec<String> {
    asked
        .iter()
        .filter(|cap| !granted.contains(cap))
        .cloned()
        .collect()
}

pub(crate) fn kept_part(asked: &[String], granted: &[String]) -> Vec<String> {
    asked
        .iter()
        .filter(|cap| granted.contains(cap))
        .cloned()
        .collect()
}

pub(crate) fn merge(kept: &[String], more: &[String]) -> Vec<String> {
    let mut all: Vec<String> = kept.iter().chain(more).cloned().collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// A bad entry counts as none.
pub(crate) fn find(entries: &[String], key: &str) -> Option<Grant> {
    if !current(key) {
        return None;
    }
    entries
        .iter()
        .filter_map(|text| serde_json::from_str::<Entry>(text).ok())
        .find(|entry| entry.key == key)
        .map(|entry| entry.grant)
}

pub(crate) fn put(entries: &[String], key: &str, grant: &Grant) -> Vec<String> {
    let mut out = without(entries, key);
    let entry = Entry {
        key: key.to_owned(),
        grant: grant.clone(),
    };
    if let Ok(text) = serde_json::to_string(&entry) {
        out.push(text);
    }
    out
}

/// A bad entry, and an entry from an older build, is removed too.
pub(crate) fn without(entries: &[String], key: &str) -> Vec<String> {
    entries
        .iter()
        .filter(|text| {
            serde_json::from_str::<Entry>(text)
                .is_ok_and(|entry| entry.key != key && current(&entry.key))
        })
        .cloned()
        .collect()
}

pub(crate) fn load(key: &str) -> Option<Grant> {
    find(&crate::settings::widget_consents(), key)
}

pub(crate) fn store(key: &str, grant: &Grant) {
    crate::settings::set_widget_consents(&put(&crate::settings::widget_consents(), key, grant));
}

pub(crate) fn revoke(key: &str) {
    crate::settings::set_widget_consents(&without(&crate::settings::widget_consents(), key));
}

/// Forgets every widget answer at sign-out. A profile holds one account. Every answer belongs to it.
pub(crate) fn revoke_all() {
    crate::settings::set_widget_consents(&[]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_sticker_picker_asks_once() {
        let picker = crate::room_widgets::test_widget("https://p.example/", "P", "m.stickerpicker");
        let (a, b) = (
            keys(ANN, "!a:example.org", &picker, true),
            keys(ANN, "!b:example.org", &picker, true),
        );
        assert_eq!(a.sticker_key, b.sticker_key);
        assert!(current(&a.sticker_key), "four parts without room");
        assert_ne!(a.grant_key, b.grant_key, "answers per room");
    }

    #[test]
    fn room_picker_answers_per_room() {
        let fake = crate::room_widgets::test_widget("https://p.example/", "P", "m.stickerpicker");
        let (a, b) = (
            keys(ANN, "!a:example.org", &fake, false),
            keys(ANN, "!b:example.org", &fake, false),
        );
        assert_ne!(a.grant_key, b.grant_key);
        assert_ne!(a.sticker_key, b.sticker_key);
        assert_ne!(
            a.sticker_key,
            keys(ANN, "!a:example.org", &fake, true).sticker_key,
            "no account sticker answer"
        );
    }

    fn caps(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    const ANN: &str = "@alice:example.org";

    #[test]
    fn key_keeps_query_drops_fragment() {
        assert_eq!(
            key(
                ANN,
                "!r:example.org",
                "w1",
                "https://w.example/app?u=$matrix_user_id#top"
            ),
            "@alice:example.org\n!r:example.org\nw1\nhttps://w.example/app?u=$matrix_user_id"
        );
        assert_eq!(
            key(ANN, "!r:example.org", "w1", "https://w.example/app?a=1#top"),
            key(ANN, "!r:example.org", "w1", "https://w.example/app?a=1#end")
        );
        assert_ne!(
            key(ANN, "!r:example.org", "w1", "https://a/"),
            key(ANN, "!r:example.org", "w2", "https://a/")
        );
    }

    #[test]
    fn another_query_is_another_widget() {
        assert_ne!(
            key(ANN, "!r:example.org", "w1", "https://w.example/app?doc=1"),
            key(ANN, "!r:example.org", "w1", "https://w.example/app?doc=2")
        );
    }

    #[test]
    fn another_account_gets_no_grant() {
        let url = "https://w.example/app";
        let entries = put(
            &[],
            &key(ANN, "!r:example.org", "w1", url),
            &Grant::default(),
        );
        assert!(find(&entries, &key(ANN, "!r:example.org", "w1", url)).is_some());
        assert_eq!(
            find(
                &entries,
                &key("@bob:example.org", "!r:example.org", "w1", url)
            ),
            None
        );
    }

    #[test]
    fn line_break_part_matches_nothing() {
        let k = key(ANN, "!r:example.org", "w\n1", "https://w.example/app");
        let entries = put(&[], &k, &Grant::default());
        assert_eq!(find(&entries, &k), None);
    }

    #[test]
    fn entry_without_account_ignored() {
        let old = r#"{"key":"!r:example.org\nw1\nhttps://w.example/app","openid":true}"#.to_owned();
        let entries = vec![old];
        let now = key(ANN, "!r:example.org", "w1", "https://w.example/app");
        assert_eq!(find(&entries, &now), None);
        let written = put(&entries, &now, &Grant::default());
        assert_eq!(written.len(), 1);
        assert!(find(&written, &now).is_some());
    }

    #[test]
    fn subset_grant_asks_nothing() {
        let granted = caps(&["a", "b", "c"]);
        assert!(new_part(&caps(&["a", "c"]), &granted).is_empty());
        assert_eq!(kept_part(&caps(&["a", "c"]), &granted), caps(&["a", "c"]));
    }

    #[test]
    fn larger_request_asks_new_caps() {
        let granted = caps(&["a", "b"]);
        assert_eq!(
            new_part(&caps(&["a", "d", "b", "e"]), &granted),
            caps(&["d", "e"])
        );
        assert_eq!(kept_part(&caps(&["a", "d"]), &granted), caps(&["a"]));
    }

    #[test]
    fn merge_sorts_and_drops_repeats() {
        assert_eq!(
            merge(&caps(&["b", "a"]), &caps(&["a", "c"])),
            caps(&["a", "b", "c"])
        );
    }

    #[test]
    fn put_find_revoke_round_trip() {
        let grant = Grant {
            capabilities: caps(&["a"]),
            openid: Some(true),
            personal: true,
            sticker: None,
        };
        let (k1, k2) = (
            key(ANN, "!r:example.org", "w1", "a"),
            key(ANN, "!r:example.org", "w2", "a"),
        );
        let entries = put(&[], &k1, &grant);
        let entries = put(&entries, &k2, &Grant::default());
        assert_eq!(find(&entries, &k1), Some(grant.clone()));
        assert_eq!(find(&entries, &k2), Some(Grant::default()));
        let changed = Grant {
            openid: Some(false),
            ..grant
        };
        let entries = put(&entries, &k1, &changed);
        assert_eq!(entries.len(), 2);
        assert_eq!(find(&entries, &k1), Some(changed));
        let entries = without(&entries, &k1);
        assert_eq!(find(&entries, &k1), None);
        assert!(find(&entries, &k2).is_some());
    }

    #[test]
    fn bad_entry_grants_nothing_removed() {
        let k = key(ANN, "!r:example.org", "w1", "a");
        let entry = serde_json::json!({ "key": k }).to_string();
        let entries = vec!["not json".to_owned(), entry];
        assert_eq!(find(&entries, &k), Some(Grant::default()));
        assert_eq!(find(&entries, "x"), None);
        assert_eq!(without(&entries, "x").len(), 1);
    }
}
