//! Per-room event visibility on the Reading page, stored on this device.
//! Choices go through [`crate::settings::set_room_event_choice`] and the open room follows changes.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::RoomSettingsWindow;
use crate::models::{RoomEventChoices, RoomObject};
use crate::settings::{RoomEventChoice, StoredChoice};

// Must match the text on the Conversations page of Settings.
fn row_text(at: usize) -> (String, String) {
    match at {
        0 => (gettextrs::gettext("Joins"), String::new()),
        1 => (
            gettextrs::gettext("Departures"),
            gettextrs::gettext("Someone left or was removed"),
        ),
        2 => (
            gettextrs::gettext("Invites"),
            gettextrs::gettext("An invite or a request to join"),
        ),
        3 => (gettextrs::gettext("Bans"), String::new()),
        4 => (
            gettextrs::gettext("Name and picture changes"),
            String::new(),
        ),
        _ => (
            gettextrs::gettext("Other room events"),
            gettextrs::gettext("A change to the room topic, name or widgets"),
        ),
    }
}

fn choice_label(choice: RoomEventChoice) -> String {
    match choice {
        RoomEventChoice::Default => gettextrs::gettext("Default"),
        RoomEventChoice::Show => gettextrs::gettext("Show"),
        RoomEventChoice::Hide => gettextrs::gettext("Hide"),
    }
}

fn room_to_write(populating: bool, room: Option<String>) -> Option<String> {
    room.filter(|_| !populating)
}

impl RoomSettingsWindow {
    pub(super) fn build_event_rows(&self) {
        let imp = self.imp();
        let open = adw::SwitchRow::builder()
            .title(gettextrs::gettext("Show each room event in full"))
            .subtitle(gettextrs::gettext(
                "Use the arrow above room events in the timeline to hide them",
            ))
            .build();
        open.connect_active_notify(weak!(self as window, move |row| {
            window.sync_choice_rows(row.is_active());
            window.apply_events_open(row.is_active());
        }));
        imp.event_choices_group.add(&open);
        imp.event_open_row.replace(Some(open));
        let mut rows = Vec::new();
        for (at, class) in RoomEventChoices::CLASSES.into_iter().enumerate() {
            let names = gtk::StringList::new(&[]);
            for choice in RoomEventChoice::ALL {
                names.append(&choice_label(*choice));
            }
            let (title, subtitle) = row_text(at);
            let row = adw::ComboRow::builder()
                .title(title)
                .subtitle(subtitle)
                .model(&names)
                .build();
            row.connect_selected_notify(weak!(self as window, move |row| window
                .apply_event_choice(class, row.selected())));
            imp.event_choices_group.add(&row);
            rows.push((class, row));
        }
        imp.event_rows.replace(rows);
        let watch = crate::settings::connect_changed(
            "room-settings-events",
            crate::settings::ROOM_EVENT_KEYS,
            weak!(self as window, move |_| {
                let room = window.imp().room.borrow().as_ref().map(RoomObject::room_id);
                if let Some(room) = room {
                    window.show_event_choices(&room);
                }
                window.refresh_room_events();
            }),
        );
        imp.event_watch.replace(watch);
    }

    pub(super) fn show_event_choices(&self, room_id: &str) {
        let imp = self.imp();
        let was = imp.populating.replace(true);
        if let Some(open) = imp.event_open_row.borrow().as_ref() {
            open.set_active(crate::settings::room_event_view(room_id).open);
        }
        for (class, row) in imp.event_rows.borrow().iter() {
            row.set_selected(crate::settings::room_event_choice(room_id, *class).index());
        }
        imp.populating.set(was);
    }

    // Choices have no effect while the switch shows every event, so the rows are disabled.
    fn sync_choice_rows(&self, open: bool) {
        for (_, row) in self.imp().event_rows.borrow().iter() {
            row.set_sensitive(!open);
        }
    }

    fn event_room(&self) -> Option<String> {
        let imp = self.imp();
        let room = imp.room.borrow().as_ref().map(RoomObject::room_id);
        room_to_write(imp.populating.get(), room)
    }

    fn apply_events_open(&self, open: bool) {
        if let Some(room) = self.event_room() {
            crate::settings::set_room_events_open(&room, open);
            self.refresh_room_events();
        }
    }

    fn apply_event_choice(&self, class: u8, position: u32) {
        if let Some(room) = self.event_room() {
            let choice = RoomEventChoice::at(position).unwrap_or_default();
            crate::settings::set_room_event_choice(&room, class, choice);
            self.refresh_room_events();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn combo_rows(window: &RoomSettingsWindow) -> Vec<adw::ComboRow> {
        window
            .imp()
            .event_rows
            .borrow()
            .iter()
            .map(|(_, row)| row.clone())
            .collect()
    }

    fn entries(row: &adw::ComboRow) -> Vec<String> {
        let model = row.model().expect("a model");
        crate::support::list_model::items::<gtk::StringObject>(&model)
            .map(|entry| entry.string().to_string())
            .collect()
    }

    #[test]
    fn reading_page_choice_per_class() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        let rows = combo_rows(&window);
        assert_eq!(rows.len(), RoomEventChoices::CLASSES.len());
        let open = window
            .imp()
            .event_open_row
            .borrow()
            .clone()
            .expect("the switch");
        assert!(open.is_ancestor(&*window.imp().event_choices_group));
        let titles: Vec<String> = rows.iter().map(|row| row.title().to_string()).collect();
        assert_eq!(
            titles,
            [
                "Joins",
                "Departures",
                "Invites",
                "Bans",
                "Name and picture changes",
                "Other room events"
            ]
        );
        for row in &rows {
            assert_eq!(entries(row), ["Default", "Show", "Hide"]);
            assert_eq!(row.selected(), 0, "starts at Default");
            assert!(
                row.is_ancestor(&*window.imp().event_choices_group),
                "row in group"
            );
        }
    }

    #[test]
    fn filling_rows_writes_nothing() {
        let room = || Some("!room:example.org".to_owned());
        assert_eq!(room_to_write(true, room()), None, "filling the rows");
        assert_eq!(room_to_write(false, room()), room(), "the user chose");
        assert_eq!(room_to_write(false, None), None, "no room");
        assert_eq!(room_to_write(true, None), None);
    }

    #[test]
    fn choices_follow_switch() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        let open = window
            .imp()
            .event_open_row
            .borrow()
            .clone()
            .expect("the switch");
        window.imp().populating.set(true);
        for active in [true, false] {
            open.set_active(active);
            for row in combo_rows(&window) {
                assert_eq!(row.is_sensitive(), !active, "switch on: {active}");
            }
        }
    }

    #[test]
    fn showing_choices_restores_populating_flag() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        window.imp().populating.set(true);
        window.show_event_choices("!room:example.org");
        assert!(window.imp().populating.get(), "an outer fill stays");
        window.imp().populating.set(false);
        let rows = combo_rows(&window);
        assert!(!rows.is_empty());
        for row in &rows {
            row.set_selected(2);
        }
        window.show_event_choices("!room:example.org");
        assert!(!window.imp().populating.get(), "the flag is restored");
        for row in &rows {
            assert_eq!(row.selected(), 0);
        }
    }
}
