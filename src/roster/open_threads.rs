//! Rooms whose threads the user expanded in the buddy list. A room change replaces its store
//! item and `GtkTreeListModel` gives the new row no expansion. The choice is applied again.

use gtk::prelude::*;
use std::collections::HashSet;

use crate::support::session_scope::{LocalScoped, LocalScopedKey};

thread_local! {
    // This session's rooms, keyed by room ID alone.
    static OPEN: LocalScoped<HashSet<String>> = const { LocalScoped::new(HashSet::new) };
}

pub(super) fn remember(room_id: &str, open: bool) {
    OPEN.with_borrow_mut(|set| {
        if open {
            set.insert(room_id.to_owned());
        } else {
            set.remove(room_id);
        }
    });
}

/// A bind must not change the model. The expansion waits for an idle callback.
pub(super) fn restore(list_row: &gtk::TreeListRow, room_id: &str) {
    let open = OPEN.with_borrow(|set| set.contains(room_id));
    if !open || list_row.is_expanded() {
        return;
    }
    let row = list_row.downgrade();
    let room_id = room_id.to_owned();
    glib::idle_add_local_once(move || {
        let still_open = OPEN.with_borrow(|set| set.contains(&room_id));
        if let Some(row) = row.upgrade().filter(|_| still_open) {
            row.set_expanded(true);
        }
    });
}
