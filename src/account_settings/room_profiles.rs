//! Rooms where the user's name or avatar differs from the account profile, on the Account page.
//! A row opens "You in this room" in Room Settings, and its button restores the account profile.

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::Client;

use crate::matrix::RoomProfile;

impl super::AccountPages {
    pub(super) fn refresh_room_profiles(&self) {
        let Some(client) = self.client() else {
            return;
        };
        let stamp = self.imp().room_profiles_load.bump();
        let read = client.clone();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::own_room_profiles(&read).await },
            move |page, profiles| {
                if page.imp().room_profiles_load.is_current(stamp) {
                    page.show_room_profiles(&client, &profiles);
                }
            },
        );
    }

    /// Reloads on the user's own member events, debounced since a profile change hits every room.
    pub(super) fn follow_room_profiles(&self, client: &Client) {
        let (mut changes, guard) = crate::matrix::watch_own_member(client);
        let weak = self.downgrade();
        let watch = glib::spawn_future_local(async move {
            let _guard = guard;
            while changes.recv().await.is_some() {
                glib::timeout_future(std::time::Duration::from_millis(500)).await;
                while changes.try_recv().is_ok() {}
                let Some(page) = weak.upgrade() else {
                    return;
                };
                page.refresh_room_profiles();
            }
        });
        if let Some(old) = self.imp().room_profiles_watch.replace(Some(watch)) {
            old.abort();
        }
    }

    fn show_room_profiles(&self, client: &Client, profiles: &[RoomProfile]) {
        let imp = self.imp();
        imp.room_profiles_list.remove_all();
        for profile in profiles {
            imp.room_profiles_list
                .append(&self.room_profile_row(client, profile));
        }
        imp.room_profiles_group.set_visible(!profiles.is_empty());
    }

    fn room_profile_row(&self, client: &Client, profile: &RoomProfile) -> adw::ActionRow {
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&profile.room_name))
            .subtitle(glib::markup_escape_text(&profile_line(profile)))
            .activatable(true)
            .build();
        let shown_name = profile.name.as_deref().unwrap_or(&profile.room_name);
        let avatar = adw::Avatar::new(
            crate::appearance::metrics().avatar_space_small,
            Some(shown_name),
            true,
        );
        if let Some(url) = profile.avatar_mxc.clone() {
            crate::shell::mutual_rooms::load_mxc_avatar(&avatar, client, url);
        }
        row.add_prefix(&avatar);

        let reset = gtk::Button::from_icon_name("edit-clear-symbolic");
        reset.add_css_class("flat");
        reset.set_valign(gtk::Align::Center);
        let label = gettextrs::gettext("Use Account Profile");
        reset.set_tooltip_text(Some(&label));
        reset.update_property(&[gtk::accessible::Property::Label(&label)]);
        let (page, room_name) = (self.downgrade(), profile.room_name.clone());
        let (name, picture) = (profile.name.is_some(), profile.avatar_mxc.is_some());
        let room_id = profile.room_id.clone();
        let client_for_reset = client.clone();
        reset.connect_clicked(weak!(row, move |button| {
            let Some(page) = page.upgrade() else {
                return;
            };
            let Some(room) = client_for_reset.get_room(&room_id) else {
                return;
            };
            page.ask_reset(button, &row, room, &room_name, name, picture);
        }));
        row.add_suffix(&reset);

        let (client, room_id) = (client.clone(), profile.room_id.clone());
        row.connect_activated(move |row| {
            let (Some(room), Some(window)) = (
                client.get_room(&room_id),
                row.root().and_downcast::<gtk::Window>(),
            ) else {
                return;
            };
            let object = crate::models::RoomObject::new(&room);
            crate::room_settings::RoomSettingsWindow::default()
                .present_room_profile(&window, &object);
        });
        row
    }

    fn ask_reset(
        &self,
        button: &gtk::Button,
        row: &adw::ActionRow,
        room: matrix_sdk::Room,
        room_name: &str,
        name: bool,
        reset_avatar: bool,
    ) {
        let heading = gettextrs::gettext("Use Account Profile in This Room?");
        let body = gettextrs::gettext(
            "{room} will use your account name and picture. Your account profile won't change.",
        )
        .replace("{room}", room_name);
        let (page, button, row) = (self.downgrade(), button.downgrade(), row.downgrade());
        let room_name = room_name.to_owned();
        crate::support::widgets::ask(
            self,
            &heading,
            &body,
            &gettextrs::gettext("Use Account Profile"),
            move || {
                let (Some(page), Some(button), Some(row)) =
                    (page.upgrade(), button.upgrade(), row.upgrade())
                else {
                    return;
                };
                button.set_sensitive(false);
                let room = room.clone();
                let room_name = room_name.clone();
                crate::support::widgets::on_tokio_try(
                    &page,
                    async move { crate::matrix::reset_room_profile(&room, name, reset_avatar).await },
                    move |page, result| match result {
                        // The store keeps the old event until the sync echo arrives, so remove the
                        // row now.
                        Ok(()) => {
                            let list = &page.imp().room_profiles_list;
                            if row.parent().as_ref() == Some(list.upcast_ref()) {
                                list.remove(&row);
                            }
                            let empty = page.imp().room_profiles_list.first_child().is_none();
                            page.imp().room_profiles_group.set_visible(!empty);
                        }
                        Err(error) => {
                            tracing::warn!(%error, "failed to reset room profile");
                            button.set_sensitive(true);
                            page.toast(
                                &gettextrs::gettext("Couldn't update your profile in {room}")
                                    .replace("{room}", &room_name),
                            );
                        }
                    },
                );
            },
        );
    }
}

/// Subtitle of a room row: the user's name there, and whether the avatar there is their own.
pub(super) fn profile_line(profile: &RoomProfile) -> String {
    let mut parts = Vec::new();
    if let Some(name) = &profile.name {
        parts.push(gettextrs::gettext("Name: {name}").replace("{name}", name));
    }
    if profile.avatar_mxc.is_some() {
        parts.push(gettextrs::gettext("Custom picture"));
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::profile_line;
    use crate::matrix::RoomProfile;
    use matrix_sdk::ruma::{owned_mxc_uri, owned_room_id};

    fn profile(name: Option<&str>, reset_avatar: bool) -> RoomProfile {
        RoomProfile {
            room_id: owned_room_id!("!r:example.org"),
            room_name: "Book club".to_owned(),
            name: name.map(ToOwned::to_owned),
            avatar_mxc: reset_avatar.then(|| owned_mxc_uri!("mxc://x/p")),
        }
    }

    #[test]
    fn profile_line_names_name_picture() {
        assert_eq!(profile_line(&profile(Some("Sam"), false)), "Name: Sam");
        assert_eq!(profile_line(&profile(None, true)), "Custom picture");
        assert_eq!(
            profile_line(&profile(Some("Sam"), true)),
            "Name: Sam · Custom picture"
        );
    }
}
