//! A space's page opens in the docked pane in the single-window layout, otherwise in its own
//! Space window (`crate::shell::space_window`).

use super::*;
use crate::support::widgets::SetClass;

/// True if a click on a space tile opens the space's page. Always in the docked pane, which has
/// room beside the list. In Classic only for a space with no joined room (the list would be
/// empty). Otherwise the space heading opens the page.
pub(super) fn tile_opens_home(joined: usize, docked: bool) -> bool {
    docked || joined == 0
}

impl RosterView {
    pub(crate) fn open_space_home(&self, space: &RoomObject) {
        let parents = self.space_parents_named(&space.room_id());
        self.imp().space.opened_home.replace(Some(space.room_id()));
        if crate::settings::single_window_enabled() {
            if let Some(window) = self.window() {
                window.show_space_page(self, space, parents);
            }
        } else {
            crate::shell::space_window::present(self, space, parents);
        }
    }

    pub(super) fn close_space_home(&self, space_id: &str) {
        self.imp().space.forget_home(space_id);
        if let Some(window) = self.window() {
            window.leave_space_page(space_id);
        }
        crate::shell::space_window::close(space_id);
    }

    pub(super) fn mark_parent_tiles(&self, space_id: Option<&str>) {
        let parents: Vec<String> = space_id
            .map(|id| self.imp().tree.parents(id))
            .unwrap_or_default();
        for (id, badge) in self.imp().space.badges.borrow().iter() {
            if let Some(tile) = badge.ancestor(gtk::ToggleButton::static_type()) {
                tile.set_class("space-parent", parents.contains(id));
            }
        }
    }

    /// `(id, name)` pairs, top parent first, from the rail order.
    pub(crate) fn space_parents_named(&self, space_id: &str) -> Vec<(String, String)> {
        let ids = self.imp().tree.parents(space_id);
        let Some(roster) = self.imp().roster.get() else {
            return Vec::new();
        };
        let spaces = roster.spaces.clone();
        ids.into_iter()
            .map(|id| {
                let name = crate::support::list_model::items::<RoomObject>(&spaces)
                    .find(|space| space.room_id() == id)
                    .map_or_else(|| id.clone(), |space| space.display_name());
                (id, name)
            })
            .collect()
    }
}

/// Wraps at the ends. With no `current`, it returns the first (forward) or the last.
pub(super) fn next_space(order: &[String], current: Option<&str>, forward: bool) -> Option<String> {
    if order.is_empty() {
        return None;
    }
    let len = order.len();
    let at = current.and_then(|id| order.iter().position(|entry| entry == id));
    let next = match (at, forward) {
        (None, true) => 0,
        (None, false) => len - 1,
        (Some(at), true) => (at + 1) % len,
        (Some(at), false) => (at + len - 1) % len,
    };
    order.get(next).cloned()
}

impl RosterView {
    /// Bound to Alt+Shift+Page Down and Page Up.
    pub(crate) fn step_space(&self, forward: bool) {
        let order: Vec<String> = self
            .imp()
            .tree
            .hierarchy
            .borrow()
            .iter()
            .map(|(id, _)| id.clone())
            .collect();
        let current = self.imp().space.selected_id();
        if let Some(id) = next_space(&order, current.as_deref(), forward) {
            self.open_space_by_id(&id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{next_space, tile_opens_home};

    #[test]
    fn space_keys_wrap_around_rail() {
        let order: Vec<String> = ["!a", "!b", "!c"].map(ToOwned::to_owned).to_vec();
        assert_eq!(next_space(&order, None, true).as_deref(), Some("!a"));
        assert_eq!(next_space(&order, None, false).as_deref(), Some("!c"));
        assert_eq!(next_space(&order, Some("!b"), true).as_deref(), Some("!c"));
        assert_eq!(next_space(&order, Some("!c"), true).as_deref(), Some("!a"));
        assert_eq!(next_space(&order, Some("!a"), false).as_deref(), Some("!c"));
        assert_eq!(
            next_space(&order, Some("!gone"), true).as_deref(),
            Some("!a")
        );
        assert_eq!(next_space(&[], None, true), None);
    }

    #[test]
    fn docked_pane_opens_space_page() {
        assert!(tile_opens_home(3, true));
        assert!(tile_opens_home(0, true));
        assert!(tile_opens_home(0, false));
        assert!(!tile_opens_home(3, false));
    }
}
