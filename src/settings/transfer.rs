//! Settings export and import as a JSON file, with the `GVariant` text of each key the user
//! changed. Only keys in [`TRANSFERABLE`] move between computers.

use gtk::gio;
use gtk::prelude::*;

const FORMAT: u32 = 1;

/// The application's look and behavior keys. Trust, privacy and device-state keys are
/// excluded and an imported file can't change them.
pub(crate) const TRANSFERABLE: &[&str] = &[
    "color-scheme",
    "text-scale",
    "line-width",
    "picture-size",
    "ui-density",
    "skin",
    "accent",
    "font-family",
    "emoji-font",
    "motion-enabled",
    "animate-avatars",
    "performance-mode",
    "message-style",
    "own-messages-on-right",
    "roster-identity-colour",
    "tab-position",
    "tab-tiny-after",
    "tab-grouping",
    "tab-room-pictures",
    "tab-filter",
    "single-window",
    "auto-scale-to-window",
    "roster-width",
    "roster-fold",
    "roster-layout",
    "roster-sort",
    "chat-navigation",
    "layout-preset",
    "home-surface",
    "land-on-home",
    "home-sort-waiting",
    "group-rooms-by-space",
    "spaces-reorder",
    "roster-on-right",
    "icon-strip-on-right",
    "member-list-sections",
    "mention-badge-when-muted",
    "show-room-names-in-links",
    "show-people-names-in-links",
    "image-autoload-enabled",
    "animation-autoplay",
    "animation-hover",
    "show-message-source",
    "send-on-enter",
    "spellcheck-enabled",
    "composer-wysiwyg",
    "restore-read-position",
    "follow-new-messages",
    "show-technical-events",
    "show-joins",
    "show-leaves",
    "show-invites",
    "show-bans",
    "show-profile-changes",
    "show-other-room-events",
    "fold-room-events",
    "room-events-count-as-unread",
    "notifications-enabled",
    "notification-pictures",
    "notification-room-name",
    "notification-space-name",
    "notification-sender-picture",
    "message-sound",
    "sent-sound",
    "mention-sound",
    "invite-sound",
    "call-notice",
    "call-sound",
    "failure-sound",
    "close-action",
    "reopen-rooms",
    "gif-provider",
    "search-provider",
    "image-provider",
    "viewer-details",
    "video-volume",
];

pub(crate) fn transferable(key: &str) -> bool {
    TRANSFERABLE.contains(&key)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ImportError {
    NotSettings,
    NoSchema,
}

fn settings() -> Option<gio::Settings> {
    super::SETTINGS.with(|s| s.inner.clone())
}

type Keys = std::collections::BTreeMap<String, String>;

/// A transferable key as the store holds it.
#[derive(Debug)]
pub(super) struct Held {
    /// The `GVariant` text of the value, the default included.
    pub(super) text: String,
    /// False for a key never set, which holds its default.
    pub(super) user_set: bool,
}

pub(super) fn text_of(settings: &gio::Settings, key: &str) -> String {
    settings.value(key).print(true).to_string()
}

/// Every transferable key of `settings`.
pub(super) fn held_of(
    settings: &gio::Settings,
) -> Option<std::collections::BTreeMap<String, Held>> {
    let schema = settings.settings_schema()?;
    Some(
        schema
            .list_keys()
            .iter()
            .map(glib::GString::as_str)
            .filter(|key| transferable(key))
            .map(|key| {
                let held = Held {
                    text: text_of(settings, key),
                    user_set: settings.user_value(key).is_some(),
                };
                (key.to_owned(), held)
            })
            .collect(),
    )
}

/// Each transferable key the user changed, which is what a settings file holds.
pub(crate) fn export_keys() -> Option<Keys> {
    let held = held_of(&settings()?)?;
    Some(
        held.into_iter()
            .filter(|(_, held)| held.user_set)
            .map(|(key, held)| (key, held.text))
            .collect(),
    )
}

pub(crate) fn export() -> Option<String> {
    let keys = export_keys()?;
    let file = serde_json::json!({"breve-settings": FORMAT, "keys": keys});
    serde_json::to_string_pretty(&file).ok()
}

fn read_file(text: &str) -> Result<Vec<(String, String)>, ImportError> {
    let file: serde_json::Value =
        serde_json::from_str(text).map_err(|_| ImportError::NotSettings)?;
    if file
        .get("breve-settings")
        .and_then(serde_json::Value::as_u64)
        != Some(u64::from(FORMAT))
    {
        return Err(ImportError::NotSettings);
    }
    let keys = file
        .get("keys")
        .and_then(serde_json::Value::as_object)
        .ok_or(ImportError::NotSettings)?;
    Ok(keys
        .iter()
        .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
        .filter(|(key, _)| transferable(key))
        .collect())
}

/// Skips a key this build doesn't know and a value of the wrong type or out of range.
/// Returns the number of keys that changed.
pub(crate) fn import(text: &str) -> Result<usize, ImportError> {
    import_keys(read_file(text)?)
}

/// `None` if the key isn't transferable, this build doesn't have it, or the value has the
/// wrong type or is out of range.
pub(super) fn parsed(settings: &gio::Settings, key: &str, text: &str) -> Option<glib::Variant> {
    let schema = settings.settings_schema()?;
    if !transferable(key) || !schema.has_key(key) {
        return None;
    }
    let schema_key = schema.key(key);
    let value = glib::Variant::parse(Some(&schema_key.value_type()), text).ok()?;
    schema_key.range_check(&value).then_some(value)
}

/// Writes `entries` (key and `GVariant` text) like [`import`]. Skips a key that isn't transferable.
pub(crate) fn import_keys(
    entries: impl IntoIterator<Item = (String, String)>,
) -> Result<usize, ImportError> {
    let settings = settings().ok_or(ImportError::NoSchema)?;
    settings.settings_schema().ok_or(ImportError::NoSchema)?;
    let mut changed = 0;
    for (key, text) in entries {
        let Some(value) = parsed(&settings, &key, &text) else {
            continue;
        };
        if settings.value(&key) != value {
            super::SETTINGS.with(|s| s.write(&key, &value));
            changed += 1;
        }
    }
    Ok(changed)
}

/// In-memory settings over the build's compiled schema. `None` where the build has none, which
/// fails the test under `BREVE_REQUIRE_GTK=1`.
#[cfg(test)]
pub(super) fn schema_settings() -> Option<gio::Settings> {
    let tree = concat!(env!("CARGO_MANIFEST_DIR"), "/_build/data");
    let lookup = |dir: &str| {
        gio::SettingsSchemaSource::from_directory(dir, None, false)
            .ok()?
            .lookup(crate::config::APP_ID, false)
    };
    let found = Some(crate::config::GSCHEMA_DIR)
        .filter(|dir| !dir.is_empty())
        .and_then(lookup)
        .or_else(|| lookup(tree));
    let schema = crate::test_support::required_or_none(found, "compiled schema")?;
    let backend = gio::memory_settings_backend_new();
    Some(gio::Settings::new_full(&schema, Some(&backend), None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_look_behavior_keys_transfer() {
        assert!(transferable("message-style"));
        assert!(transferable("single-window"), "window in name");
        for key in [
            "dehydrated-device-user",
            "last-homeserver",
            "window-width",
            "gif-consents",
            "widget-hosts-allowed",
            "room-bot-ban",
            "strip-image-metadata",
            "url-preview-encrypted",
            "notification-show-content",
            "account-groups",
            "room-background",
            "last-run-version",
            "open-at-login",
            "onboarding-tour-seen",
            // An imported settings file must not be able to redirect network traffic.
            "proxy-mode",
            "proxy-address",
        ] {
            assert!(!transferable(key), "{key}");
        }
    }

    #[test]
    fn truncated_settings_file_refused_whole() {
        let file = format!(
            r#"{{"breve-settings": {FORMAT}, "keys": {{"message-style": "'irc'", "ui-density": "'compact'"}}}}"#
        );
        assert_eq!(read_file(&file).map(|keys| keys.len()), Ok(2));
        for end in (0..file.len()).filter(|end| file.is_char_boundary(*end)) {
            assert_eq!(
                read_file(&file[..end]),
                Err(ImportError::NotSettings),
                "{end}"
            );
        }
    }

    #[test]
    fn each_transferable_key_in_schema() {
        let schema = include_str!("../../data/io.github.ceearrbee.Breve.gschema.xml");
        for key in TRANSFERABLE {
            assert!(schema.contains(&format!("<key name=\"{key}\"")), "{key}");
        }
    }

    #[test]
    fn file_holds_only_changed_keys() {
        skip_without_gtk!();
        let Some(settings) = schema_settings() else {
            return;
        };
        let held = held_of(&settings).expect("keys");
        assert!(TRANSFERABLE.iter().all(|key| held.contains_key(*key)));
        assert!(!held.contains_key("last-homeserver"));
        assert!(held.values().all(|held| !held.user_set), "a new store");

        settings
            .set_string("message-style", "irc")
            .expect("a write");
        let held = held_of(&settings).expect("keys");
        assert!(held["message-style"].user_set);
        assert_eq!(held["message-style"].text, "'irc'");

        settings.reset("message-style");
        let held = held_of(&settings).expect("keys");
        assert!(!held["message-style"].user_set, "reset key not exported");
        assert_eq!(held["message-style"].text, "'warm'", "it holds its default");
    }

    #[test]
    fn wrong_type_or_range_fails() {
        skip_without_gtk!();
        let Some(settings) = schema_settings() else {
            return;
        };
        assert!(parsed(&settings, "message-style", "'irc'").is_some());
        assert!(parsed(&settings, "message-style", "'nope'").is_none());
        assert!(parsed(&settings, "message-style", "3").is_none());
        assert!(parsed(&settings, "last-homeserver", "'x'").is_none());
        assert!(parsed(&settings, "no-such-key", "'x'").is_none());
    }

    #[test]
    fn only_current_format_imports() {
        let file = r#"{"breve-settings": 1, "keys": {"message-style": "'warm'", "last-homeserver": "'x'", "odd": 3}}"#;
        let entries = read_file(file).expect("a settings file");
        assert_eq!(entries, [("message-style".to_owned(), "'warm'".to_owned())]);
        assert_eq!(read_file("{}"), Err(ImportError::NotSettings));
        assert_eq!(
            read_file(r#"{"breve-settings": 9, "keys": {}}"#),
            Err(ImportError::NotSettings)
        );
        assert_eq!(read_file("not json"), Err(ImportError::NotSettings));
    }
}
