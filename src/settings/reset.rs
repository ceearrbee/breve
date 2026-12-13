//! Reset to Defaults returns each look and behavior key that Export Settings moves, except the
//! three providers, to its default. Privacy, account, consent, network and room keys stay.

use gtk::gio;
use gtk::prelude::*;

// Keys that reset but don't transfer: a file from another user must not set them.
const ALSO_RESET: &[&str] = &["keyboard-shortcuts"];

// Keys that transfer but don't reset. Each picks which web service gets a query, which is a
// privacy choice that a look reset must not undo.
const KEPT_ON_RESET: &[&str] = &["gif-provider", "search-provider", "image-provider"];

pub(crate) fn resets(key: &str) -> bool {
    (super::transfer::transferable(key) && !KEPT_ON_RESET.contains(&key))
        || ALSO_RESET.contains(&key)
}

/// Who a Reset to Defaults reaches while Sync Settings is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reach {
    /// The defaults hold here, and the account and the other devices keep their values.
    ThisDevice,
    /// Each default is stamped now, and Sync Settings sends it to every device.
    AllDevices,
}

/// Returns the number of keys changed, `0` without the schema.
pub(crate) fn reset_to_defaults(reach: Reach) -> usize {
    super::SETTINGS.with(|settings| reset_with(settings, reach, super::stamps::now_ms()))
}

fn reset_with(settings: &super::backend::Settings, reach: Reach, now: u64) -> usize {
    let Some(inner) = &settings.inner else {
        return 0;
    };
    let keys = reset_in(inner);
    match reach {
        Reach::ThisDevice => super::held::hold(settings, &keys, now),
        // A key held here is at its default already and no change signal dates it.
        Reach::AllDevices => {
            let held: Vec<String> = super::held::read(settings).into_keys().collect();
            super::held::release_in(settings, &held);
            super::stamps::redate(settings, &held, now);
        }
    }
    keys.len()
}

fn reset_in(settings: &gio::Settings) -> Vec<String> {
    let Some(schema) = settings.settings_schema() else {
        return Vec::new();
    };
    let mut reset = Vec::new();
    for key in schema.list_keys() {
        let key = key.as_str();
        if resets(key) && settings.user_value(key).is_some() {
            settings.reset(key);
            reset.push(key.to_owned());
        }
    }
    reset
}

#[cfg(test)]
mod tests {
    use super::{reset_in, reset_with, resets, Reach, ALSO_RESET, KEPT_ON_RESET};
    use crate::settings::backend::Settings;
    use crate::settings::stamps::{local_at, record, Entry};
    use gtk::prelude::*;

    #[test]
    fn look_behavior_reset_skips_rest() {
        for key in [
            "message-style",
            "roster-layout",
            "keyboard-shortcuts",
            "room-events-count-as-unread",
        ] {
            assert!(resets(key), "{key}");
        }
        for key in [
            "last-homeserver",
            "gif-consents",
            "room-skin",
            "directory-servers",
            "onboarding-tour-seen",
            "account-groups",
            "proxy-mode",
            "proxy-address",
            "window-width",
            "open-at-login",
            "sync-settings",
        ] {
            assert!(!resets(key), "{key}");
        }
    }

    #[test]
    fn reset_keeps_transferable_providers() {
        for key in KEPT_ON_RESET {
            assert!(!resets(key), "{key} resets");
            assert!(super::super::transfer::transferable(key), "{key}");
        }
        assert_eq!(KEPT_ON_RESET.len(), 3);
    }

    #[test]
    fn reset_stamps_defaults_spares_providers() {
        skip_without_gtk!();
        let Some(inner) = super::super::transfer::schema_settings() else {
            return;
        };
        let settings = Settings {
            inner: Some(inner.clone()),
        };
        let both = |at| [("message-style", at), ("gif-provider", at)];
        settings.write("message-style", &"irc".to_variant());
        settings.write("gif-provider", &"giphy".to_variant());
        record(&settings, &both(1_000));

        assert_eq!(reset_in(&inner).len(), 1);
        record(&settings, &both(2_000));

        let entries = local_at(&settings, 3_000).entries;
        let entry = |value: &str, at| Entry {
            value: value.to_owned(),
            at: Some(at),
        };
        assert_eq!(entries["message-style"], entry("'warm'", 2_000));
        assert_eq!(entries["gif-provider"], entry("'giphy'", 1_000));
        assert!(inner.user_value("gif-provider").is_some());
    }

    // The start-up steps for an earlier install leave the defaults alone after a reset. Sync
    // Settings then doesn't date them again.
    #[test]
    fn reset_layout_holds_across_restart() {
        skip_without_gtk!();
        let Some(inner) = super::super::transfer::schema_settings() else {
            return;
        };
        let settings = Settings {
            inner: Some(inner.clone()),
        };
        settings.write("onboarding-tour-seen", &true.to_variant());
        settings.keep_separate_windows();
        settings.keep_earlier_layout();
        assert_eq!(inner.string("layout-preset"), "plain", "the step ran once");
        assert!(!inner.boolean("single-window"));

        let keys = ["layout-preset", "home-surface", "single-window"];
        assert!(reset_in(&inner).len() >= keys.len());
        record(&settings, &keys.map(|key| (key, 1_000)));

        settings.keep_separate_windows();
        settings.keep_earlier_layout();
        for key in keys {
            assert!(inner.user_value(key).is_none(), "{key} stays reset");
        }
        assert_eq!(inner.string("layout-preset"), "home");
        let entries = local_at(&settings, 9_000).entries;
        let entry = Entry {
            value: "'home'".to_owned(),
            at: Some(1_000),
        };
        assert_eq!(entries["layout-preset"], entry, "no new time");
    }

    #[test]
    fn each_kept_key_in_schema() {
        let schema = include_str!("../../data/io.github.ceearrbee.Breve.gschema.xml");
        for key in KEPT_ON_RESET {
            assert!(schema.contains(&format!("<key name=\"{key}\"")), "{key}");
        }
    }

    #[test]
    fn each_extra_key_in_schema() {
        let schema = include_str!("../../data/io.github.ceearrbee.Breve.gschema.xml");
        for key in ALSO_RESET {
            assert!(schema.contains(&format!("<key name=\"{key}\"")), "{key}");
        }
    }

    #[test]
    fn device_reset_records_held_keys() {
        skip_without_gtk!();
        let Some(inner) = super::super::transfer::schema_settings() else {
            return;
        };
        let settings = Settings {
            inner: Some(inner.clone()),
        };
        let held = || {
            crate::settings::held::Holds::from_variant(&inner.value("settings-sync-held"))
                .unwrap_or_default()
        };
        settings.write("message-style", &"irc".to_variant());
        assert_eq!(reset_with(&settings, Reach::AllDevices, 5_000), 1);
        assert!(held().is_empty());

        settings.write("message-style", &"irc".to_variant());
        settings.write("gif-provider", &"giphy".to_variant());
        assert_eq!(reset_with(&settings, Reach::ThisDevice, 6_000), 1);
        let holds = held();
        assert_eq!(holds.len(), 1);
        assert_eq!(holds["message-style"], ("'warm'".to_owned(), 6_000));
    }

    // A key held by an earlier reset is already at its default. All Devices still ends the
    // hold and dates the default, which the other devices take.
    #[test]
    fn all_devices_clears_held_keys() {
        skip_without_gtk!();
        let Some(inner) = super::super::transfer::schema_settings() else {
            return;
        };
        let settings = Settings {
            inner: Some(inner.clone()),
        };
        settings.write("message-style", &"irc".to_variant());
        reset_with(&settings, Reach::ThisDevice, 6_000);
        // What the change watcher of the app records for that reset.
        record(&settings, &[("message-style", 6_000)]);

        reset_with(&settings, Reach::AllDevices, 7_000);
        let holds = crate::settings::held::Holds::from_variant(&inner.value("settings-sync-held"))
            .unwrap_or_default();
        assert!(holds.is_empty(), "{holds:?}");
        let entries = local_at(&settings, 8_000).entries;
        assert_eq!(
            entries["message-style"],
            Entry {
                value: "'warm'".to_owned(),
                at: Some(7_000)
            }
        );
    }
}
