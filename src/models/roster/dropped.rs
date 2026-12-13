//! Hides invites the homeserver no longer knows ([`crate::matrix::invite_dropped`] tracks them).
//! A filter hides them. The store keeps every row so its indices match the SDK diffs.

use std::cell::RefCell;

use gtk::gio;
use gtk::prelude::*;

use super::RoomObject;

thread_local! {
    static FILTERS: RefCell<Vec<glib::WeakRef<gtk::CustomFilter>>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn without_dropped(store: &gio::ListStore) -> gtk::FilterListModel {
    let filter = gtk::CustomFilter::new(|item| {
        item.downcast_ref::<RoomObject>()
            .is_none_or(|room| !crate::matrix::invite_dropped(&room.room_id()))
    });
    FILTERS.with(|filters| {
        let mut filters = filters.borrow_mut();
        filters.retain(|weak| weak.upgrade().is_some());
        filters.push(filter.downgrade());
    });
    gtk::FilterListModel::new(Some(store.clone()), Some(filter))
}

/// Hides the invites dropped since the last call, in every buddy list.
pub(crate) fn refilter() {
    let live: Vec<gtk::CustomFilter> = FILTERS.with(|filters| {
        filters
            .borrow()
            .iter()
            .filter_map(glib::WeakRef::upgrade)
            .collect()
    });
    for filter in live {
        filter.changed(gtk::FilterChange::MoreStrict);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_invite_leaves_after_refilter() {
        skip_without_gtk!();
        let store = gio::ListStore::new::<RoomObject>();
        for id in ["!kept:example.org", "!gone-in-test:example.org"] {
            let room: RoomObject = glib::Object::new();
            room.set_room_id(id);
            store.append(&room);
        }
        let shown = without_dropped(&store);
        assert_eq!(shown.n_items(), 2);
        crate::matrix::mark_invite_dropped("!gone-in-test:example.org");
        refilter();
        assert_eq!(shown.n_items(), 1);
        let left = shown.item(0).and_downcast::<RoomObject>().expect("a room");
        assert_eq!(left.room_id(), "!kept:example.org");
    }
}
