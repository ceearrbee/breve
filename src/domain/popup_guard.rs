//! Closes autohide popovers that the compositor left open. `WSLg` doesn't always send
//! `xdg_popup.popup_done`, which leaves a menu open after an outside click or a window change.

/// CSS class of a popover the guard leaves alone.
pub(crate) const OWN_RULES: &str = "popup-own-rules";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trigger {
    /// A press on an application window surface, not in a popup. On a desktop, any other
    /// press ends a menu's grab, including in another window.
    PressInWindow,
    OtherWindowActive,
    /// The application lost focus, which is checked after a delay.
    AppLostFocus,
    /// The window was minimized, maximized, resized, hidden or closed.
    WindowChanged,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one flag for each fact of the popover"
)]
pub(crate) struct PopupFacts {
    pub autohide: bool,
    pub own_rules: bool,
    pub shown: bool,
    pub same_window: bool,
    /// GTK clears focus when the window goes inactive and treats a popup surface's focus as its
    /// window's, which means this keeps only a menu that took focus while its window was already
    /// inactive.
    pub focus_within: bool,
    pub app_active: bool,
}

pub(crate) fn closes(trigger: Trigger, facts: PopupFacts) -> bool {
    if !facts.autohide || facts.own_rules || !facts.shown {
        return false;
    }
    match trigger {
        Trigger::PressInWindow => true,
        Trigger::OtherWindowActive => !facts.same_window,
        Trigger::WindowChanged => facts.same_window,
        Trigger::AppLostFocus => facts.same_window && !facts.app_active && !facts.focus_within,
    }
}

/// The press that closes a menu does nothing else. A press on the menu button closes the menu
/// and does not reopen it.
pub(crate) fn claims_press(closed_any: bool) -> bool {
    closed_any
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPEN_MENU: PopupFacts = PopupFacts {
        autohide: true,
        own_rules: false,
        shown: true,
        same_window: true,
        focus_within: false,
        app_active: true,
    };

    #[test]
    fn window_press_closes_menu() {
        assert!(closes(Trigger::PressInWindow, OPEN_MENU));
    }

    #[test]
    fn press_elsewhere_closes_other_menu() {
        let other = PopupFacts {
            same_window: false,
            ..OPEN_MENU
        };
        assert!(closes(Trigger::PressInWindow, other));
        assert!(closes(Trigger::OtherWindowActive, other));
        assert!(
            !closes(Trigger::OtherWindowActive, OPEN_MENU),
            "its own window"
        );
        assert!(!closes(Trigger::WindowChanged, other));
        assert!(!closes(
            Trigger::AppLostFocus,
            PopupFacts {
                app_active: false,
                ..other
            }
        ));
    }

    #[test]
    fn own_rules_popover_never_closes() {
        let card = PopupFacts {
            own_rules: true,
            app_active: false,
            ..OPEN_MENU
        };
        for trigger in [
            Trigger::PressInWindow,
            Trigger::OtherWindowActive,
            Trigger::AppLostFocus,
            Trigger::WindowChanged,
        ] {
            assert!(!closes(trigger, card), "{trigger:?}");
        }
    }

    #[test]
    fn popover_without_grab_never_closes() {
        let list = PopupFacts {
            autohide: false,
            ..OPEN_MENU
        };
        for trigger in [
            Trigger::PressInWindow,
            Trigger::OtherWindowActive,
            Trigger::AppLostFocus,
            Trigger::WindowChanged,
        ] {
            assert!(
                !closes(
                    trigger,
                    PopupFacts {
                        app_active: false,
                        ..list
                    }
                ),
                "{trigger:?}"
            );
        }
    }

    #[test]
    fn hidden_popover_is_left_alone() {
        let hidden = PopupFacts {
            shown: false,
            ..OPEN_MENU
        };
        assert!(!closes(Trigger::PressInWindow, hidden));
    }

    // Under `WSLg` the menu's grab makes the window inactive while the user is in the menu.
    #[test]
    fn focus_loss_spares_focused_menu() {
        let in_menu = PopupFacts {
            app_active: false,
            focus_within: true,
            ..OPEN_MENU
        };
        assert!(!closes(Trigger::AppLostFocus, in_menu));
    }

    #[test]
    fn lost_focus_closes_menu_user_left() {
        let left = PopupFacts {
            app_active: false,
            ..OPEN_MENU
        };
        assert!(closes(Trigger::AppLostFocus, left));
        assert!(
            !closes(Trigger::AppLostFocus, OPEN_MENU),
            "another Breve window active"
        );
    }

    #[test]
    fn window_change_closes_focused_menu() {
        let in_menu = PopupFacts {
            focus_within: true,
            ..OPEN_MENU
        };
        assert!(closes(Trigger::WindowChanged, in_menu));
    }

    #[test]
    fn only_closing_press_is_claimed() {
        assert!(claims_press(true));
        assert!(!claims_press(false));
    }
}
