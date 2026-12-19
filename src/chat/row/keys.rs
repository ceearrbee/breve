//! Keyboard shortcuts of a focused message row. Each runs the same path as a click. The timeline
//! handles them, while the composer keeps Ctrl+E and Delete.

use adw::subclass::prelude::*;
use gtk::gdk;
use gtk::prelude::*;

use super::ChatRow;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowKey {
    Menu,
    Reply,
    Edit,
    React,
    Delete,
    Copy,
    Save,
}

/// Ctrl with R, E, C or S shows in the message menu. Other chords are window shortcuts.
pub(crate) fn row_key(keyval: gdk::Key, state: gdk::ModifierType) -> Option<RowKey> {
    use gdk::Key;
    let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
    let others = gdk::ModifierType::ALT_MASK
        | gdk::ModifierType::SUPER_MASK
        | gdk::ModifierType::META_MASK
        | gdk::ModifierType::SHIFT_MASK;
    if state.contains(gdk::ModifierType::CONTROL_MASK) && !state.intersects(others) {
        return match keyval.to_lower() {
            Key::r => Some(RowKey::Reply),
            Key::e => Some(RowKey::React),
            Key::c => Some(RowKey::Copy),
            Key::s => Some(RowKey::Save),
            _ => None,
        };
    }
    let chord = gdk::ModifierType::CONTROL_MASK
        | gdk::ModifierType::ALT_MASK
        | gdk::ModifierType::SUPER_MASK
        | gdk::ModifierType::META_MASK;
    if state.intersects(chord) {
        return None;
    }
    if crate::support::keys::menu_key_pressed(keyval, state) {
        return Some(RowKey::Menu);
    }
    match keyval {
        Key::r | Key::R if !shift => Some(RowKey::Reply),
        Key::e | Key::E if !shift => Some(RowKey::Edit),
        // Plus needs Shift on most layouts.
        Key::plus | Key::KP_Add => Some(RowKey::React),
        Key::Delete | Key::KP_Delete if !shift => Some(RowKey::Delete),
        _ => None,
    }
}

impl ChatRow {
    /// Returns `false` if the row doesn't offer the key.
    pub(crate) fn press_key(&self, key: RowKey) -> bool {
        let offers = self.offers();
        if !offers.menu {
            return false;
        }
        let button: gtk::Widget = match key {
            RowKey::Copy | RowKey::Save => {
                let name = if key == RowKey::Copy {
                    "copy-text"
                } else {
                    "save-media"
                };
                let Some(group) = self.imp().row_actions.get() else {
                    return false;
                };
                if !group.is_action_enabled(name) {
                    return false;
                }
                group.activate_action(name, None);
                return true;
            }
            RowKey::Menu => {
                self.show_context_menu(None);
                return true;
            }
            RowKey::React => {
                if !offers.react {
                    return false;
                }
                self.action_bar().react.popup();
                return true;
            }
            RowKey::Reply if offers.reply => self.action_bar().reply.clone().upcast(),
            RowKey::Edit if offers.edit => self.action_bar().edit.clone().upcast(),
            RowKey::Delete if offers.delete => self.action_bar().delete.clone().upcast(),
            RowKey::Reply | RowKey::Edit | RowKey::Delete => return false,
        };
        button.is_sensitive() && button.activate()
    }

    /// Opens the menu at `point`, or under the row if `None`.
    pub(super) fn show_context_menu(&self, point: Option<(f64, f64)>) {
        self.context_menu(point).popup();
    }

    /// Parented but not shown. The redesign figures render it.
    pub(crate) fn context_menu(&self, point: Option<(f64, f64)>) -> gtk::PopoverMenu {
        let menu = gtk::PopoverMenu::from_model(Some(&self.menu_model(true)));
        let reactions = self.reaction_buttons(weak!(menu, move || {
            menu.popdown();
        }));
        // False where the model has no reaction row, so the row then takes no reaction.
        menu.add_child(&reactions, super::menu::REACTION_ROW);
        menu.set_parent(self);
        menu.set_has_arrow(point.is_none());
        menu.set_halign(gtk::Align::Start);
        if let Some((x, y)) = point {
            #[expect(clippy::cast_possible_truncation)]
            let rect = gdk::Rectangle::new(x as i32, y as i32, 1, 1);
            menu.set_pointing_to(Some(&rect));
        }
        crate::support::widgets::unparent_when_closed(&menu);
        menu
    }
}

#[cfg(test)]
mod tests {
    use super::{row_key, RowKey};
    use gtk::gdk::{Key, ModifierType as M};

    #[test]
    fn plain_letter_does_its_action() {
        assert_eq!(row_key(Key::r, M::empty()), Some(RowKey::Reply));
        assert_eq!(row_key(Key::e, M::empty()), Some(RowKey::Edit));
        assert_eq!(row_key(Key::Delete, M::empty()), Some(RowKey::Delete));
        assert_eq!(row_key(Key::KP_Delete, M::empty()), Some(RowKey::Delete));
    }

    #[test]
    fn caps_lock_letter_still_acts() {
        assert_eq!(row_key(Key::R, M::LOCK_MASK), Some(RowKey::Reply));
        assert_eq!(row_key(Key::E, M::LOCK_MASK), Some(RowKey::Edit));
        assert_eq!(row_key(Key::R, M::SHIFT_MASK), None);
    }

    #[test]
    fn plus_reacts_any_shift() {
        assert_eq!(row_key(Key::plus, M::SHIFT_MASK), Some(RowKey::React));
        assert_eq!(row_key(Key::plus, M::empty()), Some(RowKey::React));
        assert_eq!(row_key(Key::KP_Add, M::empty()), Some(RowKey::React));
    }

    #[test]
    fn menu_or_shift_f10_opens() {
        assert_eq!(row_key(Key::Menu, M::empty()), Some(RowKey::Menu));
        assert_eq!(row_key(Key::F10, M::SHIFT_MASK), Some(RowKey::Menu));
        assert_eq!(row_key(Key::F10, M::empty()), None);
    }

    #[test]
    fn ctrl_letter_runs_menu_item() {
        assert_eq!(row_key(Key::r, M::CONTROL_MASK), Some(RowKey::Reply));
        assert_eq!(row_key(Key::e, M::CONTROL_MASK), Some(RowKey::React));
        assert_eq!(row_key(Key::c, M::CONTROL_MASK), Some(RowKey::Copy));
        assert_eq!(row_key(Key::s, M::CONTROL_MASK), Some(RowKey::Save));
        assert_eq!(
            row_key(Key::R, M::CONTROL_MASK),
            Some(RowKey::Reply),
            "caps lock"
        );
        assert_eq!(row_key(Key::x, M::CONTROL_MASK), None);
        assert_eq!(row_key(Key::Delete, M::CONTROL_MASK), None);
    }

    #[test]
    fn chord_not_row_key() {
        for chord in [
            M::ALT_MASK,
            M::SUPER_MASK,
            M::CONTROL_MASK | M::SHIFT_MASK,
            M::CONTROL_MASK | M::ALT_MASK,
        ] {
            assert_eq!(row_key(Key::r, chord), None);
            assert_eq!(row_key(Key::Delete, chord), None);
            assert_eq!(row_key(Key::Menu, chord), None);
        }
    }

    #[test]
    fn shifted_letter_does_nothing() {
        assert_eq!(row_key(Key::R, M::SHIFT_MASK), None);
        assert_eq!(row_key(Key::Delete, M::SHIFT_MASK), None);
        assert_eq!(row_key(Key::x, M::empty()), None);
    }
}
