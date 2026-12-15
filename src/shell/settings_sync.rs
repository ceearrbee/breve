//! Syncs Export Settings keys through global account data, merged key by key with the newest change
//! winning. The homeserver reads account data, so the allow-list holds no consent or secret.

use std::cell::RefCell;
use std::collections::BTreeMap;

use matrix_sdk::ruma::events::macros::EventContent;
use matrix_sdk::Client;
use serde::{Deserialize, Serialize};

use crate::settings::held::{self, Holds};
use crate::settings::stamps::Entry;
use crate::support::account_data::{self, Synced};

const QUIET_MS: u64 = 3000;

// A time further ahead than this counts as a wrong clock.
const CLOCK_SKEW_MS: u64 = 5 * 60 * 1000;

type Entries = BTreeMap<String, Entry>;

/// Key to `GVariant` text, plus a last-change time per key. A Breve from before the times
/// reads `keys` alone and sends without times.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, EventContent)]
#[ruma_event(type = "io.github.ceearrbee.settings", kind = GlobalAccountData)]
pub(crate) struct SettingsEventContent {
    #[serde(default, deserialize_with = "lenient_keys")]
    keys: BTreeMap<String, String>,
    /// Milliseconds since the epoch, for the keys that have a time.
    #[serde(
        default,
        deserialize_with = "lenient_times",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    times: BTreeMap<String, u64>,
    /// Fields of a newer Breve, sent back as they came.
    #[serde(flatten)]
    rest: BTreeMap<String, serde_json::Value>,
}

// Reads `keys` entry by entry. A non-text value or non-map `keys` drops keys and keeps the event.
fn lenient_keys<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, String>, D::Error> {
    lenient_map(deserializer, |value| Some(value.as_str()?.to_owned()))
}

fn lenient_map<'de, D: serde::Deserializer<'de>, T>(
    deserializer: D,
    read: impl Fn(&serde_json::Value) -> Option<T>,
) -> Result<BTreeMap<String, T>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value
        .as_object()
        .map(|map| {
            map.iter()
                .filter_map(|(key, value)| Some((key.clone(), read(value)?)))
                .collect()
        })
        .unwrap_or_default())
}

// Reads `times` entry by entry. A bad entry or a non-map `times` drops times and keeps the event.
fn lenient_times<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, u64>, D::Error> {
    lenient_map(deserializer, serde_json::Value::as_u64)
}

impl SettingsEventContent {
    fn entries(&self) -> Entries {
        self.keys
            .iter()
            .map(|(key, value)| {
                let entry = Entry {
                    value: value.clone(),
                    at: self.times.get(key).copied(),
                };
                (key.clone(), entry)
            })
            .collect()
    }

    // Keeps `rest`, the fields this version doesn't read.
    fn replace_entries(&mut self, entries: &Entries) {
        let rest = std::mem::take(&mut self.rest);
        *self = Self {
            rest,
            ..Self::of(entries)
        };
    }

    fn of(entries: &Entries) -> Self {
        Self {
            keys: entries
                .iter()
                .map(|(key, entry)| (key.clone(), entry.value.clone()))
                .collect(),
            times: entries
                .iter()
                .filter_map(|(key, entry)| Some((key.clone(), entry.at?)))
                .collect(),
            rest: BTreeMap::new(),
        }
    }
}

thread_local! {
    static STORE: RefCell<Synced<SettingsEventContent>> = RefCell::default();
    static TRIGGER: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

// Per-device keys that never sync: fonts, screen size, window mode, the sides of the buddy list,
// power state and the close action. `roster-fold` and `roster-width` hold the divider position, which varies by screen.
const DEVICE_KEYS: [&str; 10] = [
    "font-family",
    "emoji-font",
    "roster-width",
    "roster-fold",
    "roster-on-right",
    "icon-strip-on-right",
    "single-window",
    "auto-scale-to-window",
    "performance-mode",
    "close-action",
];

pub(crate) fn synced_keys<V>(mut keys: BTreeMap<String, V>) -> BTreeMap<String, V> {
    keys.retain(|key, _| !DEVICE_KEYS.contains(&key.as_str()));
    keys
}

fn remote_entries() -> Entries {
    synced_keys(account_data::read(&STORE, SettingsEventContent::entries))
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Merge {
    /// Account entries after the merge. Differs from the account's copy exactly when this device
    /// has something to send, or [`plan`] clamped a time.
    pub(crate) merged: Entries,
    /// Account entries that win here and differ from this device's.
    pub(crate) apply: Vec<(String, Entry)>,
    /// Account entries with this device's value but another time. [`plan`] keeps those whose local
    /// stamp is in the future. Taking the account's time would end it.
    pub(crate) restamp: Vec<(String, Entry)>,
}

/// Merges key by key: the newer time wins, no time loses, and a tie keeps the account's entry. A
/// key only one side has goes to the other. `current` is every key's text here, defaults included.
pub(crate) fn merge(
    remote: &Entries,
    local: &Entries,
    current: &BTreeMap<String, String>,
) -> Merge {
    let local_wins = |key: &String, mine: &Entry| {
        remote
            .get(key)
            .is_none_or(|theirs| theirs.value != mine.value && mine.at > theirs.at)
    };
    let mut merged = remote.clone();
    for (key, mine) in local.iter().filter(|(key, mine)| local_wins(key, mine)) {
        merged.insert(key.clone(), mine.clone());
    }
    let (apply, restamp) = remote
        .iter()
        .filter(|(key, _)| local.get(*key).is_none_or(|mine| !local_wins(key, mine)))
        .filter(|(key, theirs)| {
            current.get(*key) != Some(&theirs.value)
                || local.get(*key).is_some_and(|mine| mine.at != theirs.at)
        })
        .map(|(key, theirs)| (key.clone(), theirs.clone()))
        .partition(|(key, theirs)| current.get(key) != Some(&theirs.value));
    Merge {
        merged,
        apply,
        restamp,
    }
}

// Clamps times more than [`CLOCK_SKEW_MS`] past `now` to `now`. A fast clock elsewhere sends
// future times that no later change here could beat. Smaller gaps are normal skew and stay.
fn clamped(entries: &Entries, now: u64) -> Entries {
    entries
        .iter()
        .map(|(key, entry)| {
            let entry = Entry {
                value: entry.value.clone(),
                at: entry.at.map(|at| {
                    if at > now.saturating_add(CLOCK_SKEW_MS) {
                        now
                    } else {
                        at
                    }
                }),
            };
            (key.clone(), entry)
        })
        .collect()
}

// Merges the account's `raw` entries, clamped to `now`, with this device's. Keys still in
// `holds` keep the account's entry and stay out of the merge. Also returns whether the account
// needs the result (differs from `raw`, or a time was clamped) and the holds that ended.
fn plan(
    raw: &Entries,
    local: &Entries,
    current: &BTreeMap<String, String>,
    holds: &Holds,
    now: u64,
) -> (Merge, bool, Vec<String>) {
    let split = held::split(&clamped(raw, now), local, current, holds);
    let mut merge = merge(&split.remote, &split.local, &split.current);
    // Drop only stamps from a fast clock. A later stamp with the same value is a real change and
    // must beat a change made elsewhere in between.
    let ahead = |at: Option<u64>| at.is_some_and(|at| at > now.saturating_add(CLOCK_SKEW_MS));
    merge
        .restamp
        .retain(|(key, _)| split.local.get(key).is_some_and(|mine| ahead(mine.at)));
    merge.merged.extend(split.kept);
    let send = merge.merged != *raw;
    (merge, send, split.released)
}

// Applies the account's newer values here and sends this device's newer ones. Does nothing when
// Sync Settings is off.
fn reconcile() {
    if !crate::settings::SYNC_SETTINGS.get() {
        return;
    }
    let raw = remote_entries();
    let local = crate::settings::stamps::local();
    let holds = held::following_defaults(held::holds(), &local.current, &local.set);
    let current = synced_keys(local.current);
    let now = crate::settings::stamps::now_ms();
    let (
        Merge {
            merged,
            apply,
            restamp,
        },
        send,
        released,
    ) = plan(&raw, &synced_keys(local.entries), &current, &holds, now);
    held::release(&released);
    if !restamp.is_empty() {
        crate::settings::stamps::adopt(&restamp);
    }
    if !apply.is_empty() {
        crate::settings::stamps::adopt(&apply);
        let values = apply.into_iter().map(|(key, entry)| (key, entry.value));
        if let Ok(changed) = crate::settings::transfer::import_keys(values) {
            if changed > 0 {
                tracing::info!(changed, "applied settings from another device");
                crate::appearance::apply_all_live();
            }
        }
    }
    if send {
        account_data::edit(&STORE, "settings", |content| {
            content.replace_entries(&merged);
        });
    }
}

/// Reads the synced settings from `client` and follows updates.
pub(crate) fn set_client(client: Client) {
    account_data::attach(&STORE, client, reconcile);
    watch_local();
}

pub(crate) fn clear_client() {
    account_data::detach(&STORE);
}

fn watch_local() {
    if TRIGGER.with(|trigger| trigger.borrow().is_some()) {
        return;
    }
    // Not `settle_kept`: a quit has no time to send. `crate::settings::stamps` writes the
    // stamps at quit and the next start sends what the account lacks.
    let trigger = crate::support::debounce::settle(QUIET_MS, reconcile);
    TRIGGER.with(|cell| cell.replace(Some(Box::new(trigger))));
    crate::settings::connect_changed(
        "settings-sync",
        crate::settings::transfer::TRANSFERABLE,
        |keys| {
            if keys.iter().all(|key| DEVICE_KEYS.contains(key)) {
                return;
            }
            TRIGGER.with(|trigger| {
                if let Some(trigger) = trigger.borrow().as_ref() {
                    trigger();
                }
            });
        },
    );
    crate::settings::connect_changed("settings-sync-switch", &["sync-settings"], |_| {
        reconcile();
    });
}

#[cfg(test)]
mod tests {
    use super::{clamped, merge, plan, synced_keys, Entries, Entry, Merge, SettingsEventContent};
    use crate::settings::held::Holds;
    use serde_json::json;
    use std::collections::BTreeMap;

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

    fn applied(merge: &Merge) -> Vec<(&str, &str)> {
        merge
            .apply
            .iter()
            .map(|(key, entry)| (key.as_str(), entry.value.as_str()))
            .collect()
    }

    #[test]
    fn reset_reaches_older_device() {
        let account = entries(&[("message-style", "'warm'", Some(2_000))]);

        let holder = entries(&[("message-style", "'irc'", Some(1_000))]);
        let held = current(&[("message-style", "'irc'")]);
        let merge = merge(&account, &holder, &held);
        assert_eq!(applied(&merge), [("message-style", "'warm'")]);
        assert_eq!(merge.merged, account, "nothing to send");

        let unstamped = entries(&[("message-style", "'irc'", None)]);
        let merge = super::merge(&account, &unstamped, &held);
        assert_eq!(applied(&merge), [("message-style", "'warm'")]);
        assert_eq!(merge.merged, account);
    }

    #[test]
    fn reset_sends_default_over_older() {
        let account = entries(&[("message-style", "'irc'", Some(1_000))]);
        let reset = entries(&[("message-style", "'warm'", Some(2_000))]);
        let held = current(&[("message-style", "'warm'")]);
        let merge = merge(&account, &reset, &held);
        assert_eq!(merge.merged, reset);
        assert!(merge.apply.is_empty());
    }

    #[test]
    fn untouched_key_takes_account_value() {
        let account = entries(&[("skin", "'aero'", Some(1_000))]);
        let merge = merge(&account, &Entries::new(), &current(&[("skin", "'breve'")]));
        assert_eq!(applied(&merge), [("skin", "'aero'")]);
        assert_eq!(merge.merged, account);
        let held = current(&[("skin", "'aero'")]);
        assert!(super::merge(&account, &Entries::new(), &held)
            .apply
            .is_empty());
    }

    #[test]
    fn newer_offline_edit_survives_reconnect() {
        let account = entries(&[
            ("skin", "'aero'", Some(1_000)),
            ("accent", "'red'", Some(1_000)),
        ]);
        let offline = entries(&[("skin", "'gnome'", Some(2_000))]);
        let held = current(&[("skin", "'gnome'"), ("accent", "'red'")]);
        let merge = merge(&account, &offline, &held);
        assert_eq!(merge.merged["skin"], offline["skin"], "the edit goes up");
        assert_eq!(merge.merged["accent"], account["accent"]);
        assert!(merge.apply.is_empty(), "account keeps edit");
    }

    #[test]
    fn enabling_sync_merges_newer_per_key() {
        let account = entries(&[
            ("skin", "'aero'", Some(3_000)),
            ("accent", "'red'", Some(9_000)),
            ("text-scale", "1.5", Some(1_000)),
        ]);
        let device = entries(&[
            ("skin", "'gnome'", Some(5_000)),
            ("accent", "'blue'", Some(4_000)),
            ("ui-density", "'wide'", Some(2_000)),
        ]);
        let held = current(&[
            ("skin", "'gnome'"),
            ("accent", "'blue'"),
            ("ui-density", "'wide'"),
            ("text-scale", "1.0"),
        ]);
        let merge = merge(&account, &device, &held);
        assert_eq!(merge.merged["skin"], device["skin"], "newer here");
        assert_eq!(merge.merged["accent"], account["accent"], "newer there");
        assert_eq!(
            merge.merged["ui-density"], device["ui-density"],
            "only here"
        );
        assert_eq!(merge.merged["text-scale"], account["text-scale"]);
        assert_eq!(
            applied(&merge),
            [("accent", "'red'"), ("text-scale", "1.5")]
        );
    }

    #[test]
    fn merged_entries_stable_on_resend() {
        let device = entries(&[("skin", "'gnome'", Some(5_000))]);
        let held = current(&[("skin", "'gnome'")]);
        let sent = merge(&Entries::new(), &device, &held).merged;
        assert_eq!(sent, device);
        let again = merge(&sent, &device, &held);
        assert_eq!(again.merged, sent);
        assert!(again.apply.is_empty());
    }

    #[test]
    fn account_value_does_not_return() {
        let account = entries(&[("skin", "'gnome'", Some(5_000))]);
        let after_apply = entries(&[("skin", "'gnome'", Some(5_000))]);
        let held = current(&[("skin", "'gnome'")]);
        let merge = merge(&account, &after_apply, &held);
        assert_eq!(merge.merged, account);
        assert!(merge.apply.is_empty());
    }

    #[test]
    fn tie_keeps_accounts_value() {
        let account = entries(&[("skin", "'aero'", Some(1_000))]);
        let device = entries(&[("skin", "'gnome'", Some(1_000))]);
        let held = current(&[("skin", "'gnome'")]);
        let merge = merge(&account, &device, &held);
        assert_eq!(merge.merged, account);
        assert_eq!(applied(&merge), [("skin", "'aero'")]);
    }

    #[test]
    fn same_value_newer_time_quiet() {
        let account = entries(&[("skin", "'aero'", Some(1_000))]);
        let device = entries(&[("skin", "'aero'", Some(9_000))]);
        let held = current(&[("skin", "'aero'")]);
        let merge = merge(&account, &device, &held);
        assert_eq!(merge.merged, account);
        assert!(merge.apply.is_empty());
    }

    #[test]
    fn unstamped_merge_prefers_account() {
        let account = entries(&[("skin", "'aero'", None), ("accent", "'red'", None)]);
        let device = entries(&[
            ("skin", "'gnome'", None),
            ("accent", "'red'", None),
            ("text-scale", "1.5", None),
        ]);
        let held = current(&[
            ("skin", "'gnome'"),
            ("accent", "'red'"),
            ("text-scale", "1.5"),
        ]);
        let merge = merge(&account, &device, &held);
        assert_eq!(merge.merged["skin"], account["skin"]);
        assert_eq!(merge.merged["text-scale"], device["text-scale"], "added");
        assert_eq!(applied(&merge), [("skin", "'aero'")]);
    }

    #[test]
    fn timed_value_beats_untimed() {
        let device = entries(&[("skin", "'gnome'", Some(2_000))]);
        let held = current(&[("skin", "'gnome'")]);
        let old_account = entries(&[("skin", "'aero'", None)]);
        assert_eq!(merge(&old_account, &device, &held).merged, device);

        let unstamped = entries(&[("skin", "'gnome'", None)]);
        let account = entries(&[("skin", "'aero'", Some(1))]);
        let merge = merge(&account, &unstamped, &held);
        assert_eq!(merge.merged, account, "any time beats none");
        assert_eq!(applied(&merge), [("skin", "'aero'")]);
    }

    #[test]
    fn empty_account_takes_device_keys() {
        let device = entries(&[("skin", "'gnome'", Some(2_000)), ("accent", "'red'", None)]);
        let held = current(&[("skin", "'gnome'"), ("accent", "'red'")]);
        let merge = merge(&Entries::new(), &device, &held);
        assert_eq!(merge.merged, device);
        assert!(merge.apply.is_empty());
        let nothing = merge_of_nothing();
        assert!(nothing.merged.is_empty() && nothing.apply.is_empty());
    }

    // A fast clock stamped "aero" in the future. Another device clamped and returned it. This
    // device takes the account's time and a later change elsewhere can win.
    #[test]
    fn same_value_takes_account_time() {
        let account = entries(&[("skin", "'aero'", Some(1_000))]);
        let mine = entries(&[("skin", "'aero'", Some(600_000))]);
        let held = current(&[("skin", "'aero'")]);
        let (planned, _, _) = plan(&account, &mine, &held, &Holds::new(), 1_000);
        assert!(planned.apply.is_empty());
        assert_eq!(
            planned.restamp,
            vec![("skin".to_owned(), account["skin"].clone())]
        );

        let same = merge(&account, &account, &held);
        assert!(same.restamp.is_empty(), "no restamp");
    }

    #[test]
    fn later_local_stamp_wins() {
        let account = entries(&[("skin", "'aero'", Some(1_000))]);
        let mine = entries(&[("skin", "'aero'", Some(600_000))]);
        let held = current(&[("skin", "'aero'")]);
        let (planned, _, _) = plan(&account, &mine, &held, &Holds::new(), 700_000);
        assert!(planned.restamp.is_empty());

        let other = entries(&[("skin", "'gnome'", Some(300_000))]);
        let (planned, send, _) = plan(&other, &mine, &held, &Holds::new(), 700_000);
        assert!(planned.apply.is_empty() && send, "the later aero wins");
    }

    fn merge_of_nothing() -> Merge {
        merge(&Entries::new(), &Entries::new(), &BTreeMap::new())
    }

    #[test]
    fn pre_times_event_is_read() {
        let old = json!({"keys": {"skin": "'aero'", "accent": "'red'"}});
        let content: SettingsEventContent = serde_json::from_value(old).expect("an old event");
        assert_eq!(
            content.entries(),
            entries(&[("skin", "'aero'", None), ("accent", "'red'", None)])
        );
        let empty: SettingsEventContent = serde_json::from_value(json!({})).expect("no keys");
        assert!(empty.entries().is_empty());
    }

    #[test]
    fn older_breve_ignores_times() {
        #[derive(serde::Deserialize)]
        struct Older {
            #[serde(default)]
            keys: BTreeMap<String, String>,
        }
        let items = entries(&[
            ("skin", "'aero'", Some(1_700_000_000_123)),
            ("accent", "'red'", None),
        ]);
        let value = serde_json::to_value(SettingsEventContent::of(&items)).expect("json");
        assert_eq!(
            value,
            json!({
                "keys": {"skin": "'aero'", "accent": "'red'"},
                "times": {"skin": 1_700_000_000_123_u64},
            })
        );
        let older: Older = serde_json::from_value(value.clone()).expect("an older reader");
        assert_eq!(older.keys["skin"], "'aero'");
        let back: SettingsEventContent = serde_json::from_value(value).expect("this reader");
        assert_eq!(back.entries(), items);

        let untimed = serde_json::to_value(SettingsEventContent::of(&entries(&[(
            "skin", "'aero'", None,
        )])))
        .expect("json");
        assert!(untimed.get("times").is_none(), "no empty field");
    }

    #[test]
    fn replace_entries_leaves_newer_fields() {
        let mut content: SettingsEventContent = serde_json::from_value(json!({
            "keys": {"skin": "'aero'"},
            "order": {"skin": 3},
        }))
        .expect("a newer event");
        content.replace_entries(&entries(&[("skin", "'luna'", Some(5))]));
        let value = serde_json::to_value(&content).expect("json");
        assert_eq!(value["order"], json!({"skin": 3}));
        assert_eq!(value["keys"], json!({"skin": "'luna'"}));
    }

    #[test]
    fn device_keys_are_not_synced() {
        let all = entries(&[
            ("skin", "'aero'", Some(1)),
            ("font-family", "'Cantarell'", Some(1)),
            ("roster-width", "300", Some(1)),
            ("roster-fold", "'rail'", Some(1)),
            ("roster-on-right", "true", Some(1)),
            ("icon-strip-on-right", "true", Some(1)),
        ]);
        assert_eq!(synced_keys(all), entries(&[("skin", "'aero'", Some(1))]));
    }

    // A transferable key that no change stamps stays on its device: it would sync with no time.
    #[test]
    fn unstamped_key_does_not_sync() {
        for key in crate::settings::TRANSIENT_UI_KEYS {
            if crate::settings::transfer::transferable(key) {
                assert!(super::DEVICE_KEYS.contains(key), "{key}");
            }
        }
    }

    #[test]
    fn future_time_clamped_sent_back() {
        let now = 10_000_000;
        let ahead = now + 3 * 3_600_000;
        let account = entries(&[
            ("skin", "'aero'", Some(ahead)),
            ("accent", "'red'", Some(5_000)),
            ("text-scale", "1.5", None),
        ]);
        let held = clamped(&account, now);
        assert_eq!(
            held,
            entries(&[
                ("skin", "'aero'", Some(now)),
                ("accent", "'red'", Some(5_000)),
                ("text-scale", "1.5", None),
            ])
        );

        let (merge, send, _) = plan(&account, &Entries::new(), &current(&[]), &Holds::new(), now);
        assert!(send, "clamped time sent");
        assert_eq!(merge.merged["skin"].at, Some(now));

        let mine = entries(&[("skin", "'gnome'", Some(now + 60_000))]);
        let (merge, _, _) = plan(
            &held,
            &mine,
            &current(&[("skin", "'gnome'")]),
            &Holds::new(),
            now + 60_000,
        );
        assert_eq!(merge.merged["skin"], mine["skin"], "the later change wins");
    }

    #[test]
    fn small_skew_is_not_clamped() {
        let now = 10_000_000;
        let account = entries(&[("skin", "'aero'", Some(now + 2_000))]);
        assert_eq!(clamped(&account, now), account);
        let held = current(&[("skin", "'aero'")]);
        let (_, send, _) = plan(&account, &account, &held, &Holds::new(), now);
        assert!(!send);
    }

    #[test]
    fn past_times_send_nothing() {
        let account = entries(&[("skin", "'aero'", Some(1_000)), ("accent", "'red'", None)]);
        let held = current(&[("skin", "'aero'"), ("accent", "'red'")]);
        let (merge, send, _) = plan(&account, &account, &held, &Holds::new(), 9_000);
        assert!(!send);
        assert_eq!(merge.merged, account);
    }

    #[test]
    fn invalid_time_is_dropped() {
        let event = json!({
            "keys": {"skin": "'aero'", "accent": "'red'", "text-scale": "1.5", "ui-density": "'wide'"},
            "times": {"skin": 1_000, "accent": "soon", "text-scale": -5, "ui-density": 1.5, "other": 7},
        });
        let content: SettingsEventContent = serde_json::from_value(event).expect("the event reads");
        assert_eq!(
            content.entries(),
            entries(&[
                ("skin", "'aero'", Some(1_000)),
                ("accent", "'red'", None),
                ("text-scale", "1.5", None),
                ("ui-density", "'wide'", None),
            ])
        );
        for times in [json!("bad"), json!([1, 2]), json!(null), json!(3)] {
            let event = json!({"keys": {"skin": "'aero'"}, "times": times});
            let content: SettingsEventContent =
                serde_json::from_value(event).expect("a times that is no map reads");
            assert_eq!(content.entries(), entries(&[("skin", "'aero'", None)]));
        }
    }

    #[test]
    fn non_text_value_is_dropped() {
        let event = json!({
            "keys": {"skin": "'aero'", "accent": 7, "text-scale": null},
            "times": {"skin": 1_000, "accent": 2_000},
        });
        let content: SettingsEventContent = serde_json::from_value(event).expect("the event reads");
        assert_eq!(
            content.entries(),
            entries(&[("skin", "'aero'", Some(1_000))])
        );
        for keys in [json!("bad"), json!([1]), json!(null)] {
            let content: SettingsEventContent = serde_json::from_value(json!({ "keys": keys }))
                .expect("a keys that is no map reads");
            assert!(content.entries().is_empty());
        }
    }

    #[test]
    fn held_reset_kept_unsent() {
        let account = entries(&[("message-style", "'irc'", Some(1_000))]);
        let mine = entries(&[("message-style", "'warm'", Some(2_000))]);
        let here = current(&[("message-style", "'warm'")]);
        let holds: Holds = [("message-style".to_owned(), ("'warm'".to_owned(), 2_000))].into();
        let (merge, send, released) = plan(&account, &mine, &here, &holds, 2_000);
        assert!(merge.apply.is_empty(), "the reset came undone");
        assert!(!send, "default sent");
        assert_eq!(merge.merged, account);
        assert!(released.is_empty());

        let later = entries(&[("message-style", "'aero'", Some(3_000))]);
        let (merge, _, released) = plan(&later, &mine, &here, &holds, 3_000);
        assert_eq!(applied(&merge), vec![("message-style", "'aero'")]);
        assert_eq!(released, vec!["message-style".to_owned()]);
    }
}
