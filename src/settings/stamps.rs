//! Last-change time of each transferable key on this device, for the Sync Settings merge. Any write
//! counts (user, reset, import). Times use this device's clock.

use std::cell::RefCell;
use std::collections::BTreeMap;

use gtk::prelude::*;

use super::backend::Settings;
use super::broadcast::watched_key;
use super::keys::SYNC_TIMES;
use super::transfer::{held_of, parsed, text_of, Held, TRANSFERABLE};

// Each stamped key with the value it held at the stamp and the time of the stamp, in
// milliseconds since the epoch. A time of 0 is a value taken from an account that gave no time.
type Stamps = BTreeMap<String, (String, u64)>;

/// One key as Sync Settings sees it: the `GVariant` text of the value, and when it last changed
/// if this device knows. A value with no time loses to any value with one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) value: String,
    pub(crate) at: Option<u64>,
}

/// What this device offers to Sync Settings.
#[derive(Debug)]
pub(crate) struct Local {
    /// Each key the device changed, or holds a user value for, with its time if known. A key
    /// never touched is not here: it has nothing to offer.
    pub(crate) entries: BTreeMap<String, Entry>,
    /// The text of every transferable key as it is now, the defaults included.
    pub(crate) current: BTreeMap<String, String>,
    /// The keys with a user value here.
    pub(crate) set: std::collections::BTreeSet<String>,
}

thread_local! {
    // The changes seen and not yet written to the store, each with its time. The write waits for
    // the next idle, but a merge that runs before it still sees the change.
    static UNSEEN: RefCell<Vec<(&'static str, u64)>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

fn read(settings: &Settings) -> Stamps {
    settings
        .inner
        .as_ref()
        .and_then(|inner| Stamps::from_variant(&inner.value(SYNC_TIMES)))
        .unwrap_or_default()
}

fn save(settings: &Settings, stamps: &Stamps) {
    settings.write(SYNC_TIMES, &stamps.to_variant());
}

/// Whether `key` has a stamp: a change, a reset or the account's value reached it. A Reset to
/// Defaults removes the stored value and keeps the stamp.
pub(super) fn is_stamped(settings: &Settings, key: &str) -> bool {
    read(settings).contains_key(key)
}

// Stamps each of `values` (key and current text) at `now` if the text isn't the stamped one.
// A key with no stamp is stamped only if `fresh`. Returns whether a stamp changed.
fn settle<'a>(
    stamps: &mut Stamps,
    now: u64,
    values: impl Iterator<Item = (&'a str, &'a str)>,
    fresh: bool,
) -> bool {
    let mut changed = false;
    for (key, value) in values {
        let stamped = stamps.get(key);
        if stamped.map_or(!fresh, |(held, _)| held == value) {
            continue;
        }
        stamps.insert(key.to_owned(), (value.to_owned(), now));
        changed = true;
    }
    changed
}

// The entries of the keys that are stamped or hold a user value. A stamp whose value isn't the
// current one gives no time.
fn entries_of(stamps: &Stamps, held: &BTreeMap<String, Held>) -> BTreeMap<String, Entry> {
    held.iter()
        .filter(|(key, held)| held.user_set || stamps.contains_key(*key))
        .map(|(key, held)| {
            let at = stamps
                .get(key)
                .filter(|(value, at)| *value == held.text && *at > 0)
                .map(|(_, at)| *at);
            let entry = Entry {
                value: held.text.clone(),
                at,
            };
            (key.clone(), entry)
        })
        .collect()
}

/// Stamps each of `noted` (key and time of the change) whose value isn't the stamped one.
pub(super) fn record(settings: &Settings, noted: &[(&str, u64)]) {
    let Some(inner) = &settings.inner else {
        return;
    };
    let mut stamps = read(settings);
    let mut changed = false;
    for (key, at) in noted {
        let text = text_of(inner, key);
        changed |= settle(
            &mut stamps,
            *at,
            std::iter::once((*key, text.as_str())),
            true,
        );
    }
    if changed {
        save(settings, &stamps);
    }
}

/// Stamps each of `keys` at `at` with its current text, even where that text is stamped already.
pub(super) fn redate(settings: &Settings, keys: &[String], at: u64) {
    let Some(inner) = settings.inner.as_ref().filter(|_| !keys.is_empty()) else {
        return;
    };
    let mut stamps = read(settings);
    for key in keys {
        stamps.insert(key.clone(), (text_of(inner, key), at));
    }
    save(settings, &stamps);
}

fn flush(settings: &Settings) {
    let noted = UNSEEN.with(|unseen| std::mem::take(&mut *unseen.borrow_mut()));
    record(settings, &noted);
}

fn note(key: &'static str) {
    UNSEEN.with(|unseen| unseen.borrow_mut().push((key, now_ms())));
}

// Returns the closure that stamps a change of a transferable key. The noted changes are written
// at the next idle, once per burst, and at quit. A change just before the quit keeps its time.
fn stamper(settings: &Settings) -> impl Fn(&'static str) {
    let stored = Settings {
        inner: settings.inner.clone(),
    };
    let write_later = crate::support::debounce::coalesce_kept(0, move || flush(&stored));
    move |key| {
        note(key);
        write_later();
    }
}

/// Call it after the store's own start-up writes, which aren't changes by the user.
pub(super) fn watch(settings: &Settings) {
    let Some(inner) = &settings.inner else {
        return;
    };
    let stamp = stamper(settings);
    let stored = Settings {
        inner: settings.inner.clone(),
    };
    inner.connect_changed(None, move |_, key| {
        if let Some(key) = watched_key(TRANSFERABLE, key) {
            super::held::release_changed(&stored, key);
            stamp(key);
        }
    });
}

pub(super) fn local_at(settings: &Settings, now: u64) -> Local {
    let Some(held) = settings.inner.as_ref().and_then(held_of) else {
        return Local {
            entries: BTreeMap::new(),
            current: BTreeMap::new(),
            set: std::collections::BTreeSet::new(),
        };
    };
    flush(settings);
    let mut stamps = read(settings);
    // A set key that changed with no signal, such as an edit of the file, changed just now. A
    // default that changed with a release is no change of the user's.
    let values = held
        .iter()
        .filter(|(_, held)| held.user_set)
        .map(|(key, held)| (key.as_str(), held.text.as_str()));
    if settle(&mut stamps, now, values, false) {
        save(settings, &stamps);
    }
    Local {
        entries: entries_of(&stamps, &held),
        set: held
            .iter()
            .filter(|(_, held)| held.user_set)
            .map(|(key, _)| key.clone())
            .collect(),
        current: held
            .into_iter()
            .map(|(key, held)| (key, held.text))
            .collect(),
    }
}

pub(crate) fn local() -> Local {
    super::SETTINGS.with(|settings| local_at(settings, now_ms()))
}

fn adopt_into(settings: &Settings, winners: &[(String, Entry)]) {
    let Some(inner) = &settings.inner else {
        return;
    };
    let mut stamps = read(settings);
    let mut taken = false;
    for (key, entry) in winners {
        if let Some(value) = parsed(inner, key, &entry.value) {
            let text = value.print(true).to_string();
            stamps.insert(key.clone(), (text, entry.at.unwrap_or(0)));
            taken = true;
        }
    }
    if taken {
        save(settings, &stamps);
    }
}

/// Adopts the account's `winners` as stamps. Call it before writing the values. The write then
/// isn't stamped as a change made here.
pub(crate) fn adopt(winners: &[(String, Entry)]) {
    super::SETTINGS.with(|settings| adopt_into(settings, winners));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::transfer::schema_settings;

    fn stamps(pairs: &[(&str, &str, u64)]) -> Stamps {
        pairs
            .iter()
            .map(|(key, value, at)| ((*key).to_owned(), ((*value).to_owned(), *at)))
            .collect()
    }

    fn held(pairs: &[(&str, &str, bool)]) -> BTreeMap<String, Held> {
        pairs
            .iter()
            .map(|(key, text, user_set)| {
                let held = Held {
                    text: (*text).to_owned(),
                    user_set: *user_set,
                };
                ((*key).to_owned(), held)
            })
            .collect()
    }

    fn entry(value: &str, at: Option<u64>) -> Entry {
        Entry {
            value: value.to_owned(),
            at,
        }
    }

    #[test]
    fn new_value_stamped_at_change() {
        let mut map = stamps(&[("skin", "'aero'", 100)]);
        let changed = settle(&mut map, 500, [("skin", "'breve'")].into_iter(), true);
        assert!(changed);
        assert_eq!(map, stamps(&[("skin", "'breve'", 500)]));
    }

    #[test]
    fn unchanged_value_not_restamped() {
        let mut map = stamps(&[("skin", "'aero'", 100)]);
        assert!(!settle(
            &mut map,
            500,
            [("skin", "'aero'")].into_iter(),
            true
        ));
        assert_eq!(map, stamps(&[("skin", "'aero'", 100)]));
    }

    #[test]
    fn change_stamps_unstamped_key() {
        let mut map = Stamps::new();
        assert!(!settle(
            &mut map,
            500,
            [("skin", "'aero'")].into_iter(),
            false
        ));
        assert!(map.is_empty(), "old key, no time");
        assert!(settle(
            &mut map,
            500,
            [("skin", "'aero'")].into_iter(),
            true
        ));
        assert_eq!(map, stamps(&[("skin", "'aero'", 500)]));
    }

    #[test]
    fn key_time_needs_current_stamp() {
        let map = stamps(&[
            ("skin", "'aero'", 100),
            ("accent", "'red'", 200),
            ("tab-filter", "true", 0),
            ("ui-density", "'wide'", 400),
        ]);
        let now = held(&[
            ("skin", "'aero'", true),
            ("accent", "'blue'", true),
            ("tab-filter", "true", true),
            ("ui-density", "'compact'", false),
            ("text-scale", "1.0", true),
            ("line-width", "40", false),
        ]);
        let entries = entries_of(&map, &now);
        assert_eq!(entries["skin"], entry("'aero'", Some(100)));
        assert_eq!(
            entries["accent"],
            entry("'blue'", None),
            "stale stamp ignored"
        );
        assert_eq!(
            entries["tab-filter"],
            entry("true", None),
            "time 0 is unknown"
        );
        assert_eq!(
            entries["ui-density"],
            entry("'compact'", None),
            "default key offered"
        );
        assert_eq!(entries["text-scale"], entry("1.0", None));
        assert!(!entries.contains_key("line-width"), "untouched key");
    }

    #[test]
    fn stamps_are_kept_in_store() {
        skip_without_gtk!();
        let Some(inner) = schema_settings() else {
            return;
        };
        let settings = Settings { inner: Some(inner) };
        assert!(read(&settings).is_empty());
        let map = stamps(&[("skin", "'aero'", 100), ("accent", "'red'", 0)]);
        save(&settings, &map);
        assert_eq!(read(&settings), map);
    }

    #[test]
    fn same_value_reuses_stamp_time() {
        skip_without_gtk!();
        let Some(inner) = schema_settings() else {
            return;
        };
        let settings = Settings { inner: Some(inner) };
        settings.write("message-style", &"irc".to_variant());
        record(&settings, &[("message-style", 1_000)]);
        assert_eq!(read(&settings)["message-style"], ("'irc'".into(), 1_000));

        record(&settings, &[("message-style", 2_000)]);
        assert_eq!(
            read(&settings)["message-style"],
            ("'irc'".into(), 1_000),
            "no change"
        );

        settings.write("message-style", &"rows".to_variant());
        record(&settings, &[("message-style", 3_000)]);
        assert_eq!(read(&settings)["message-style"], ("'rows'".into(), 3_000));
    }

    #[test]
    fn account_value_skips_new_stamp() {
        skip_without_gtk!();
        let Some(inner) = schema_settings() else {
            return;
        };
        let settings = Settings { inner: Some(inner) };
        let winners = [
            ("message-style".to_owned(), entry("'irc'", Some(5_000))),
            ("skin".to_owned(), entry("'aero'", None)),
        ];
        adopt_into(&settings, &winners);
        settings.write("message-style", &"irc".to_variant());
        settings.write("skin", &"aero".to_variant());
        record(&settings, &[("message-style", 9_000), ("skin", 9_000)]);
        let map = read(&settings);
        assert_eq!(map["message-style"], ("'irc'".into(), 5_000));
        assert_eq!(map["skin"], ("'aero'".into(), 0));

        let local = local_at(&settings, 9_500);
        assert_eq!(local.entries["message-style"], entry("'irc'", Some(5_000)));
        assert_eq!(local.entries["skin"], entry("'aero'", None));
        assert_eq!(read(&settings), map, "a sweep stamps nothing");
    }

    #[test]
    fn rejected_account_value_unstamped() {
        skip_without_gtk!();
        let Some(inner) = schema_settings() else {
            return;
        };
        let settings = Settings { inner: Some(inner) };
        let winners = [
            ("message-style".to_owned(), entry("'nope'", Some(5_000))),
            ("last-homeserver".to_owned(), entry("'x'", Some(5_000))),
        ];
        adopt_into(&settings, &winners);
        assert!(read(&settings).is_empty());
    }

    #[test]
    fn unseen_change_stamped_at_sweep() {
        skip_without_gtk!();
        let Some(inner) = schema_settings() else {
            return;
        };
        inner
            .set_string("message-style", "bubbles")
            .expect("a value");
        let settings = Settings { inner: Some(inner) };
        save(&settings, &stamps(&[("message-style", "'irc'", 1_000)]));
        let local = local_at(&settings, 4_000);
        assert_eq!(
            local.entries["message-style"],
            entry("'bubbles'", Some(4_000))
        );
        assert_eq!(
            read(&settings)["message-style"],
            ("'bubbles'".into(), 4_000)
        );
    }

    #[test]
    fn new_default_is_not_dated() {
        skip_without_gtk!();
        let Some(inner) = schema_settings() else {
            return;
        };
        let settings = Settings { inner: Some(inner) };
        save(&settings, &stamps(&[("message-style", "'irc'", 1_000)]));
        let local = local_at(&settings, 4_000);
        assert_eq!(local.entries["message-style"], entry("'warm'", None));
        assert_eq!(local.current["message-style"], "'warm'");
        assert_eq!(read(&settings)["message-style"], ("'irc'".into(), 1_000));
    }

    #[test]
    fn unwritten_change_dated_when_made() {
        skip_without_gtk!();
        let Some(inner) = schema_settings() else {
            return;
        };
        let settings = Settings { inner: Some(inner) };
        settings.write("message-style", &"irc".to_variant());
        UNSEEN.with(|unseen| unseen.borrow_mut().push(("message-style", 1_000)));
        let local = local_at(&settings, 9_000);
        assert_eq!(local.entries["message-style"], entry("'irc'", Some(1_000)));
        assert_eq!(read(&settings)["message-style"], ("'irc'".into(), 1_000));
        assert!(UNSEEN.with(|unseen| unseen.borrow().is_empty()));
    }

    #[test]
    fn pending_change_stamped_at_quit() {
        skip_without_gtk!();
        let Some(inner) = schema_settings() else {
            return;
        };
        let ctx = glib::MainContext::default();
        let _guard = ctx.acquire().expect("own the main context");
        let settings = Settings { inner: Some(inner) };
        let stamp = stamper(&settings);
        settings.write("message-style", &"irc".to_variant());
        stamp("message-style");
        assert!(read(&settings).is_empty(), "idle write pending");

        crate::support::debounce::flush_kept();
        let (value, at) = read(&settings)["message-style"].clone();
        assert_eq!(value, "'irc'");
        assert!(at > 0, "change has time");
    }
}
