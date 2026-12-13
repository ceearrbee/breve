//! Per-room message sound on the Notifications page, built on [`crate::shell::cue_row`].
//! It is stored on this device only. `application::sync` plays it when no contact sound applies.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::RoomSettingsWindow;
use crate::models::RoomObject;

impl RoomSettingsWindow {
    /// Built up front. `show_cue` sets the room later.
    pub(super) fn build_cue_row(&self) {
        let imp = self.imp();
        let row = crate::shell::cue_row::cue_row(
            &gettextrs::gettext("Message sound"),
            &gettextrs::gettext("The sound played for a message in this room"),
            &gettextrs::gettext("Default"),
            None,
        );
        imp.sound_group.add(&row);
        row.connect_selected_notify(
            weak!(self as window, move |row| window.apply_cue(row.selected()))
        );
        imp.cue_row.replace(Some(row));
    }

    pub(super) fn show_cue(&self, room_id: &str) {
        let imp = self.imp();
        let Some(row) = imp.cue_row.borrow().clone() else {
            return;
        };
        let stored = crate::settings::room_sound(room_id);
        imp.populating.set(true);
        row.set_selected(crate::shell::cue_row::selected_cue(stored.as_deref()));
        imp.populating.set(false);
    }

    // Position 0 clears the cue.
    fn apply_cue(&self, position: u32) {
        let imp = self.imp();
        if imp.populating.get() {
            return;
        }
        let Some(room) = imp.room.borrow().as_ref().map(RoomObject::room_id) else {
            return;
        };
        crate::settings::set_room_sound(&room, crate::shell::cue_row::cue_at(position));
    }
}
