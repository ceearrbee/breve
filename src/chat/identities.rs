//! Per-view watchers for the account grouping, interface size, media settings and late drafts.

use adw::subclass::prelude::*;

use super::{row_factory, timeline, ChatView};
use crate::models::RoomObject;

impl ChatView {
    /// Doesn't contact the homeserver until the user groups someone.
    pub(super) fn join_identities(&self, room: &RoomObject, sdk_room: &matrix_sdk::Room) {
        if let Some(log) = self.imp().log.get() {
            log.set_room_id(&room.room_id());
        }
        crate::identity::index::ensure_room(sdk_room);
        self.watch_identities();
    }

    /// Regroups loaded history when the user links or splits accounts, rebuilds rows at a new
    /// interface size and takes a late draft. Installed once per view.
    pub(super) fn watch_identities(&self) {
        if self.imp().identities_watch.replace(true) {
            return;
        }
        crate::application::listen(
            self,
            crate::application::Signal::InterfaceScale,
            weak!(self as view, move || view
                .imp()
                .timeline_list
                .set_factory(Some(&row_factory(&view)))),
        );
        timeline::rebind_on_media_settings(self);
        timeline::reclock_on_clock_change(self);
        timeline::recolor_on_look_change(self);
        crate::application::listen(
            self,
            crate::application::Signal::Drafts,
            weak!(self as view, move || view.take_loaded_draft()),
        );
        crate::application::listen(
            self,
            crate::application::Signal::DraftChanged,
            weak!(self as view, move || view.mirror_draft()),
        );
        crate::application::listen(
            self,
            crate::application::Signal::Identities,
            weak!(self as view, move || view.identities_changed()),
        );
    }

    // Clears every index. This room reloads its own, even if its member panel never opened, and
    // when that load finishes, this runs once more.
    fn identities_changed(&self) {
        let sdk_room = self.imp().room.borrow().as_ref().and_then(RoomObject::room);
        if let Some(sdk_room) = sdk_room {
            crate::identity::index::ensure_room(&sdk_room);
        }
        if let Some(log) = self.imp().log.get() {
            log.regroup();
        }
    }
}

#[cfg(test)]
mod tests {
    use adw::subclass::prelude::*;

    #[test]
    fn link_asks_log_for_members() {
        skip_without_gtk!();
        crate::identity::store::go_live();
        let (_runtime, _server, room) = crate::test_support::mock_room();
        let view = super::ChatView::default();
        view.imp()
            .room
            .replace(Some(crate::models::RoomObject::new(&room)));
        assert!(!crate::identity::index::is_loading(room.room_id().as_str()));
        view.identities_changed();
        assert!(crate::identity::index::is_loading(room.room_id().as_str()));
    }
}
