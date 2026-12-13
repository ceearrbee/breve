//! Per-room link-preview switch on the Reading page. Stored in the room's account data
//! ([`crate::matrix::previews_off`]), so the choice follows the account and Element respects it.

use adw::subclass::prelude::*;

use super::RoomSettingsWindow;

impl RoomSettingsWindow {
    pub(super) fn connect_link_previews(&self) {
        self.imp()
            .link_previews_row
            .connect_active_notify(weak!(self as window, move |row| window
                .apply_link_previews(row.is_active())));
    }

    pub(super) fn load_link_previews(&self, room: &matrix_sdk::Room) {
        let room = room.clone();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::previews_off_loaded(&room).await },
            |window, off| {
                let imp = window.imp();
                imp.populating.set(true);
                imp.link_previews_row.set_active(!off);
                imp.populating.set(false);
            },
        );
    }

    fn apply_link_previews(&self, on: bool) {
        if self.imp().populating.get() {
            return;
        }
        self.with_room(
            move |room| async move {
                crate::matrix::set_previews_off(&room, !on)
                    .await
                    .map_err(crate::matrix::RoomSettingsError::from)
            },
            move |window, _| window.imp().link_previews_row.set_active(!on),
        );
    }
}
