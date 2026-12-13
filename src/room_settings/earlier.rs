//! Row that links an upgraded room back to its predecessor, which holds the pre-upgrade history.
//! The tombstone banner only points forward. `crate::dialogs::earlier_room` opens the predecessor.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::RoomSettingsWindow;

impl RoomSettingsWindow {
    pub(super) fn show_earlier_room(&self) {
        let imp = self.imp();
        imp.earlier_row.set_visible(false);
        let Some(room) = self.imp_room() else { return };
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::verified_predecessor(&room).await },
            |window, earlier| {
                let imp = window.imp();
                imp.earlier_row.set_visible(earlier.is_some());
                if earlier.is_none() || imp.earlier_connected.replace(true) {
                    return;
                }
                imp.earlier_button
                    .connect_clicked(weak!(window, move |_| window.ask_earlier_room()));
            },
        );
    }

    fn ask_earlier_room(&self) {
        let Some(room) = self.imp_room() else { return };
        let button = self.imp().earlier_button.get();
        crate::dialogs::earlier_room::follow(self.upcast_ref(), room, move |busy| {
            button.set_sensitive(!busy);
        });
    }
}
