//! Roving focus for the space tiles. It has one Tab stop (the selected tile, else the first), and
//! Up, Down, Home and End move between tiles.

use super::*;

/// The tile that the arrow key moves to, from `at` among `count` tiles.
pub(super) fn rove(at: usize, count: usize, key: gdk::Key) -> Option<usize> {
    if count == 0 {
        return None;
    }
    match key {
        gdk::Key::Down | gdk::Key::KP_Down => Some((at + 1).min(count - 1)),
        gdk::Key::Up | gdk::Key::KP_Up => Some(at.saturating_sub(1)),
        gdk::Key::Home | gdk::Key::KP_Home => Some(0),
        gdk::Key::End | gdk::Key::KP_End => Some(count - 1),
        _ => None,
    }
}

impl RosterView {
    fn space_tiles(&self) -> Vec<gtk::ToggleButton> {
        let mut out = Vec::new();
        let mut child = self.imp().space_buttons.first_child();
        while let Some(widget) = child {
            child = widget.next_sibling();
            if let Ok(tile) = widget.downcast::<gtk::ToggleButton>() {
                out.push(tile);
            }
        }
        out
    }

    pub(super) fn rove_space_tiles(&self) {
        let tiles = self.space_tiles();
        let keep = tiles
            .iter()
            .position(gtk::prelude::ToggleButtonExt::is_active)
            .unwrap_or(0);
        for (index, tile) in tiles.iter().enumerate() {
            tile.set_focusable(index == keep);
        }
    }

    pub(super) fn connect_rail_keys(&self) {
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, state| {
                if state.intersects(
                    gdk::ModifierType::CONTROL_MASK
                        | gdk::ModifierType::ALT_MASK
                        | gdk::ModifierType::SHIFT_MASK
                        | gdk::ModifierType::SUPER_MASK,
                ) {
                    return glib::Propagation::Proceed;
                }
                let tiles = view.space_tiles();
                let Some(at) = tiles.iter().position(gtk::prelude::WidgetExt::has_focus) else {
                    return glib::Propagation::Proceed;
                };
                let Some(next) = rove(at, tiles.len(), key) else {
                    return glib::Propagation::Proceed;
                };
                if let Some(tile) = tiles.get(next) {
                    tile.set_focusable(true);
                    tile.grab_focus();
                    if next != at {
                        tiles[at].set_focusable(false);
                    }
                }
                glib::Propagation::Stop
            }
        ));
        self.imp().space_buttons.add_controller(keys);
    }
}

#[cfg(test)]
mod tests {
    use super::rove;
    use gtk::gdk;

    #[test]
    fn arrows_move_tiles_stop_ends() {
        assert_eq!(rove(1, 3, gdk::Key::Down), Some(2));
        assert_eq!(rove(2, 3, gdk::Key::Down), Some(2));
        assert_eq!(rove(0, 3, gdk::Key::Up), Some(0));
        assert_eq!(rove(2, 3, gdk::Key::Home), Some(0));
        assert_eq!(rove(0, 3, gdk::Key::End), Some(2));
        assert_eq!(rove(0, 3, gdk::Key::a), None);
        assert_eq!(rove(0, 0, gdk::Key::Down), None);
    }
}
