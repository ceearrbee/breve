use std::cell::Cell;
use std::rc::Rc;

use gtk::gio;
use gtk::prelude::*;

use super::Roster;
use crate::models::RoomObject;

impl Roster {
    /// Calls `f` with the unread total when rooms change, at most once per main loop turn.
    pub(crate) fn connect_unread_total(&self, f: impl Fn(u32) + 'static) {
        let queued = Rc::new(Cell::new(false));
        let f = Rc::new(f);
        self.store.connect_items_changed(move |store, _, _, _| {
            if queued.replace(true) {
                return;
            }
            let (queued, f, store) = (queued.clone(), f.clone(), store.downgrade());
            glib::idle_add_local_once(move || {
                queued.set(false);
                if let Some(store) = store.upgrade() {
                    f(total_of(&store));
                }
            });
        });
    }

    /// Emits `items-changed` for `room` so each list and the unread total re-read it. A read on
    /// this device changes the counts, and sync doesn't always send a diff for it.
    pub(crate) fn touch(&self, room: &RoomObject) {
        if let Some(index) = self.store.find(room) {
            self.store.items_changed(index, 1, 1);
        }
    }
}

/// Unread count, or the mention count if muted, for space badges and tree branches.
pub(crate) fn counted_unread(room: &RoomObject) -> u32 {
    crate::domain::unread::counted(room.unread_count(), room.mention_count(), room.is_muted())
}

/// Unread total of the rooms in `model`. A muted room adds only its mentions, and invites
/// and spaces are skipped.
pub(crate) fn total_of(model: &impl IsA<gio::ListModel>) -> u32 {
    crate::domain::unread::total(
        model
            .iter::<glib::Object>()
            .filter_map(Result::ok)
            .filter_map(|item| item.downcast::<RoomObject>().ok())
            .filter(|room| !room.is_invite() && !room.is_space())
            .map(|room| (room.unread_count(), room.mention_count(), room.is_muted())),
    )
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;

    fn room(id: &str, unread: u32) -> RoomObject {
        let room: RoomObject = glib::Object::new();
        room.set_room_id(id);
        room.set_unread_count(unread);
        room
    }

    #[test]
    fn muted_room_counts_mentions_only() {
        skip_without_gtk!();
        let roster = Roster::new();
        let plain = room("!p:example.org", 3);
        let quiet = room("!q:example.org", 40);
        quiet.set_is_muted(true);
        let loud = room("!l:example.org", 9);
        loud.set_is_muted(true);
        loud.set_mention_count(2);
        for one in [&plain, &quiet, &loud] {
            roster.insert_synthetic(one);
        }
        let by_room = roster.unread_by_room();
        assert_eq!(by_room.get("!p:example.org"), Some(&3));
        assert_eq!(by_room.get("!q:example.org"), None);
        assert_eq!(by_room.get("!l:example.org"), Some(&2));
    }

    #[test]
    fn space_badge_skips_direct_messages() {
        skip_without_gtk!();
        let roster = Roster::new();
        let group = room("!g:example.org", 3);
        let direct = room("!d:example.org", 5);
        direct.set_is_direct(true);
        direct.set_mention_count(5);
        for one in [&group, &direct] {
            roster.insert_synthetic(one);
        }
        let by_room = roster.unread_by_room();
        assert_eq!(by_room.get("!g:example.org"), Some(&3));
        assert_eq!(by_room.get("!d:example.org"), None);
    }

    #[test]
    fn total_reported_once_per_burst() {
        skip_without_gtk!();
        let roster = Roster::new();
        let heard = Rc::new(Cell::new((0, 0)));
        let sink = heard.clone();
        roster.connect_unread_total(move |total| sink.set((sink.get().0 + 1, total)));
        let invite = room("!i:example.org", 4);
        invite.set_is_invite(true);
        let space = room("!s:example.org", 2);
        space.set_is_space(true);
        for one in [
            room("!a:example.org", 3),
            room("!b:example.org", 5),
            invite,
            space,
        ] {
            roster.insert_synthetic(&one);
        }
        while glib::MainContext::default().iteration(false) {}
        assert_eq!(heard.get(), (1, 8));
    }

    #[test]
    fn touch_reports_local_read() {
        skip_without_gtk!();
        let roster = Roster::new();
        let read = room("!a:example.org", 3);
        roster.insert_synthetic(&read);
        let total = Rc::new(Cell::new(u32::MAX));
        let sink = total.clone();
        roster.connect_unread_total(move |count| sink.set(count));
        read.set_unread_count(0);
        while glib::MainContext::default().iteration(false) {}
        assert_eq!(total.get(), u32::MAX, "no diff, no total");
        roster.touch(&read);
        while glib::MainContext::default().iteration(false) {}
        assert_eq!(total.get(), 0);
    }
}
