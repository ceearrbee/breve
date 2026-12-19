//! Keyboard routing. `ListView` handles Up and Down, and message keys ([`super::row::row_key`])
//! go to the row. Typing and Escape go to the composer, where Ctrl+Up focuses the newest message.
use gtk::gdk;
use gtk::prelude::*;

use super::row::{ChatRow, RowKey};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LogKey {
    Row(RowKey),
    Composer,
    Pass,
}

pub(super) fn route(keyval: gdk::Key, state: gdk::ModifierType) -> LogKey {
    if let Some(key) = super::row::row_key(keyval, state) {
        LogKey::Row(key)
    } else if goes_to_composer(keyval, state) {
        LogKey::Composer
    } else {
        LogKey::Pass
    }
}

/// A typing key (character, dead or Compose key) or Escape, with no Ctrl, Alt or Super. Also
/// applied to a message key that its row doesn't take.
pub(super) fn goes_to_composer(keyval: gdk::Key, state: gdk::ModifierType) -> bool {
    let chord = gdk::ModifierType::CONTROL_MASK
        | gdk::ModifierType::ALT_MASK
        | gdk::ModifierType::SUPER_MASK
        | gdk::ModifierType::META_MASK;
    if state.intersects(chord) {
        return false;
    }
    let dead = keyval == gdk::Key::Multi_key
        || keyval.name().is_some_and(|name| name.starts_with("dead_"));
    keyval == gdk::Key::Escape
        || dead
        || keyval
            .to_unicode()
            .is_some_and(|c| !c.is_control() && !c.is_whitespace())
}

/// Routes message keys to the focused row of `list` and typing to `composer`. The list item has
/// focus and parents the row, so a controller on the row never sees the key. The key is forwarded
/// to the composer as an event so its input method gets the first key.
pub(super) fn install(list: &gtk::ListView, composer: &impl IsA<gtk::TextView>) {
    let keys = gtk::EventControllerKey::new();
    let composer = composer.as_ref().clone();
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        list,
        #[weak]
        composer,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |keys, keyval, keycode, state| {
            if typing(&list) {
                return glib::Propagation::Proceed;
            }
            let chord = crate::support::keys::chord_key(&list.display(), keyval, keycode, state);
            if let LogKey::Row(key) = route(chord, state) {
                let row = list.focus_child().as_ref().and_then(descendant_row);
                if row.is_some_and(|row| row.press_key(key)) {
                    return glib::Propagation::Stop;
                }
            }
            // The tour takes Escape while it runs.
            let walk = keyval == gdk::Key::Escape && crate::onboarding::running().is_some();
            if walk || !goes_to_composer(keyval, state) || !composer.is_sensitive() {
                return glib::Propagation::Proceed;
            }
            if !composer.is_mapped() || !composer.grab_focus() {
                return glib::Propagation::Proceed;
            }
            if keyval != gdk::Key::Escape {
                keys.forward(&composer);
            }
            glib::Propagation::Stop
        }
    ));
    list.add_controller(keys);
}

/// `false` for an empty timeline.
pub(super) fn focus_newest(list: &gtk::ListView) -> bool {
    let count = list.model().map_or(0, |model| model.n_items());
    if count == 0 {
        return false;
    }
    list.scroll_to(count - 1, gtk::ListScrollFlags::FOCUS, None);
    true
}

// Whether focus is in a text field.
fn typing(list: &gtk::ListView) -> bool {
    list.root()
        .and_then(|root| root.focus())
        .is_some_and(|focus| focus.is::<gtk::Text>() || focus.is::<gtk::TextView>())
}

fn descendant_row(widget: &gtk::Widget) -> Option<ChatRow> {
    if let Some(row) = widget.downcast_ref::<ChatRow>() {
        return Some(row.clone());
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        if let Some(row) = descendant_row(&current) {
            return Some(row);
        }
        child = current.next_sibling();
    }
    None
}

#[cfg(test)]
mod tests {
    use gtk::gdk::{Key, ModifierType as M};

    use super::{goes_to_composer, route, LogKey};
    use crate::chat::row::RowKey;

    #[test]
    fn typed_keys_go_to_composer() {
        for (key, state) in [
            (Key::h, M::empty()),
            (Key::H, M::SHIFT_MASK),
            (Key::question, M::SHIFT_MASK),
            (Key::_7, M::empty()),
            (Key::dead_acute, M::empty()),
            (Key::Multi_key, M::empty()),
            (Key::Escape, M::empty()),
        ] {
            assert!(goes_to_composer(key, state), "{key:?} {state:?}");
        }
    }

    #[test]
    fn message_keys_route_row_first() {
        assert_eq!(route(Key::r, M::empty()), LogKey::Row(RowKey::Reply));
        assert_eq!(route(Key::e, M::empty()), LogKey::Row(RowKey::Edit));
        assert_eq!(route(Key::plus, M::SHIFT_MASK), LogKey::Row(RowKey::React));
        assert_eq!(route(Key::Delete, M::empty()), LogKey::Row(RowKey::Delete));
        assert_eq!(route(Key::c, M::CONTROL_MASK), LogKey::Row(RowKey::Copy));
        assert_eq!(route(Key::h, M::empty()), LogKey::Composer);
        // A message key that its row does not take is typed: "r" on a day separator.
        assert!(goes_to_composer(Key::r, M::empty()));
        assert!(!goes_to_composer(Key::Delete, M::empty()));
        assert!(!goes_to_composer(Key::c, M::CONTROL_MASK));
    }

    #[test]
    fn chord_space_and_move_pass() {
        for (key, state) in [
            (Key::h, M::CONTROL_MASK),
            (Key::h, M::ALT_MASK),
            (Key::h, M::SUPER_MASK),
            (Key::Escape, M::SHIFT_MASK | M::CONTROL_MASK),
            (Key::space, M::empty()),
            (Key::Return, M::empty()),
            (Key::Up, M::empty()),
            (Key::Tab, M::empty()),
            (Key::F5, M::empty()),
        ] {
            assert_eq!(route(key, state), LogKey::Pass, "{key:?} {state:?}");
        }
    }
}
