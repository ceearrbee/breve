//! Room page of Room Settings.
//! A field the user can't change shows as text.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::head::Load;
use super::{RoomObject, RoomSettingsWindow};
use crate::matrix::RoomDetails;

type RowAction<'a> = (&'a adw::ActionRow, fn(&RoomSettingsWindow));

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Gates {
    pub name: bool,
    pub topic: bool,
    pub avatar: bool,
}

impl Gates {
    pub(super) fn of(details: &RoomDetails) -> Self {
        Self {
            name: details.can_edit_name,
            topic: details.can_edit_topic,
            avatar: details.can_edit_avatar,
        }
    }

    pub(super) fn any(self) -> bool {
        self.name || self.topic || self.avatar
    }
}

pub(super) fn field_text(value: &str, empty: &str) -> String {
    let value = value.trim();
    if value.is_empty() {
        empty.to_owned()
    } else {
        value.to_owned()
    }
}

pub(super) fn encryption_text(encrypted: Option<bool>) -> Option<String> {
    encrypted.map(|on| {
        if on {
            gettextrs::gettext("On")
        } else {
            gettextrs::gettext("Off")
        }
    })
}

impl RoomSettingsWindow {
    pub(super) fn connect_room_page(&self) {
        self.connect_spaces();
        let imp = self.imp();
        imp.name_row
            .connect_apply(weak!(self as window, move |row| window.apply_name(&row.text())));
        imp.topic_row
            .connect_apply(weak!(self as window, move |row| window.apply_topic(&row.text())));
        // Aliases are edited on the Access page, next to the other aliases and the directory.
        imp.main_alias_text.set_activatable(true);
        imp.main_alias_text
            .add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        imp.main_alias_text
            .connect_activated(weak!(self as window, move |_| window
                .select_page(&window.imp().access_page.get())));
        imp.encryption_row
            .connect_activated(weak!(self as window, move |_| window
                .select_page(&window.imp().access_page.get())));
        let rows: [RowAction<'_>; 4] = [
            (&*imp.export_row, Self::export_conversation),
            (&*imp.report_row, Self::report_room),
            (&*imp.leave_row, Self::confirm_leave),
            (&*imp.forget_row, Self::forget),
        ];
        for (row, run) in rows {
            row.connect_activated(weak!(self as window, move |_| run(&window)));
        }
    }

    /// A failure shows the reason on the page, with Try Again. Blank fields would look like a room
    /// with no settings.
    pub(super) fn load_details(&self, sdk_room: matrix_sdk::Room) {
        self.set_room_load(&Load::Pending);
        self.load_required(&sdk_room, &super::head::ROOM_TYPES, |imp| {
            imp.room_head.get()
        });
        self.load_spaces(sdk_room.clone());
        let room = sdk_room.clone();
        crate::support::widgets::on_tokio_try(
            self,
            async move { crate::matrix::load_room_details(&room).await },
            move |window, loaded| match loaded {
                Ok(details) => window.populate(&details),
                Err(error) => {
                    tracing::warn!(%error, "failed to load room settings");
                    window.set_room_load(&Load::Failed(error.to_string()));
                    window.imp().retry_room.replace(Some(sdk_room));
                }
            },
        );
    }

    fn set_room_load(&self, load: &Load) {
        let imp = self.imp();
        let rows = super::head::rows_show(load);
        imp.name_group.set_visible(rows);
        imp.about_group.set_visible(rows);
        imp.room_loaded.set(rows);
        if let Some(head) = imp.room_head.get() {
            let window = self.downgrade();
            head.set(load, imp.gates.get().any(), move || {
                let Some(window) = window.upgrade() else {
                    return;
                };
                let room = window.imp().retry_room.take();
                if let Some(room) = room {
                    window.load_details(room);
                }
            });
        }
    }

    fn populate(&self, details: &RoomDetails) {
        let imp = self.imp();
        imp.populating.set(true);
        imp.name_row.set_text(&details.name);
        imp.topic_row.set_text(&details.topic);
        // This shows the canonical alias, while the room ID has its own row.
        imp.main_alias_text.set_subtitle(&field_text(
            details.alias.as_deref().unwrap_or_default(),
            &gettextrs::gettext("No address"),
        ));
        imp.room_id_row.set_subtitle(&details.room_id);
        imp.members_row.set_subtitle(&crate::matrix::members_line(
            details.member_count,
            details.service_count,
        ));
        // Show nothing for a state that didn't load.
        let encryption = encryption_text(details.encrypted);
        imp.encryption_row.set_visible(encryption.is_some());
        imp.encryption_row
            .set_subtitle(&encryption.unwrap_or_default());
        // This shows the homeserver's retention, while the Archive shows what this device holds.
        imp.retention_row
            .set_subtitle(&crate::matrix::retention_line(details.retention));
        imp.retention_row.set_visible(details.retention.is_some());
        if let Some(button) = imp
            .notif_buttons()
            .get(usize::try_from(details.notif_mode.index()).unwrap_or(0))
        {
            button.set_active(true);
        }
        self.show_zoom(&details.room_id);
        imp.has_avatar.set(details.has_avatar);
        self.show_gates(Gates::of(details));
        imp.moderation_shown.set(details.can_ban);
        for group in imp.moderation_groups.borrow().iter() {
            group.set_visible(details.can_ban);
        }
        self.permit_bot_health(details.can_ban);
        self.refresh_sidebar();
        self.load_banned();
        self.load_bridges();
        self.set_room_load(&Load::Done);
        imp.populating.set(false);
    }

    fn load_bridges(&self) {
        let Some(room) = self.imp_room() else { return };
        let ask = crate::settings::DIRECTORY_FIND_BRIDGES.get();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::room_bridges(&room, ask).await },
            |window, names| {
                let row = &window.imp().bridges_row;
                row.set_visible(!names.is_empty());
                row.set_subtitle(&crate::matrix::bridges_line(&names));
            },
        );
    }

    pub(super) fn show_gates(&self, gates: Gates) {
        let imp = self.imp();
        imp.gates.set(gates);
        let fields = [
            (
                &imp.name_row,
                &imp.name_text,
                gates.name,
                gettextrs::gettext("No name"),
            ),
            (
                &imp.topic_row,
                &imp.topic_text,
                gates.topic,
                gettextrs::gettext("No topic"),
            ),
        ];
        for (entry, text, can, empty) in fields {
            entry.set_visible(can);
            text.set_visible(!can);
            text.set_subtitle(&field_text(&entry.text(), &empty));
        }
        self.show_power_gates(gates.avatar);
        if imp.room_loaded.get() {
            self.set_room_load(&Load::Done);
        }
    }

    fn apply_name(&self, name: &str) {
        let name = name.to_owned();
        self.with_room(
            move |room| async move { crate::matrix::set_room_name(&room, name).await },
            |window, room| {
                window
                    .imp()
                    .name_row
                    .set_text(&room.name().unwrap_or_default());
            },
        );
    }

    fn apply_topic(&self, topic: &str) {
        let topic = topic.to_owned();
        self.with_room(
            move |room| async move { crate::matrix::set_room_topic(&room, &topic).await },
            |window, room| {
                window
                    .imp()
                    .topic_row
                    .set_text(&room.topic().unwrap_or_default());
            },
        );
    }

    fn report_room(&self) {
        let kind = self
            .imp()
            .room
            .borrow()
            .as_ref()
            .map(crate::shell::leave::LeaveKind::of);
        let room = self.imp().room.borrow().as_ref().and_then(RoomObject::room);
        if let (Some(room), Some(kind)) = (room, kind) {
            let name = room.name().unwrap_or_else(|| room.room_id().to_string());
            crate::moderation::report::report(
                self,
                crate::moderation::report::Target::Room(room, kind),
                &name,
            );
        }
    }

    fn export_conversation(&self) {
        let room = self.imp().room.borrow().clone();
        if let Some((sdk_room, name)) = room
            .as_ref()
            .and_then(|room| room.room().map(|sdk| (sdk, room.display_name())))
        {
            crate::dialogs::room_export::present(self, &sdk_room, &name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gates_any_true_one_gate() {
        assert!(!Gates::default().any());
        for gates in [
            Gates {
                name: true,
                ..Gates::default()
            },
            Gates {
                avatar: true,
                ..Gates::default()
            },
        ] {
            assert!(gates.any(), "{gates:?}");
        }
    }

    // An alias-only editor sees the read-only banner, as the page edits no address.
    #[test]
    fn general_page_ignores_alias_power() {
        use matrix_sdk::ruma::events::StateEventType;
        assert!(!super::super::head::ROOM_TYPES.contains(&StateEventType::RoomCanonicalAlias));
        // Every field a power level can open, so a new one must join this literal.
        let details = RoomDetails {
            name: String::new(),
            topic: String::new(),
            alias: Some("#room:example.org".to_owned()),
            room_id: "!room:example.org".to_owned(),
            member_count: 1,
            service_count: None,
            can_edit_name: false,
            can_edit_topic: false,
            notif_mode: crate::matrix::NotifMode::Default,
            encrypted: None,
            can_ban: true,
            can_edit_avatar: false,
            has_avatar: false,
            retention: None,
        };
        assert!(!Gates::of(&details).any(), "the banner shows");
    }

    #[test]
    fn empty_field_shows_placeholder() {
        assert_eq!(field_text("", "No topic"), "No topic");
        assert_eq!(field_text("  \n", "No topic"), "No topic");
        assert_eq!(field_text(" Apple ", "No name"), "Apple");
    }

    #[test]
    fn unknown_encryption_shows_nothing() {
        assert_eq!(encryption_text(None), None);
        assert_eq!(encryption_text(Some(true)).as_deref(), Some("On"));
        assert_eq!(encryption_text(Some(false)).as_deref(), Some("Off"));
    }

    #[test]
    fn read_only_field_is_text() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        let imp = window.imp();
        imp.topic_row.set_text("Fruit");
        window.show_gates(Gates {
            name: true,
            ..Gates::default()
        });
        assert!(imp.name_row.get_visible());
        assert!(!imp.name_text.get_visible());
        assert!(!imp.topic_row.get_visible());
        assert!(imp.topic_text.get_visible());
        assert_eq!(imp.topic_text.subtitle().as_deref(), Some("Fruit"));
        assert!(!imp.change_avatar_button.get_visible());
    }

    #[test]
    fn fields_wait_for_load() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        let imp = window.imp();
        window.set_room_load(&Load::Pending);
        assert!(!imp.name_group.get_visible());
        window.set_room_load(&Load::Failed("no answer".to_owned()));
        assert!(!imp.about_group.get_visible());
        window.set_room_load(&Load::Done);
        assert!(imp.name_group.get_visible() && imp.about_group.get_visible());
    }
}
