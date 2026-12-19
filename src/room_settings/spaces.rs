//! Spaces group of the General page, which lists the room's parent spaces, main first.
//! Also the room's place in the buddy list: Favorite and Low Priority.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gio;

use super::RoomSettingsWindow;
use crate::matrix::{RoomSpace, RoomSpaces};
use crate::shell::room_prefs::Tag;

impl RoomSettingsWindow {
    pub(super) fn connect_spaces(&self) {
        let imp = self.imp();
        imp.receipts_row
            .connect_active_notify(weak!(self as window, move |row| {
                if window.imp().filling_place.get() {
                    return;
                }
                if let Some(room) = window.imp_room() {
                    crate::settings::set_private_receipts(
                        room.room_id().as_str(),
                        !row.is_active(),
                    );
                }
            }));
        for (row, tag) in [
            (&imp.favourite_row, Tag::Favourite),
            (&imp.low_priority_row, Tag::LowPriority),
        ] {
            row.connect_active_notify(weak!(self as window, move |row| window
                .apply_place(tag, row.is_active())));
        }
    }

    pub(super) fn load_spaces(&self, room: matrix_sdk::Room) {
        self.show_place(&room);
        let held = room.clone();
        let stamp = self.imp().spaces_load.bump();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::room_spaces(&held).await },
            move |window, spaces| {
                if window.imp().spaces_load.is_current(stamp) {
                    window.show_spaces(&room, &spaces);
                }
            },
        );
    }

    fn show_place(&self, room: &matrix_sdk::Room) {
        let imp = self.imp();
        imp.filling_place.set(true);
        let private = crate::settings::private_receipt_rooms()
            .iter()
            .any(|id| id == room.room_id().as_str());
        let shared = crate::settings::public_read_receipts();
        imp.receipts_row.set_active(shared && !private);
        // An account that doesn't share read receipts keeps every room private.
        imp.receipts_row.set_sensitive(shared);
        imp.favourite_row.set_active(room.is_favourite());
        imp.low_priority_row.set_active(room.is_low_priority());
        imp.filling_place.set(false);
    }

    fn apply_place(&self, tag: Tag, on: bool) {
        let imp = self.imp();
        if imp.filling_place.get() {
            return;
        }
        let Some(room) = self.imp_room() else {
            return;
        };
        // Favorite and Low Priority exclude each other.
        if on {
            imp.filling_place.set(true);
            match tag {
                Tag::Favourite => imp.low_priority_row.set_active(false),
                Tag::LowPriority => imp.favourite_row.set_active(false),
            }
            imp.filling_place.set(false);
        }
        crate::shell::room_prefs::set_tag(self, room, tag, on, |window, (favourite, low)| {
            let imp = window.imp();
            imp.filling_place.set(true);
            imp.favourite_row.set_active(favourite);
            imp.low_priority_row.set_active(low);
            imp.filling_place.set(false);
        });
    }

    fn show_spaces(&self, room: &matrix_sdk::Room, spaces: &RoomSpaces) {
        let imp = self.imp();
        for row in imp.space_rows.take() {
            imp.spaces_group.remove(&row);
        }
        imp.spaces_group.set_visible(true);
        imp.spaces_group.set_description(
            spaces
                .spaces
                .is_empty()
                .then(|| gettextrs::gettext("Not in any space."))
                .as_deref(),
        );
        let mut rows: Vec<gtk::Widget> = Vec::new();
        for space in &spaces.spaces {
            rows.push(self.parent_space_row(space, spaces.can_set_main).upcast());
        }
        let add = adw::ButtonRow::builder()
            .title(gettextrs::gettext("Add to Space…"))
            .start_icon_name("list-add-symbolic")
            .build();
        let room = room.clone();
        add.connect_activated(weak!(self as window, move |_| window.pick_space(&room)));
        rows.push(add.upcast());
        for row in &rows {
            imp.spaces_group.add(row);
        }
        imp.space_rows.replace(rows);
    }

    fn parent_space_row(&self, space: &RoomSpace, can_set_main: bool) -> adw::ActionRow {
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&space.name))
            .build();
        if space.main {
            row.set_subtitle(&gettextrs::gettext("Main space"));
        }
        let can_main = can_set_main && !space.main;
        if !can_main && !space.can_remove {
            return row;
        }
        let menu = gio::Menu::new();
        if can_main {
            menu.append(
                Some(&gettextrs::gettext("Make _Main Space")),
                Some("space.main"),
            );
        }
        if space.can_remove {
            menu.append(
                Some(&gettextrs::gettext("_Remove from Space…")),
                Some("space.remove"),
            );
        }
        let group = gio::SimpleActionGroup::new();
        let main = gio::SimpleAction::new("main", None);
        let id = space.id.clone();
        main.connect_activate(weak!(self as window, move |_, _| window.make_main(&id)));
        group.add_action(&main);
        let remove = gio::SimpleAction::new("remove", None);
        let (id, name) = (space.id.clone(), space.name.clone());
        remove.connect_activate(weak!(self as window, move |_, _| window
            .confirm_leave_space_list(&id, &name)));
        group.add_action(&remove);
        let button = gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .valign(gtk::Align::Center)
            .menu_model(&menu)
            .css_classes(["flat"])
            .build();
        crate::support::widgets::name_control(
            &button,
            &gettextrs::gettext("Menu for {space}").replace("{space}", &space.name),
        );
        button.insert_action_group("space", Some(&group));
        row.add_suffix(&button);
        row
    }

    fn reload_spaces(&self) {
        if let Some(room) = self.imp_room() {
            self.load_spaces(room);
        }
    }

    fn make_main(&self, space_id: &str) {
        let Some(room) = self.imp_room() else {
            return;
        };
        let id = space_id.to_owned();
        crate::moderation::write_then(
            self,
            gettextrs::gettext("Breve can't change this room setting."),
            async move { crate::matrix::set_main_space(&room, &id).await },
            Self::reload_spaces,
        );
    }

    fn confirm_leave_space_list(&self, space_id: &str, name: &str) {
        let Some(room) = self.imp_room() else {
            return;
        };
        let space_id = space_id.to_owned();
        crate::support::widgets::confirm(
            self,
            &gettextrs::gettext("Remove this room from {space}?").replace("{space}", name),
            &gettextrs::gettext(
                "The room and its members stay. The space no longer lists the room.",
            ),
            &gettextrs::gettext("Remove"),
            weak!(self as window, move || {
                let (room, space_id) = (room.clone(), space_id.clone());
                crate::moderation::write_then(
                    &window,
                    gettextrs::gettext("Breve can't change this space."),
                    async move {
                        let Ok(space) = matrix_sdk::ruma::RoomId::parse(&space_id) else {
                            return Err("The space ID isn't valid.".to_owned());
                        };
                        crate::matrix::remove_room_from_space(
                            &room.client(),
                            &space,
                            room.room_id(),
                        )
                        .await
                    },
                    Self::reload_spaces,
                );
            }),
        );
    }

    // Lists only spaces the user can change.
    fn pick_space(&self, room: &matrix_sdk::Room) {
        let room = room.clone();
        let window = self.downgrade();
        let on_pick: std::rc::Rc<dyn Fn(String)> = std::rc::Rc::new(move |space_id: String| {
            let Some(window) = window.upgrade() else {
                return;
            };
            let room = room.clone();
            crate::moderation::write_then(
                &window,
                gettextrs::gettext("Breve can't change this space."),
                async move {
                    let space = matrix_sdk::ruma::RoomId::parse(&space_id)
                        .map_err(|error| error.to_string())?;
                    crate::matrix::add_to_space_synced(&room.client(), &space, room.room_id())
                        .await
                        .map_err(|error| error.to_string())
                },
                Self::reload_spaces,
            );
        });
        let Some(room) = self.imp_room() else {
            return;
        };
        crate::new_conversation::present_space_picker(
            self,
            room,
            &gettextrs::gettext("Add to Space"),
            &on_pick,
        );
    }
}

#[cfg(test)]
mod tests {
    use adw::subclass::prelude::*;
    use gtk::prelude::*;

    use super::RoomSettingsWindow;

    #[test]
    fn plain_room_shows_place_group() {
        skip_without_gtk!();
        let runtime = crate::test_support::current_runtime();
        let (_server, room) = runtime.block_on(async {
            let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
            let room = crate::test_support::mock_joined_room(
                &server,
                matrix_sdk::ruma::room_id!("!room:example.org"),
            )
            .await;
            (server, room)
        });
        assert!(!room.is_space());
        let window = RoomSettingsWindow::default();
        window.show_place(&room);
        assert!(window.imp().place_group.get_visible());
        window.destroy();
    }
}
