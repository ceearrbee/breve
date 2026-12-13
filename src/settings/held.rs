//! Keys that Reset to Defaults holds on this device. Sync Settings neither sends nor replaces
//! them. A hold ends when the key changes here or the account brings a later change.

use std::collections::BTreeMap;

use gtk::prelude::*;

use super::backend::Settings;
use super::keys::SYNC_HELD;
use super::stamps::Entry;
use super::transfer::text_of;

/// Each held key with the text it held at the reset and the time of the reset.
pub(crate) type Holds = BTreeMap<String, (String, u64)>;

type Entries = BTreeMap<String, Entry>;

pub(super) fn read(settings: &Settings) -> Holds {
    settings
        .inner
        .as_ref()
        .and_then(|inner| Holds::from_variant(&inner.value(SYNC_HELD)))
        .unwrap_or_default()
}

pub(super) fn hold(settings: &Settings, keys: &[String], now: u64) {
    let Some(inner) = &settings.inner else {
        return;
    };
    let mut holds = read(settings);
    for key in keys {
        holds.insert(key.clone(), (text_of(inner, key), now));
    }
    settings.write(SYNC_HELD, &holds.to_variant());
}

pub(crate) fn holds() -> Holds {
    super::SETTINGS.with(read)
}

pub(crate) fn release(keys: &[String]) {
    super::SETTINGS.with(|settings| release_in(settings, keys));
}

pub(super) fn release_in(settings: &Settings, keys: &[String]) {
    if keys.is_empty() {
        return;
    }
    let mut holds = read(settings);
    for key in keys {
        holds.remove(key);
    }
    settings.write(SYNC_HELD, &holds.to_variant());
}

/// Ends the hold of `key` after a change here. The reset's own change comes before its hold.
pub(super) fn release_changed(settings: &Settings, key: &str) {
    let mut holds = read(settings);
    if holds.remove(key).is_some() {
        settings.write(SYNC_HELD, &holds.to_variant());
    }
}

/// The merge inputs with the held keys taken out.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Split {
    pub(crate) remote: Entries,
    pub(crate) local: Entries,
    pub(crate) current: BTreeMap<String, String>,
    /// The account's entries of the held keys, which go back into the merged result unchanged.
    pub(crate) kept: Entries,
    /// Holds that ended: the key changed here, or the account's time is after the hold's.
    pub(crate) released: Vec<String>,
}

/// Takes held keys out of the merge. A hold ends when the local value changed or the
/// account has a newer write for the key.
pub(crate) fn split(
    remote: &Entries,
    local: &Entries,
    current: &BTreeMap<String, String>,
    holds: &Holds,
) -> Split {
    let mut split = Split {
        remote: remote.clone(),
        local: local.clone(),
        current: current.clone(),
        ..Split::default()
    };
    for (key, (value, at)) in holds {
        let same_here = current.get(key) == Some(value);
        let newer_there = remote
            .get(key)
            .is_some_and(|theirs| theirs.at.is_some_and(|theirs| theirs > *at));
        if !same_here || newer_there {
            split.released.push(key.clone());
            continue;
        }
        split.local.remove(key);
        split.current.remove(key);
        if let Some(theirs) = split.remote.remove(key) {
            split.kept.insert(key.clone(), theirs);
        }
    }
    split
}

/// Takes each held key with no user value here at its current text. A new release can
/// change a default, and that isn't a change by the user.
pub(crate) fn following_defaults(
    holds: Holds,
    current: &BTreeMap<String, String>,
    set: &std::collections::BTreeSet<String>,
) -> Holds {
    holds
        .into_iter()
        .map(|(key, (text, at))| match current.get(&key) {
            Some(now) if !set.contains(&key) => (key, (now.clone(), at)),
            _ => (key, (text, at)),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_default_moves_hold_value() {
        let holds = Holds::from([("skin".to_owned(), ("'warm'".to_owned(), 6_000))]);
        let current = BTreeMap::from([("skin".to_owned(), "'aero'".to_owned())]);
        let unset = std::collections::BTreeSet::new();
        let followed = following_defaults(holds.clone(), &current, &unset);
        assert_eq!(followed["skin"], ("'aero'".to_owned(), 6_000));
        let remote = entries(&[("skin", "'irc'", Some(1_000))]);
        let split = split(&remote, &Entries::new(), &current, &followed);
        assert!(split.released.is_empty(), "the hold stays");

        let set = std::collections::BTreeSet::from(["skin".to_owned()]);
        assert_eq!(
            following_defaults(holds.clone(), &current, &set),
            holds,
            "a user value"
        );
    }

    fn entries(items: &[(&str, &str, Option<u64>)]) -> Entries {
        items
            .iter()
            .map(|(key, value, at)| {
                let entry = Entry {
                    value: (*value).to_owned(),
                    at: *at,
                };
                ((*key).to_owned(), entry)
            })
            .collect()
    }

    fn current(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    fn holds(pairs: &[(&str, &str, u64)]) -> Holds {
        pairs
            .iter()
            .map(|(key, value, at)| ((*key).to_owned(), ((*value).to_owned(), *at)))
            .collect()
    }

    #[test]
    fn held_key_leaves_merge() {
        let account = entries(&[
            ("message-style", "'irc'", Some(1_000)),
            ("skin", "'aero'", None),
        ]);
        let mine = entries(&[("message-style", "'warm'", Some(2_000))]);
        let here = current(&[("message-style", "'warm'"), ("skin", "'breve'")]);
        let split = split(
            &account,
            &mine,
            &here,
            &holds(&[("message-style", "'warm'", 2_000)]),
        );
        assert!(split.released.is_empty());
        assert!(!split.local.contains_key("message-style"));
        assert!(!split.current.contains_key("message-style"));
        assert!(!split.remote.contains_key("message-style"));
        assert_eq!(
            split.kept,
            entries(&[("message-style", "'irc'", Some(1_000))])
        );
        assert!(split.remote.contains_key("skin"), "other keys merge");
    }

    #[test]
    fn remote_change_releases_hold() {
        let account = entries(&[("message-style", "'irc'", Some(3_000))]);
        let here = current(&[("message-style", "'warm'")]);
        let split = split(
            &account,
            &Entries::new(),
            &here,
            &holds(&[("message-style", "'warm'", 2_000)]),
        );
        assert_eq!(split.released, vec!["message-style".to_owned()]);
        assert_eq!(split.remote, account);
        assert!(split.kept.is_empty());
    }

    #[test]
    fn change_here_ends_hold() {
        let mine = entries(&[("message-style", "'irc'", Some(5_000))]);
        let here = current(&[("message-style", "'irc'")]);
        let split = split(
            &Entries::new(),
            &mine,
            &here,
            &holds(&[("message-style", "'warm'", 2_000)]),
        );
        assert_eq!(split.released, vec!["message-style".to_owned()]);
        assert_eq!(split.local, mine);
    }

    #[test]
    fn equal_or_missing_time_holds() {
        let account = entries(&[("a", "'x'", Some(2_000)), ("b", "'y'", None)]);
        let here = current(&[("a", "'d'"), ("b", "'d'")]);
        let held = holds(&[("a", "'d'", 2_000), ("b", "'d'", 2_000)]);
        let split = split(&account, &Entries::new(), &here, &held);
        assert!(split.released.is_empty());
        assert_eq!(split.kept, account);
    }
}
