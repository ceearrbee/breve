//! The typing dots of a buddy row sit after the name, or on the avatar in the avatars-only
//! stage. Reduced motion stops their animation.

use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::super::liveliness::{stage, RowStage};
use super::RoomRow;
use crate::models::RoomObject;

impl RoomRow {
    pub(super) fn apply_typing(&self, room: &RoomObject) {
        let typing = crate::models::typing::store().is_typing(&room.room_id());
        let icons = stage() == RowStage::Icons;
        let imp = self.imp();
        imp.typing_dots.set_visible(typing && !icons);
        imp.avatar_typing.set_visible(typing && icons);
    }

    pub(super) fn watch_typing(&self) {
        let handler =
            crate::models::typing::store().connect_changed(weak!(self as row, move |room_id| {
                let room = row.imp().bound_room.borrow().clone();
                if let Some(room) = room.filter(|room| room.room_id() == room_id) {
                    row.apply_typing(&room);
                    row.refresh_announcement(&room);
                }
            }));
        self.imp().typing_handler.replace(Some(handler));
    }

    pub(super) fn unwatch_typing(&self) {
        if let Some(handler) = self.imp().typing_handler.take() {
            crate::models::typing::store().disconnect(handler);
        }
        let imp = self.imp();
        imp.typing_dots.set_visible(false);
        imp.avatar_typing.set_visible(false);
    }
}
