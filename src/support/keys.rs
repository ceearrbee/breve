//! Keys shared by more than one surface: the menu key, Ctrl+W and Alt+Return.

use gtk::gdk;
use gtk::prelude::*;

/// Whether `keyval` opens a context menu (Menu or Shift+F10). A chord with Control, Alt,
/// Super or Meta is a window shortcut.
pub(crate) fn menu_key_pressed(keyval: gdk::Key, state: gdk::ModifierType) -> bool {
    let chord = gdk::ModifierType::CONTROL_MASK
        | gdk::ModifierType::ALT_MASK
        | gdk::ModifierType::SUPER_MASK
        | gdk::ModifierType::META_MASK;
    if state.intersects(chord) {
        return false;
    }
    keyval == gdk::Key::Menu
        || (keyval == gdk::Key::F10 && state.contains(gdk::ModifierType::SHIFT_MASK))
}

pub(crate) fn is_close_tab_key(key: gdk::Key, state: gdk::ModifierType) -> bool {
    let held = state
        & (gdk::ModifierType::CONTROL_MASK
            | gdk::ModifierType::ALT_MASK
            | gdk::ModifierType::SHIFT_MASK
            | gdk::ModifierType::SUPER_MASK);
    held == gdk::ModifierType::CONTROL_MASK && key.to_lower() == gdk::Key::w
}

/// An open dialog keeps Ctrl+W: the tab under it isn't what the user sees.
pub(crate) fn closes_tab(key: gdk::Key, state: gdk::ModifierType, dialog_open: bool) -> bool {
    !dialog_open && is_close_tab_key(key, state)
}

/// Alt+Return opens Room Settings or Space Settings of the focused row or tile.
pub(crate) fn is_settings_key(keyval: gdk::Key, state: gdk::ModifierType) -> bool {
    let held = state
        & (gdk::ModifierType::CONTROL_MASK
            | gdk::ModifierType::ALT_MASK
            | gdk::ModifierType::SHIFT_MASK
            | gdk::ModifierType::SUPER_MASK);
    held == gdk::ModifierType::ALT_MASK
        && matches!(
            keyval,
            gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter
        )
}

/// Runs `open` on Alt+Return while `widget` or a child has focus.
pub(crate) fn on_settings_key<W: IsA<gtk::Widget>>(widget: &W, open: impl Fn(&W) + 'static) {
    let keys = gtk::EventControllerKey::new();
    let weak = widget.downgrade();
    keys.connect_key_pressed(move |_, keyval, _, state| match weak.upgrade() {
        Some(widget) if is_settings_key(keyval, state) => {
            open(&widget);
            glib::Propagation::Stop
        }
        _ => glib::Propagation::Proceed,
    });
    widget.add_controller(keys);
}

/// Runs `open` on Menu or Shift+F10 while `widget` or a child has focus. `open`
/// returns whether it showed a menu. If not, the key propagates.
pub(crate) fn on_menu_key<W: IsA<gtk::Widget>>(widget: &W, open: impl Fn(&W) -> bool + 'static) {
    let keys = gtk::EventControllerKey::new();
    let weak = widget.downgrade();
    keys.connect_key_pressed(move |_, keyval, _, state| match weak.upgrade() {
        Some(widget) if menu_key_pressed(keyval, state) && open(&widget) => glib::Propagation::Stop,
        _ => glib::Propagation::Proceed,
    });
    widget.add_controller(keys);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctrl_w_ignored_with_dialog_open() {
        let ctrl = gdk::ModifierType::CONTROL_MASK;
        assert!(closes_tab(gdk::Key::w, ctrl, false));
        assert!(!closes_tab(gdk::Key::w, ctrl, true));
        assert!(!closes_tab(gdk::Key::q, ctrl, false));
    }

    #[test]
    fn menu_key_matches_shift_f10() {
        let none = gdk::ModifierType::empty();
        let shift = gdk::ModifierType::SHIFT_MASK;
        assert!(menu_key_pressed(gdk::Key::Menu, none));
        assert!(menu_key_pressed(gdk::Key::F10, shift));
        assert!(!menu_key_pressed(gdk::Key::F10, none));
        assert!(!menu_key_pressed(gdk::Key::m, none));
        assert!(!menu_key_pressed(gdk::Key::Return, shift));
        assert!(!menu_key_pressed(
            gdk::Key::Menu,
            gdk::ModifierType::CONTROL_MASK
        ));
        assert!(!menu_key_pressed(
            gdk::Key::F10,
            shift | gdk::ModifierType::ALT_MASK
        ));
    }

    #[test]
    fn alt_return_is_settings_key() {
        let alt = gdk::ModifierType::ALT_MASK;
        assert!(is_settings_key(gdk::Key::Return, alt));
        assert!(is_settings_key(gdk::Key::KP_Enter, alt));
        assert!(!is_settings_key(
            gdk::Key::Return,
            gdk::ModifierType::empty()
        ));
        assert!(!is_settings_key(
            gdk::Key::Return,
            alt | gdk::ModifierType::CONTROL_MASK
        ));
        assert!(!is_settings_key(
            gdk::Key::Return,
            alt | gdk::ModifierType::SHIFT_MASK
        ));
        assert!(!is_settings_key(gdk::Key::a, alt));
    }

    #[test]
    fn ctrl_w_alone_closes_tab() {
        let ctrl = gdk::ModifierType::CONTROL_MASK;
        assert!(is_close_tab_key(gdk::Key::w, ctrl));
        assert!(is_close_tab_key(gdk::Key::W, ctrl), "caps lock");
        assert!(
            !is_close_tab_key(gdk::Key::w, ctrl | gdk::ModifierType::ALT_MASK),
            "Ctrl+Alt+W closes the pane"
        );
        assert!(!is_close_tab_key(
            gdk::Key::w,
            ctrl | gdk::ModifierType::SHIFT_MASK
        ));
        assert!(!is_close_tab_key(gdk::Key::q, ctrl));
        assert!(!is_close_tab_key(gdk::Key::w, gdk::ModifierType::empty()));
    }
}
