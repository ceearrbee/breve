//! Maps each settings key to the live listeners it wakes.
//! [`TRANSIENT_UI_KEYS`] overrides every list.

use super::keys::*;

/// Keys that change often and that no live listener reads. Changing one wakes nothing.
pub(crate) const TRANSIENT_UI_KEYS: &[&str] = &[
    WINDOW_WIDTH,
    WINDOW_HEIGHT,
    WINDOW_MAXIMIZED,
    CHAT_WINDOW_WIDTH,
    CHAT_WINDOW_HEIGHT,
    CHAT_WINDOW_MAXIMIZED,
    SIDEBAR_COLLAPSED.name,
    ROSTER_HIDDEN.name,
    // Dragging the divider writes it at each stage.
    ROSTER_COLLAPSE.name,
    ROSTER_WIDTH.name,
    // A tab writes these. Session start reads them once.
    OPEN_ROOMS,
    OPEN_ROOM_CURRENT.name,
    OPEN_LAYOUT.name,
];

/// The static form of `key` if a listener that watches `keys` wakes for it.
pub(super) fn watched_key(keys: &[&'static str], key: &str) -> Option<&'static str> {
    if TRANSIENT_UI_KEYS.contains(&key) {
        return None;
    }
    keys.iter().copied().find(|watched| *watched == key)
}

/// Log label for one burst. Holds the listener and settings keys, never message content.
pub(super) fn burst_label(what: &str, keys: &[&str]) -> String {
    format!("settings {what} [{}]", keys.join(", "))
}

/// Work one burst of keys asks of an open conversation. Each field is independent.
#[expect(clippy::struct_excessive_bools)] // five independent answers, not a state
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ChatUpdates {
    /// Whether to rebuild the rows. The factory reads the setting when it makes a row.
    pub(crate) rows: bool,
    pub(crate) filter: bool,
    pub(crate) spellcheck: bool,
    /// Repaint the composer text under the formatting switch.
    pub(crate) wysiwyg: bool,
    /// Render message colors again for a light, dark or contrast look.
    pub(crate) colors: bool,
}

impl ChatUpdates {
    /// ORs the answers. A new burst then doesn't lose those of the one before it.
    pub(crate) fn merged(self, other: Self) -> Self {
        Self {
            rows: self.rows || other.rows,
            filter: self.filter || other.filter,
            spellcheck: self.spellcheck || other.spellcheck,
            wysiwyg: self.wysiwyg || other.wysiwyg,
            colors: self.colors || other.colors,
        }
    }

    /// Returns the filter answer and the remaining answers.
    pub(crate) fn take_filter(self) -> (bool, Self) {
        (
            self.filter,
            Self {
                filter: false,
                ..self
            },
        )
    }

    pub(crate) fn any(self) -> bool {
        self.rows || self.filter || self.spellcheck || self.wysiwyg || self.colors
    }
}

/// Returns `(now, deferred)`. A hidden conversation defers the costly row rebuild, filter
/// and colors until the user looks at it.
pub(crate) fn split_updates(updates: ChatUpdates, mapped: bool) -> (ChatUpdates, ChatUpdates) {
    if mapped {
        return (updates, ChatUpdates::default());
    }
    let now = ChatUpdates {
        spellcheck: updates.spellcheck,
        wysiwyg: updates.wysiwyg,
        ..ChatUpdates::default()
    };
    let later = ChatUpdates {
        rows: updates.rows,
        filter: updates.filter,
        colors: updates.colors,
        ..ChatUpdates::default()
    };
    (now, later)
}

const ROW_KEYS: &[&str] = &[
    MESSAGE_STYLE,
    OWN_MESSAGES_ON_RIGHT.name,
    LINE_WIDTH,
    ACCOUNT_BESIDE_NAME.name,
];

const FILTER_KEYS: &[&str] = &[
    SHOW_TECHNICAL_EVENTS.name,
    ROOM_TECH,
    COLLAPSE_ROOM_EVENTS.name,
    SHOW_JOINS.name,
    SHOW_LEAVES.name,
    SHOW_INVITES.name,
    SHOW_BANS.name,
    SHOW_PROFILE_CHANGES.name,
    SHOW_OTHER_ROOM_EVENTS.name,
    ROOM_SHOW_JOINS,
    ROOM_SHOW_LEAVES,
    ROOM_SHOW_INVITES,
    ROOM_SHOW_BANS,
    ROOM_SHOW_PROFILE_CHANGES,
    ROOM_SHOW_OTHER_ROOM_EVENTS,
];

/// `SKIN.name` doesn't ask for `rows`: `apply_room_look` moves the skin class.
pub(crate) fn chat_updates(keys: &[&str]) -> ChatUpdates {
    let mut updates = ChatUpdates::default();
    for key in keys {
        updates.rows |= ROW_KEYS.contains(key);
        updates.filter |= FILTER_KEYS.contains(key);
        updates.spellcheck |= *key == SPELLCHECK_ENABLED.name;
        updates.wysiwyg |= *key == COMPOSER_WYSIWYG.name;
    }
    updates
}

const CHAT_EXTRA_KEYS: &[&str] = &[
    SPELLCHECK_ENABLED.name,
    COMPOSER_WYSIWYG.name,
    // The conversation part of a skin is styled under its skin class. The Appearance sample must
    // apply the class again.
    SKIN.name,
];

const CHAT_VIEW_LEN: usize = ROW_KEYS.len() + FILTER_KEYS.len() + CHAT_EXTRA_KEYS.len();
const CHAT_VIEW_ARRAY: [&str; CHAT_VIEW_LEN] = concat(&[ROW_KEYS, FILTER_KEYS, CHAT_EXTRA_KEYS]);

/// Keys an open timeline reacts to. A refresh of a `ChatView` re-runs its whole event filter.
pub(crate) const CHAT_VIEW_KEYS: &[&str] = &CHAT_VIEW_ARRAY;

// A wrong `N` fails the build.
const fn concat<const N: usize>(parts: &[&[&'static str]]) -> [&'static str; N] {
    let mut out = [""; N];
    let mut at = 0;
    let mut part = 0;
    while part < parts.len() {
        let mut i = 0;
        while i < parts[part].len() {
            out[at] = parts[part][i];
            at += 1;
            i += 1;
        }
        part += 1;
    }
    assert!(at == N, "key list length");
    out
}

/// Keys that change how a buddy-list row is built. The identity color applies at bind.
pub(crate) const ROSTER_METRICS_KEYS: &[&str] = &[ROSTER_IDENTITY_COLOUR];

/// What the buddy list does after one burst of keys. A layout preset writes twelve keys, and its
/// listener reads three of them.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RosterUpdates {
    /// Show or hide the Home launcher, and build or retire the Home page.
    pub(crate) home_visibility: bool,
    /// Reapply the roster-as-switcher class and the Open section.
    pub(crate) chat_nav: bool,
    pub(crate) layout: bool,
}

/// The preset key asks for nothing: the keys it resolves to are in the same burst.
pub(crate) fn roster_updates(keys: &[&str]) -> RosterUpdates {
    let mut updates = RosterUpdates::default();
    for key in keys {
        updates.home_visibility |= *key == HOME_SURFACE.name;
        updates.chat_nav |= *key == CHAT_NAVIGATION;
        updates.layout |= *key == ROSTER_LAYOUT;
    }
    updates
}

/// Fine-tune toggles, the preset they resolve to, and the two keys that move the
/// conversation list.
pub(crate) const LAYOUT_KEYS: &[&str] = &[
    HOME_SURFACE.name,
    LAND_ON_HOME.name,
    GROUP_ROOMS_BY_SPACE.name,
    SPACES_REORDER.name,
    TAB_FILTER.name,
    AUTO_SCALE_TO_WINDOW.name,
    LAYOUT_PRESET.name,
    ROSTER_LAYOUT,
    CHAT_NAVIGATION,
];

/// Order of the Home catch-up page. Home in a second window follows the first.
pub(crate) const HOME_SORT_KEYS: &[&str] = &[HOME_SORT_WAITING.name];

pub(crate) const CHAT_NAVIGATION_KEYS: &[&str] = &[CHAT_NAVIGATION];

pub(crate) const SIDE_KEYS: &[&str] = &[ROSTER_ON_RIGHT.name, ICON_STRIP_ON_RIGHT.name];

pub(crate) const TAB_FILTER_KEYS: &[&str] = &[TAB_FILTER.name];

pub(crate) const TAB_ROOM_AVATARS_KEYS: &[&str] = &[TAB_ROOM_AVATARS.name];

pub(crate) const TAB_DENSITY_KEYS: &[&str] = &[TAB_TINY_AFTER];

pub(crate) const TAB_POSITION_KEYS: &[&str] = &[TAB_POSITION];

pub(crate) const PERFORMANCE_KEYS: &[&str] = &[PERFORMANCE_MODE];

pub(crate) const MEMBER_SECTION_KEYS: &[&str] = &[MEMBER_LIST_SECTIONS.name];

/// Read by the member list and by each conversation.
pub(crate) const IDENTITY_KEYS: &[&str] = &[
    GROUP_ACCOUNTS_BY_NAME.name,
    ACCOUNT_GROUPS,
    ACCOUNTS_KEPT_APART,
];

/// Keys the tokio side keeps a shared flag for (the sync forwarder, uploads that strip
/// image metadata). GTK reads the sound cue settings when a cue plays.
pub(crate) const NOTIFICATION_KEYS: &[&str] = &[
    STRIP_IMAGE_METADATA.name,
    NOTIFICATIONS_ENABLED.name,
    NOTIFICATION_SHOW_CONTENT.name,
    NOTIFICATION_IMAGES.name,
    NOTIFICATION_ROOM_NAME.name,
    NOTIFICATION_SPACE_NAME.name,
    NOTIFICATION_SENDER_AVATAR.name,
    WINDOWS_TOAST_TEXT.name,
    CALL_NOTICE.name,
];

/// Each tab that follows the application's skin gets its skin class.
pub(crate) const SKIN_KEYS: &[&str] = &[SKIN.name];

pub(crate) const AVATAR_SIZE_KEYS: &[&str] = &[AVATAR_SIZE_KEY];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answered_keys_wake_conversation() {
        let answered = ROW_KEYS.iter().chain(FILTER_KEYS).chain(CHAT_EXTRA_KEYS);
        for key in answered {
            assert!(CHAT_VIEW_KEYS.contains(key), "{key} wakes an open timeline");
        }
        for key in [
            SKIN.name,
            SPELLCHECK_ENABLED.name,
            COMPOSER_WYSIWYG.name,
            ACCOUNT_BESIDE_NAME.name,
        ] {
            assert!(
                CHAT_VIEW_KEYS.contains(&key),
                "{key} wakes an open timeline"
            );
        }
        assert_eq!(
            CHAT_VIEW_KEYS.len(),
            ROW_KEYS.len() + FILTER_KEYS.len() + CHAT_EXTRA_KEYS.len()
        );
    }
}
