//! "You in this room" on the General page shows the user's per-room name and avatar, power level,
//! and what it allows. Every profile write goes through [`RoomSettingsWindow::confirm_and_write`].

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gdk;

use super::head::Load;
use super::{RoomObject, RoomSettingsWindow};

impl RoomSettingsWindow {
    pub(crate) fn present_room_profile(&self, parent: &impl IsA<gtk::Widget>, room: &RoomObject) {
        let shown = self.open(parent, room);
        shown.select_page(&shown.imp().room_page.get());
    }

    pub(super) fn connect_profile_page(&self) {
        let imp = self.imp();
        imp.my_nick_row
            .connect_apply(weak!(self as window, move |row| window.apply_my_nick(&row.text())));
        imp.my_avatar_change_button
            .connect_clicked(weak!(self as window, move |_| window.pick_my_avatar()));
        imp.my_avatar_clear_button
            .connect_clicked(weak!(self as window, move |_| window.clear_my_avatar()));
    }

    pub(super) fn load_capabilities(&self, room: matrix_sdk::Room) {
        self.set_profile_load(&Load::Pending);
        let again = room.clone();
        crate::support::widgets::on_tokio(
            self,
            async move { crate::matrix::my_capabilities(&room).await },
            move |window, caps| match caps.unwrap_or_default() {
                Some(caps) => {
                    window.set_capabilities(&caps);
                    window.set_profile_load(&Load::Done);
                }
                // An unknown level isn't level 0. The page says so and shows no marks.
                None => window.set_profile_failed(again),
            },
        );
    }

    fn set_profile_failed(&self, room: matrix_sdk::Room) {
        let load = Load::Failed(gettextrs::gettext(
            "Breve couldn't read your power level in this room.",
        ));
        let imp = self.imp();
        imp.caps_group.set_visible(super::head::rows_show(&load));
        if let Some(head) = imp.profile_head.get() {
            let window = self.downgrade();
            head.set(&load, true, move || {
                if let Some(window) = window.upgrade() {
                    window.load_capabilities(room.clone());
                }
            });
        }
    }

    fn set_profile_load(&self, load: &Load) {
        let imp = self.imp();
        imp.caps_group.set_visible(super::head::rows_show(load));
        if let Some(head) = imp.profile_head.get() {
            head.set(load, true, || {});
        }
    }

    pub(super) fn room_name(&self) -> String {
        self.imp()
            .room
            .borrow()
            .as_ref()
            .map(RoomObject::display_name)
            .unwrap_or_default()
    }

    pub(super) fn confirm_and_write<F, Fut, E>(
        &self,
        change: &crate::domain::profile_scope::ProfileChange,
        op: F,
    ) where
        F: Fn(matrix_sdk::Room) -> Fut + 'static,
        Fut: std::future::Future<Output = Result<(), E>> + Send + 'static,
        E: std::fmt::Display + Send + 'static,
    {
        self.confirm_and_write_with(change, None, op);
    }

    pub(super) fn confirm_and_write_with<F, Fut, E>(
        &self,
        change: &crate::domain::profile_scope::ProfileChange,
        avatar_texture: Option<gdk::Texture>,
        op: F,
    ) where
        F: Fn(matrix_sdk::Room) -> Fut + 'static,
        Fut: std::future::Future<Output = Result<(), E>> + Send + 'static,
        E: std::fmt::Display + Send + 'static,
    {
        let confirmed = change.clone();
        let shown = avatar_texture.clone();
        let write = weak!(self as window, move || window.write_profile(
            confirmed.clone(),
            shown.clone(),
            &op
        ));
        let Some(picture) = avatar_texture else {
            crate::chat::confirm_profile_change_on(self, change, write);
            return;
        };
        let wording = crate::domain::profile_scope::confirmation(change);
        let dialog = crate::support::widgets::confirm_dialog(
            &wording.heading,
            &wording.body,
            &wording.confirm,
            adw::ResponseAppearance::Suggested,
            write,
        );
        let avatar = adw::Avatar::new(96, Some(&self.room_name()), true);
        avatar.set_custom_image(Some(&picture));
        dialog.set_extra_child(Some(&avatar));
        dialog.present(Some(self));
    }

    // A failure shows a toast. Without it, the user would think the change was saved.
    fn write_profile<F, Fut, E>(
        &self,
        change: crate::domain::profile_scope::ProfileChange,
        avatar_texture: Option<gdk::Texture>,
        op: &F,
    ) where
        F: Fn(matrix_sdk::Room) -> Fut + 'static,
        Fut: std::future::Future<Output = Result<(), E>> + Send + 'static,
        E: std::fmt::Display + Send + 'static,
    {
        let Some(room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        let future = op(room);
        let window = self.downgrade();
        glib::spawn_future_local(async move {
            let result = crate::support::runtime::spawn_tokio(future)
                .await
                .map_err(|panicked| panicked.to_string())
                .and_then(|done| done.map_err(|error| error.to_string()));
            // Emit the signal even if this window closed during the write.
            match &result {
                Ok(()) => crate::application::emit(crate::application::Signal::Profile),
                Err(error) => tracing::warn!(%error, "room profile write failed"),
            }
            let Some(window) = window.upgrade() else {
                // The window closed during the write. A failure still shows a toast.
                if let Err(error) = &result {
                    crate::support::toast::toast_in_active_window(
                        &crate::domain::profile_scope::failure(error),
                    );
                }
                return;
            };
            let message = match result {
                Ok(()) => {
                    window.show_room_avatar(&change, avatar_texture.as_ref());
                    crate::domain::profile_scope::receipt(&change)
                }
                Err(error) => crate::domain::profile_scope::failure(&error),
            };
            window
                .imp()
                .toasts
                .add_toast(crate::support::widgets::plain_toast(&message));
        });
    }

    // An empty value removes the name for this room. The account profile doesn't change.
    fn apply_my_nick(&self, nick: &str) {
        use crate::domain::profile_scope::ProfileChange;

        let nick = nick.trim().to_owned();
        let room = self.room_name();
        let change = if nick.is_empty() {
            ProfileChange::RoomNameClear { room }
        } else {
            ProfileChange::RoomName {
                room,
                name: nick.clone(),
            }
        };
        self.confirm_and_write(&change, move |room| {
            let nick = nick.clone();
            async move {
                if nick.is_empty() {
                    crate::matrix::clear_room_nick(&room).await
                } else {
                    crate::matrix::set_room_nick(&room, &nick).await
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_power_on_general_page() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        let imp = window.imp();
        assert_eq!(imp.my_nick_row.title(), "Display name");
        for widget in [
            imp.my_nick_row.upcast_ref::<gtk::Widget>(),
            imp.caps_group.upcast_ref(),
        ] {
            let on_general = widget
                .ancestor(adw::PreferencesPage::static_type())
                .is_some_and(|page| page == *imp.room_page.upcast_ref::<gtk::Widget>());
            assert!(on_general);
        }
    }

    #[test]
    fn power_level_waits_for_load() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        window.set_profile_load(&Load::Pending);
        assert!(!window.imp().caps_group.get_visible());
        window.set_profile_load(&Load::Done);
        assert!(window.imp().caps_group.get_visible());
    }
}
