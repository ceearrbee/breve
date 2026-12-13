//! Wrapper over the app's `gio::Settings`, which aborts without a schema (as in a unit test), so
//! it probes for the schema first. A read then gives the default and a write does nothing.

use gtk::prelude::*;
use std::collections::HashMap;

mod activity;
mod appearance;
mod backend;
mod broadcast;
mod choice;
mod choices;
mod close;
pub(crate) mod held;
mod home_thread;
mod identity;
mod keys;
mod onboarding;
mod reset;
mod room_events;
mod room_look;
mod search;
mod session;
pub(crate) mod stamps;
pub(crate) mod transfer;

pub(crate) use activity::*;
pub(crate) use appearance::*;
use backend::Settings;
pub(crate) use broadcast::*;
pub(crate) use choice::{row_of, value_at, StoredChoice};
pub(crate) use choices::*;
pub(crate) use close::*;
pub(crate) use home_thread::mark_home_thread;
pub(crate) use identity::*;
pub(crate) use keys::*;
pub(crate) use onboarding::*;
pub(crate) use reset::{reset_to_defaults, Reach};
pub(crate) use room_events::*;
pub(crate) use room_look::*;
pub(crate) use search::*;
pub(crate) use session::*;

thread_local! {
    static SETTINGS: Settings = Settings::load();
    // Read-through cache for boolean keys, which a row reads on each bind. Kept outside `SETTINGS`
    // so the backend `changed` handler clears it without re-entry.
    static BOOL_CACHE: std::cell::RefCell<HashMap<&'static str, bool>> =
        std::cell::RefCell::default();
    // Same for choice keys a row reads on each bind, such as `message-style`. Holds the value's
    // index in `StoredChoice::ALL`.
    static CHOICE_CACHE: std::cell::RefCell<HashMap<&'static str, u32>> =
        std::cell::RefCell::default();
}

pub(super) fn cached_bool(key: &str) -> Option<bool> {
    BOOL_CACHE.with(|cache| cache.borrow().get(key).copied())
}

pub(super) fn cache_bool(key: &'static str, value: bool) {
    BOOL_CACHE.with(|cache| {
        cache.borrow_mut().insert(key, value);
    });
}

pub(super) fn cached_choice<C: StoredChoice>(key: &str) -> Option<C> {
    CHOICE_CACHE
        .with(|cache| cache.borrow().get(key).copied())
        .and_then(C::at)
}

pub(super) fn cache_choice<C: StoredChoice>(key: &'static str, value: C) {
    CHOICE_CACHE.with(|cache| {
        cache.borrow_mut().insert(key, value.index());
    });
}

/// Clears every key, as a theme change can change a themed key's value with no write to it.
pub(crate) fn forget_cached_choices() {
    CHOICE_CACHE.with(|cache| cache.borrow_mut().clear());
}

/// Clears both caches, as a theme change moves the default of a themed flag and of a choice.
pub(crate) fn forget_themed_values() {
    forget_cached_choices();
    BOOL_CACHE.with(|cache| cache.borrow_mut().clear());
}

pub(super) fn invalidate_bool(key: &str) {
    BOOL_CACHE.with(|cache| {
        cache.borrow_mut().remove(key);
    });
}

/// Two-way bind of `window`'s size and maximized state. No-op without the schema.
pub(crate) fn bind_window_state<W: IsA<gtk::Window> + IsA<glib::Object>>(window: &W) {
    SETTINGS.with(|s| s.bind_window_state(window));
}

/// Same for a standalone chat window, with its own keys. Wayland doesn't let a client set the
/// position and only the size is saved.
pub(crate) fn bind_chat_window_state<W: IsA<gtk::Window> + IsA<glib::Object>>(window: &W) {
    SETTINGS.with(|s| s.bind_chat_window_state(window));
}

/// Whether an install keeps the separate windows that were the default before the single window
/// with tabs. An answered welcome card marks an earlier install. `stored` is true for a user
/// choice: a stored value, or a stamp that a Reset to Defaults leaves behind.
pub(super) fn retains_old_default(stored: bool, welcomed: bool) -> bool {
    !stored && welcomed
}

pub(crate) fn roster_layout() -> RosterLayout {
    SETTINGS.with(Settings::roster_layout)
}

pub(crate) fn set_roster_layout(value: RosterLayout) {
    SETTINGS.with(|s| s.set_roster_layout(value));
}

pub(crate) fn roster_sort() -> crate::models::SortMode {
    let value = ROSTER_SORT.get();
    crate::models::SortMode::from_key(&value)
}

pub(crate) fn set_roster_sort(mode: crate::models::SortMode) {
    ROSTER_SORT.set(mode.as_key());
}

pub(crate) fn chat_navigation() -> ChatNavigation {
    SETTINGS.with(Settings::chat_navigation)
}

pub(crate) fn set_chat_navigation(value: ChatNavigation) {
    SETTINGS.with(|s| s.set_chat_navigation(value));
}

/// When false, Ctrl+Enter sends and Enter inserts a newline.
pub(crate) fn send_on_enter() -> bool {
    SETTINGS
        .with(|s| s.user_bool(SEND_ON_ENTER.name))
        .unwrap_or(true)
}

pub(crate) fn single_window_enabled() -> bool {
    SINGLE_WINDOW.get()
}

/// Buddy-list collapse stage. With no stored stage it comes from the two older switches, which
/// express only three of the four stages, and is then written once.
pub(crate) fn roster_collapse() -> crate::domain::layout::Collapse {
    let name = ROSTER_COLLAPSE.get();
    if let Some(collapse) = crate::domain::layout::Collapse::of_name(&name) {
        return collapse;
    }
    let collapse =
        crate::domain::layout::collapse_of_settings(SIDEBAR_COLLAPSED.get(), ROSTER_HIDDEN.get());
    set_roster_collapse(collapse);
    collapse
}

pub(crate) fn set_roster_collapse(collapse: crate::domain::layout::Collapse) {
    ROSTER_COLLAPSE.set(collapse.name());
}

pub(crate) fn layout_preset() -> crate::domain::layout::Preset {
    let value = LAYOUT_PRESET.get();
    crate::domain::layout::Preset::from_key(&value)
}

pub(crate) fn set_layout_preset(preset: crate::domain::layout::Preset) {
    LAYOUT_PRESET.set(preset.as_key());
}

pub(crate) fn layout_toggles() -> crate::domain::layout::Toggles {
    crate::domain::layout::Toggles {
        home_surface: HOME_SURFACE.get(),
        land_on_home: LAND_ON_HOME.get(),
        group_by_space: GROUP_ROOMS_BY_SPACE.get(),
        spaces_reorder: SPACES_REORDER.get(),
        tab_filter: TAB_FILTER.get(),
        auto_scale: AUTO_SCALE_TO_WINDOW.get(),
    }
}

/// An absent or unknown value is the default.
pub(crate) fn catch_up_sort() -> crate::home::sort::HomeSort {
    crate::home::sort::from_key(&HOME_SORT_WAITING.get())
}

pub(crate) fn set_catch_up_sort(value: crate::home::sort::HomeSort) {
    HOME_SORT_WAITING.set(value.as_key());
}

pub(crate) fn set_layout_toggles(toggles: crate::domain::layout::Toggles) {
    HOME_SURFACE.set(toggles.home_surface);
    LAND_ON_HOME.set(toggles.land_on_home);
    GROUP_ROOMS_BY_SPACE.set(toggles.group_by_space);
    SPACES_REORDER.set(toggles.spaces_reorder);
    TAB_FILTER.set(toggles.tab_filter);
    AUTO_SCALE_TO_WINDOW.set(toggles.auto_scale);
    apply_group_by_space(toggles.group_by_space);
}

// "Group rooms by space" selects the spaces-tree layout and also sets `roster-layout`. A preset
// and the switch both use this path. It remembers the layout from before the tree and switching
// off restores the user's earlier list.
fn apply_group_by_space(enabled: bool) {
    let Some(change) = crate::domain::layout::layout_for_group_toggle(
        enabled,
        roster_layout(),
        roster_layout_before_tree(),
    ) else {
        return;
    };
    if let Some(remember) = change.remember {
        SETTINGS.with(|s| s.set_choice(ROSTER_LAYOUT_BEFORE_TREE.name, remember));
    }
    set_roster_layout(change.layout);
}

fn roster_layout_before_tree() -> Option<RosterLayout> {
    RosterLayout::parse(&ROSTER_LAYOUT_BEFORE_TREE.get())
}

/// Runs `callback` once per burst of changes to `keys`, on the next idle; `None` without the
/// schema. A destroyed widget must call [`disconnect`]: the process-wide `gio::Settings`
/// outlives it. `what` names the listener in the log and never holds message content.
pub(crate) fn connect_changed(
    what: &'static str,
    keys: &'static [&'static str],
    callback: impl Fn(&[&'static str]) + 'static,
) -> Option<glib::SignalHandlerId> {
    SETTINGS.with(|s| s.connect_changed_keys(what, keys, callback))
}

pub(crate) fn disconnect(id: glib::SignalHandlerId) {
    SETTINGS.with(|s| s.disconnect(id));
}

#[cfg(test)]
mod tests {
    #[test]
    fn burst_after_disconnect_quiet() {
        const KEYS: &[&str] = &[super::SHOW_JOINS.name];
        if !crate::test_support::use_build_schema() {
            return;
        }
        let _dirs = crate::test_support::isolate_user_dirs();
        skip_without_gtk!();
        let ran = std::rc::Rc::new(std::cell::Cell::new(false));
        let seen = ran.clone();
        let id = super::connect_changed("test", KEYS, move |_| seen.set(true))
            .expect("the schema is there");
        super::SHOW_JOINS.set(!super::SHOW_JOINS.get());
        super::disconnect(id);
        crate::test_support::pump();
        assert!(!ran.get());
    }

    use super::{
        burst_label, chat_updates, roster_updates, split_updates, watched_key, ChatUpdates,
        RosterUpdates, ACCOUNT_BESIDE_NAME, CHAT_VIEW_KEYS, COLLAPSE_ROOM_EVENTS, COMPOSER_WYSIWYG,
        LAYOUT_KEYS, LINE_WIDTH, MESSAGE_STYLE, OWN_MESSAGES_ON_RIGHT, ROOM_KEYS, ROOM_TECH,
        ROSTER_COLLAPSE, ROSTER_METRICS_KEYS, SHOW_JOINS, SHOW_TECHNICAL_EVENTS, SIDEBAR_COLLAPSED,
        SKIN, SPELLCHECK_ENABLED, WINDOW_WIDTH,
    };

    fn wakes(keys: &[&'static str], key: &str) -> bool {
        watched_key(keys, key).is_some()
    }

    #[test]
    fn transient_keys_wake_nobody() {
        for key in [SIDEBAR_COLLAPSED.name, ROSTER_COLLAPSE.name, WINDOW_WIDTH] {
            assert!(!wakes(&[key], key), "{key}");
        }
        assert!(wakes(&["message-style"], "message-style"));
        assert!(wakes(&["ui-density"], "ui-density"));
    }

    #[test]
    fn watched_key_returns_static_form() {
        assert_eq!(
            watched_key(CHAT_VIEW_KEYS, "message-style"),
            Some("message-style")
        );
        assert_eq!(watched_key(CHAT_VIEW_KEYS, "home-surface"), None);
        assert_eq!(watched_key(CHAT_VIEW_KEYS, SIDEBAR_COLLAPSED.name), None);
        assert_eq!(watched_key(CHAT_VIEW_KEYS, WINDOW_WIDTH), None);
    }

    #[test]
    fn burst_label_names_listener_keys() {
        assert_eq!(
            burst_label("chat-view", &["message-style", "skin"]),
            "settings chat-view [message-style, skin]"
        );
        assert_eq!(burst_label("skin", &["skin"]), "settings skin [skin]");
        assert_eq!(burst_label("skin", &[]), "settings skin []");
    }

    #[test]
    fn composer_key_never_rebuilds_rows() {
        let spell = chat_updates(&[SPELLCHECK_ENABLED.name]);
        assert!(spell.spellcheck);
        assert!(!spell.rows);
        assert!(!spell.filter);
        assert!(!spell.wysiwyg);

        let wysiwyg = chat_updates(&[COMPOSER_WYSIWYG.name]);
        assert!(wysiwyg.wysiwyg);
        assert!(!wysiwyg.rows);
    }

    #[test]
    fn row_keys_rebuild_only_rows() {
        for key in [
            MESSAGE_STYLE,
            OWN_MESSAGES_ON_RIGHT.name,
            LINE_WIDTH,
            ACCOUNT_BESIDE_NAME.name,
        ] {
            let updates = chat_updates(&[key]);
            assert!(updates.rows, "{key} builds the rows again");
            assert!(!updates.filter, "{key} leaves the filter alone");
            assert!(!updates.spellcheck);
            assert!(!updates.wysiwyg);
        }
    }

    #[test]
    fn technical_key_reruns_filter() {
        for key in [
            SHOW_TECHNICAL_EVENTS.name,
            ROOM_TECH,
            COLLAPSE_ROOM_EVENTS.name,
        ] {
            let updates = chat_updates(&[key]);
            assert!(updates.filter, "{key} re-runs the filter");
            assert!(!updates.rows, "{key} does not rebuild the rows");
        }
    }

    #[test]
    fn room_event_choice_reruns_filter() {
        for key in ROOM_KEYS.into_iter().chain([SHOW_JOINS.name]) {
            let updates = chat_updates(&[key]);
            assert!(updates.filter, "{key} re-runs the filter");
            assert!(!updates.rows, "{key} does not rebuild the rows");
            assert!(wakes(CHAT_VIEW_KEYS, key), "{key} wakes an open timeline");
        }
    }

    #[test]
    fn skin_asks_nothing_of_conversation() {
        // No row reads the skin while it is built.
        assert_eq!(chat_updates(&[SKIN.name]), ChatUpdates::default());
    }

    #[test]
    fn burst_answers_each_key() {
        let updates = chat_updates(&[
            MESSAGE_STYLE,
            SPELLCHECK_ENABLED.name,
            SHOW_TECHNICAL_EVENTS.name,
        ]);
        assert!(updates.rows);
        assert!(updates.spellcheck);
        assert!(updates.filter);
        assert!(!updates.wysiwyg);
        assert_eq!(chat_updates(&["home-surface"]), ChatUpdates::default());
        assert_eq!(chat_updates(&[]), ChatUpdates::default());
    }

    #[test]
    fn off_screen_defers_costly_answers() {
        let both = chat_updates(&["message-style", "show-technical-events"]);
        let (now, later) = split_updates(both, true);
        assert_eq!(now, both);
        assert!(!later.any());
        let (now, later) = split_updates(both, false);
        assert!(!now.any());
        assert!(later.rows);
        assert!(later.filter);
    }

    #[test]
    fn composer_answer_never_waits() {
        // Composer answers are cheap, and a deferred state can drift.
        let spell = chat_updates(&["spellcheck-enabled"]);
        let (now, later) = split_updates(spell, false);
        assert!(now.spellcheck);
        assert!(!later.any());
    }

    #[test]
    fn second_change_has_both_answers() {
        let rows = chat_updates(&["message-style"]);
        let filter = chat_updates(&["fold-room-events"]);
        let held = split_updates(rows, false)
            .1
            .merged(split_updates(filter, false).1);
        assert!(held.rows, "style change held");
        assert!(held.filter, "filter change held");
    }

    #[test]
    fn jump_takes_only_filter_answer() {
        let held = split_updates(chat_updates(&["message-style", "fold-room-events"]), false).1;
        let (filter, rest) = held.take_filter();
        assert!(filter);
        assert!(!rest.filter, "filter ran");
        assert!(rest.rows, "the rows still wait");
        let (filter, rest) = rest.take_filter();
        assert!(!filter, "no filter answer");
        assert!(rest.rows);
    }

    #[test]
    fn roster_answers_three_layout_keys() {
        assert!(roster_updates(&["home-surface"]).home_visibility);
        assert!(roster_updates(&["chat-navigation"]).chat_nav);
        assert!(roster_updates(&["roster-layout"]).layout);

        for key in [
            "group-rooms-by-space",
            "spaces-reorder",
            "tab-filter",
            "auto-scale-to-window",
            "land-on-home",
            // The preset writes the keys it resolves to, in the same burst.
            "layout-preset",
        ] {
            assert_eq!(
                roster_updates(&[key]),
                RosterUpdates::default(),
                "{key} asks the roster for nothing"
            );
        }
    }

    #[test]
    fn whole_preset_answers_all_three() {
        let preset = [
            "layout-preset",
            "home-surface",
            "chat-navigation",
            "roster-layout",
            "tab-filter",
        ];
        let updates = roster_updates(&preset);
        assert!(updates.home_visibility);
        assert!(updates.chat_nav);
        assert!(updates.layout);
    }

    #[test]
    fn listeners_wake_for_own_keys() {
        assert!(!wakes(CHAT_VIEW_KEYS, "home-surface"));
        assert!(!wakes(CHAT_VIEW_KEYS, "roster-layout"));
        assert!(!wakes(CHAT_VIEW_KEYS, "layout-preset"));
        assert!(wakes(CHAT_VIEW_KEYS, "message-style"));
        assert!(wakes(CHAT_VIEW_KEYS, "room-show-joins"));
        assert!(!wakes(ROSTER_METRICS_KEYS, "roster-layout"));
        assert!(wakes(LAYOUT_KEYS, "home-surface"));
        assert!(wakes(LAYOUT_KEYS, "roster-layout"));
        assert!(!wakes(LAYOUT_KEYS, "message-style"));
    }

    #[test]
    fn earlier_install_retains_old_default() {
        use super::retains_old_default;

        assert!(retains_old_default(false, true));
        assert!(!retains_old_default(false, false));
        assert!(!retains_old_default(true, true));
        assert!(!retains_old_default(true, false));
    }

    #[test]
    fn media_keys_wake_no_listener() {
        assert!(!wakes(CHAT_VIEW_KEYS, super::keys::ANIMATION_HOVER.name));
        assert!(!wakes(LAYOUT_KEYS, super::keys::ANIMATION_HOVER.name));
        assert!(!wakes(
            CHAT_VIEW_KEYS,
            super::keys::IMAGE_REACTIONS_ENABLED.name
        ));
        assert!(!wakes(CHAT_VIEW_KEYS, super::keys::ANIMATION_AUTOPLAY.name));
        assert!(!wakes(
            LAYOUT_KEYS,
            super::keys::IMAGE_REACTIONS_ENABLED.name
        ));
        assert!(!wakes(LAYOUT_KEYS, super::keys::ANIMATION_AUTOPLAY.name));
    }

    #[test]
    fn transient_keys_suppressed_when_listed() {
        assert!(!wakes(&[SIDEBAR_COLLAPSED.name], SIDEBAR_COLLAPSED.name));
        assert!(!wakes(&[WINDOW_WIDTH], WINDOW_WIDTH));
    }
}

#[cfg(test)]
mod choice_cache_tests {
    use super::{cache_choice, cached_choice, forget_cached_choices, MessageStyle};

    #[test]
    fn theme_change_empties_both_caches() {
        use super::{cache_bool, cached_bool, forget_themed_values};

        cache_bool("roster-identity-colour", true);
        cache_choice("message-style", MessageStyle::Warm);
        forget_themed_values();
        assert_eq!(cached_bool("roster-identity-colour"), None);
        assert_eq!(cached_choice::<MessageStyle>("message-style"), None);
    }

    #[test]
    fn choice_cache_written_read_emptied() {
        const KEY: &str = "message-style";
        forget_cached_choices();
        assert_eq!(cached_choice::<MessageStyle>(KEY), None, "unread key");
        cache_choice(KEY, MessageStyle::Warm);
        assert_eq!(cached_choice(KEY), Some(MessageStyle::Warm));
        cache_choice(KEY, MessageStyle::Irc);
        assert_eq!(
            cached_choice(KEY),
            Some(MessageStyle::Irc),
            "write updates memo"
        );
        forget_cached_choices();
        assert_eq!(
            cached_choice::<MessageStyle>(KEY),
            None,
            "change forces re-read"
        );
    }
}

#[cfg(test)]
mod bool_cache_tests {
    use super::{cache_bool, cached_bool, invalidate_bool};

    #[test]
    fn bool_cache_written_read_invalidated() {
        const KEY: &str = "url-preview-enabled";
        invalidate_bool(KEY);
        assert_eq!(cached_bool(KEY), None, "unread key");
        cache_bool(KEY, true);
        assert_eq!(cached_bool(KEY), Some(true));
        cache_bool(KEY, false);
        assert_eq!(cached_bool(KEY), Some(false), "write updates memo");
        invalidate_bool(KEY);
        assert_eq!(cached_bool(KEY), None, "backend change forces re-read");
    }

    #[test]
    fn invalidating_one_key_keeps_others() {
        cache_bool("image-autoload-enabled", true);
        cache_bool("sent-sound-enabled", true);
        invalidate_bool("image-autoload-enabled");
        assert_eq!(cached_bool("image-autoload-enabled"), None);
        assert_eq!(cached_bool("sent-sound-enabled"), Some(true));
    }
}
