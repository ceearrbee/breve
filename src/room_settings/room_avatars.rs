//! Avatars in Room Settings, for the room (gated by power levels) and for the user in this room.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gdk, gio, glib};

use super::RoomSettingsWindow;

impl RoomSettingsWindow {
    pub(super) fn show_room_avatar(
        &self,
        change: &crate::domain::profile_scope::ProfileChange,
        avatar_texture: Option<&gdk::Texture>,
    ) {
        use crate::domain::profile_scope::ProfileChange;

        let imp = self.imp();
        match change {
            ProfileChange::RoomAvatar { .. } => {
                imp.avatar.set_custom_image(avatar_texture);
                imp.has_avatar.set(true);
            }
            ProfileChange::RoomAvatarClear { .. } => {
                imp.avatar.set_custom_image(gdk::Paintable::NONE);
                imp.has_avatar.set(false);
            }
            _ => return,
        }
        imp.remove_avatar_button
            .set_visible(imp.can_edit_avatar.get() && imp.has_avatar.get());
    }

    /// Remove shows only when the room state has an avatar.
    pub(super) fn show_power_gates(&self, can_edit_avatar: bool) {
        let imp = self.imp();
        imp.can_edit_avatar.set(can_edit_avatar);
        // Hide the buttons instead of dimming them, so no control is shown that does nothing.
        imp.change_avatar_button.set_visible(can_edit_avatar);
        imp.remove_avatar_button
            .set_visible(can_edit_avatar && imp.has_avatar.get());
    }

    pub(super) fn watch_power_gates(&self, room: matrix_sdk::Room) {
        let handle = crate::support::runtime::drive(
            self,
            async move { crate::matrix::watch_power_gates(room) },
            super::RoomSettingsWindow::apply_power_gates,
        );
        self.connect_destroy(move |_| handle.abort());
    }

    /// The first answer matches the levels the pages were built from.
    pub(super) fn watch_power_levels(&self, room: matrix_sdk::Room) {
        let mut first = true;
        let handle = crate::support::runtime::drive(
            self,
            async move { crate::matrix::watch_power_levels(room) },
            move |window, _| {
                if !std::mem::take(&mut first) {
                    window.reload_gated_pages();
                }
            },
        );
        self.connect_destroy(move |_| handle.abort());
    }

    fn reload_gated_pages(&self) {
        let Some(sdk_room) = self.imp_room() else {
            return;
        };
        // A rebuild would discard text typed in a row that is waiting for Apply.
        let typing = self.typing_on_access();
        if typing {
            self.reload_access_after_typing();
        } else {
            self.load_access();
        }
        self.load_banned();
        self.load_permissions();
        self.load_capabilities(sdk_room);
        let room = self.imp().room.borrow().clone();
        if let (Some(room), false) = (room, typing) {
            self.build_moderation_page(&room);
        }
    }

    fn typing_on_access(&self) -> bool {
        let page = self.imp().access_page.get();
        gtk::prelude::GtkWindowExt::focus(self)
            .is_some_and(|focus| focus.is::<gtk::Editable>() && focus.is_ancestor(&page))
    }

    // Reloads the Access page once the focus leaves its text rows. The gates then follow a power
    // change made while the user typed.
    fn reload_access_after_typing(&self) {
        if self.imp().access_reload.borrow().is_some() {
            return;
        }
        let id = self.connect_notify_local(Some("focus-widget"), |window, _| {
            if window.typing_on_access() {
                return;
            }
            if let Some(id) = window.imp().access_reload.take() {
                window.disconnect(id);
            }
            window.load_access();
            let room = window.imp().room.borrow().clone();
            if let Some(room) = room {
                window.build_moderation_page(&room);
            }
        });
        self.imp().access_reload.replace(Some(id));
    }

    fn apply_power_gates(&self, gate: crate::matrix::PowerGates) {
        self.show_gates(super::room_page::Gates {
            name: gate.name,
            topic: gate.topic,
            avatar: gate.avatar,
        });
    }

    pub(super) fn pick_avatar(&self) {
        self.pick_cropped(
            &gettextrs::gettext("Select a room picture"),
            Self::upload_avatar,
        );
    }

    fn pick_cropped(&self, title: &str, upload: fn(&Self, &gio::File)) {
        let parent = self.root().and_downcast::<gtk::Window>();
        crate::support::files::ask_one(
            parent.as_ref(),
            title,
            &crate::support::files::Kinds::images(),
            weak!(self as window, move |chosen| {
                let then = glib::clone!(
                    #[weak]
                    window,
                    move |file: gio::File| upload(&window, &file)
                );
                crate::dialogs::crop::offer(
                    &window,
                    &chosen.gio_file(),
                    crate::domain::crop::Aspect::Square,
                    true,
                    then,
                );
            }),
        );
    }

    fn upload_avatar(&self, file: &gio::File) {
        let file = file.clone();
        crate::support::widgets::when_ready(
            self,
            async move { read_avatar(&file).await },
            |window, read| {
                let Some((data, mime, picture)) = read else {
                    window.toast_unread();
                    return;
                };
                let change = crate::domain::profile_scope::ProfileChange::RoomAvatar {
                    room: window.room_name(),
                };
                window.confirm_and_write_with(&change, Some(picture), move |room| {
                    let (data, mime) = (data.clone(), mime.clone());
                    async move { crate::matrix::set_room_avatar(&room, &mime, data).await }
                });
            },
        );
    }

    fn toast_unread(&self) {
        self.imp()
            .toasts
            .add_toast(crate::support::widgets::plain_toast(&gettextrs::gettext(
                "Breve couldn't read that file",
            )));
    }

    pub(super) fn remove_avatar(&self) {
        let change = crate::domain::profile_scope::ProfileChange::RoomAvatarClear {
            room: self.room_name(),
        };
        self.confirm_and_write(&change, |room| async move {
            crate::matrix::remove_room_avatar(&room).await
        });
    }

    pub(super) fn pick_my_avatar(&self) {
        self.pick_cropped(
            &gettextrs::gettext("Select your picture for this room"),
            Self::upload_my_avatar,
        );
    }

    fn upload_my_avatar(&self, file: &gio::File) {
        let file = file.clone();
        crate::support::widgets::when_ready(
            self,
            async move { read_avatar(&file).await },
            |window, read| {
                let Some((data, mime, picture)) = read else {
                    window.toast_unread();
                    return;
                };
                let change = crate::domain::profile_scope::ProfileChange::RoomMemberAvatar {
                    room: window.room_name(),
                };
                window.confirm_and_write_with(&change, Some(picture), move |room| {
                    let (data, mime) = (data.clone(), mime.clone());
                    async move {
                        crate::matrix::set_room_member_avatar_bytes(&room, &mime, data).await
                    }
                });
            },
        );
    }

    pub(super) fn clear_my_avatar(&self) {
        let change = crate::domain::profile_scope::ProfileChange::RoomMemberAvatarClear {
            room: self.room_name(),
        };
        self.confirm_and_write(&change, move |room| async move {
            crate::matrix::clear_room_member_avatar(&room).await
        });
    }
}

// Returns the bytes, MIME type and a capped preview of `file`, or `None` if it doesn't decode as
// an image. A huge image is refused.
async fn read_avatar(file: &gio::File) -> Option<(Vec<u8>, String, gdk::Texture)> {
    let (data, mime) = crate::support::files::read_image(file).await?;
    let avatar_texture = crate::models::texture_capped_async(data.clone(), 512).await?;
    Some((data, mime, avatar_texture))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_image_file_not_read() {
        skip_without_gtk!();
        let dir = tempfile::tempdir().expect("a folder");
        let path = dir.path().join("x.png");
        std::fs::write(&path, b"not an image").expect("a file");
        let read = glib::MainContext::default().block_on(read_avatar(&gio::File::for_path(&path)));
        assert!(read.is_none());
    }

    #[test]
    fn picture_follows_power_levels() {
        skip_without_gtk!();
        let dialog = RoomSettingsWindow::default();
        let imp = dialog.imp();
        dialog.show_power_gates(false);
        assert!(!imp.change_avatar_button.get_visible());
        assert!(!imp.remove_avatar_button.get_visible());
        dialog.show_power_gates(true);
        assert!(imp.change_avatar_button.get_visible());
        assert!(!imp.remove_avatar_button.get_visible(), "nothing to remove");
        // An avatar that failed to load can still be removed.
        imp.has_avatar.set(true);
        assert!(imp.avatar.custom_image().is_none());
        dialog.show_power_gates(true);
        assert!(imp.remove_avatar_button.get_visible());
    }

    #[test]
    fn skipped_reload_runs_after_typing() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        let entry = adw::EntryRow::new();
        let group = adw::PreferencesGroup::new();
        group.add(&entry);
        window.imp().access_page.add(&group);
        gtk::prelude::GtkWindowExt::present(&window);
        entry.grab_focus();
        assert!(window.typing_on_access());
        window.reload_access_after_typing();
        assert!(window.imp().access_reload.borrow().is_some());
        gtk::prelude::GtkWindowExt::set_focus(&window, None::<&gtk::Widget>);
        assert!(window.imp().access_reload.borrow().is_none(), "it ran");
        window.destroy();
    }
}
