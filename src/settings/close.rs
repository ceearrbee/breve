//! Closing the buddy-list window can ask, run in the background or quit. The close dialog writes
//! the choice when the user opts out of being asked. The Notifications page can change it.

use gtk::prelude::ToVariant;

use super::keys::{CLOSE_ACTION, OPEN_AT_LOGIN};
use super::SETTINGS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CloseAction {
    Ask,
    Background,
    Quit,
}

impl CloseAction {
    pub(crate) const ALL: [CloseAction; 3] = [Self::Ask, Self::Background, Self::Quit];

    pub(crate) const fn as_key(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Background => "background",
            Self::Quit => "quit",
        }
    }

    /// An unknown value gives Ask, which loses nothing.
    pub(crate) fn from_key(value: &str) -> Self {
        match value {
            "background" => Self::Background,
            "quit" => Self::Quit,
            _ => Self::Ask,
        }
    }
}

/// A stored Background becomes Ask where a hidden window can't come back.
pub(crate) fn close_action() -> CloseAction {
    CloseAction::from_key(&CLOSE_ACTION.get()).where_window_returns(background_can_return())
}

impl CloseAction {
    pub(crate) fn where_window_returns(self, can_return: bool) -> Self {
        match self {
            Self::Background if !can_return => Self::Ask,
            action => action,
        }
    }
}

/// True if a hidden buddy list can come back through the tray icon or GNOME's background-apps
/// list. `WSLg` and a bare window manager have neither.
pub(crate) fn background_can_return() -> bool {
    can_return_from(
        crate::shell::tray::available(),
        std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref(),
        crate::support::wsl::is_wsl(),
    )
}

fn can_return_from(tray: bool, desktop: Option<&str>, wsl: bool) -> bool {
    let gnome = desktop.is_some_and(|names| {
        names
            .split(':')
            .any(|name| name.eq_ignore_ascii_case("GNOME"))
    });
    tray || (gnome && !wsl)
}

pub(crate) fn set_close_action(action: CloseAction) {
    CLOSE_ACTION.set(action.as_key());
}

/// Main's setting in every profile: all of them share one login entry.
pub(crate) fn open_at_login() -> bool {
    SETTINGS.with(|s| s.of_main().flag(OPEN_AT_LOGIN))
}

pub(crate) fn set_open_at_login(on: bool) {
    SETTINGS.with(|s| s.of_main().write(OPEN_AT_LOGIN.name, &on.to_variant()));
}

#[cfg(test)]
mod tests {
    use super::{can_return_from, CloseAction};

    #[test]
    fn tray_or_gnome_returns_window() {
        assert!(can_return_from(true, None, true));
        assert!(can_return_from(false, Some("ubuntu:GNOME"), false));
        assert!(can_return_from(false, Some("gnome"), false));
    }

    // `WSLg` can set a desktop name, but has no list of background apps.
    #[test]
    fn wsl_bare_wm_no_return() {
        assert!(!can_return_from(false, Some("GNOME"), true));
        assert!(!can_return_from(false, None, false));
        assert!(!can_return_from(false, Some("i3"), false));
        assert!(!can_return_from(false, Some(""), false));
    }

    #[test]
    fn background_becomes_ask_without_return() {
        let background = CloseAction::Background;
        assert_eq!(background.where_window_returns(false), CloseAction::Ask);
        assert_eq!(background.where_window_returns(true), background);
        for action in [CloseAction::Ask, CloseAction::Quit] {
            assert_eq!(action.where_window_returns(false), action);
        }
    }

    #[test]
    fn every_value_reads_back() {
        for action in CloseAction::ALL {
            assert_eq!(CloseAction::from_key(action.as_key()), action);
        }
    }

    #[test]
    fn unknown_value_gives_ask() {
        assert_eq!(CloseAction::from_key(""), CloseAction::Ask);
        assert_eq!(CloseAction::from_key("minimize"), CloseAction::Ask);
    }
}
