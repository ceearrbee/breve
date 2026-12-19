//! Keys shared by more than one surface: the menu key, Ctrl+W, Alt+Return and keys in tooltips.

use gtk::gdk;
use gtk::prelude::*;

/// Appends the key of `accel` to the tooltip, as GTK names it: "Bold (Ctrl+B)".
pub(crate) fn add_key_to_tooltip(widget: &impl IsA<gtk::Widget>, accel: &str) {
    let (Some(text), Some((keyval, mods))) = (widget.tooltip_text(), gtk::accelerator_parse(accel))
    else {
        return;
    };
    let key = gtk::accelerator_get_label(keyval, mods);
    widget.set_tooltip_text(Some(&format!("{text} ({key})")));
}

// With Ctrl on a non-Latin layout, the Latin key at the same position, as GTK accelerators match.
pub(crate) fn chord_key(
    display: &gdk::Display,
    keyval: gdk::Key,
    keycode: u32,
    state: gdk::ModifierType,
) -> gdk::Key {
    if !state.contains(gdk::ModifierType::CONTROL_MASK) {
        return keyval;
    }
    let layouts = (0..4).filter_map(|group| {
        display
            .translate_key(keycode, gdk::ModifierType::empty(), group)
            .map(|(key, ..)| key)
    });
    latin_of(keyval, layouts)
}

fn latin_of(keyval: gdk::Key, mut layouts: impl Iterator<Item = gdk::Key>) -> gdk::Key {
    if keyval.to_unicode().is_none_or(|c| c.is_ascii()) {
        return keyval;
    }
    layouts
        .find(|key| key.to_unicode().is_some_and(|c| c.is_ascii_alphabetic()))
        .unwrap_or(keyval)
}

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
    fn cyrillic_key_finds_latin() {
        let layouts = [gdk::Key::Cyrillic_sha, gdk::Key::i].into_iter();
        assert_eq!(latin_of(gdk::Key::Cyrillic_sha, layouts), gdk::Key::i);
    }

    #[test]
    fn latin_key_kept() {
        assert_eq!(
            latin_of(gdk::Key::b, [gdk::Key::a].into_iter()),
            gdk::Key::b
        );
        assert_eq!(
            latin_of(gdk::Key::Up, [gdk::Key::a].into_iter()),
            gdk::Key::Up
        );
    }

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

    #[test]
    fn tooltip_gains_key() {
        skip_without_gtk!();
        let button = gtk::Button::builder().tooltip_text("Bold").build();
        add_key_to_tooltip(&button, "<Control>b");
        assert_eq!(button.tooltip_text().as_deref(), Some("Bold (Ctrl+B)"));
        let quote = gtk::Button::builder().tooltip_text("Quote").build();
        add_key_to_tooltip(&quote, "<Control><Shift>period");
        assert_eq!(
            quote.tooltip_text().as_deref(),
            Some("Quote (Shift+Ctrl+.)")
        );
    }
}
