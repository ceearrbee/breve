//! Reading page of Room Settings: event visibility, recent events and link previews.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::RoomSettingsWindow;
use crate::models::RoomObject;
use crate::settings::RoomEventView;

/// Returns the room events from the rows already loaded. Sends no request.
pub(crate) type RoomEventsSource = std::rc::Rc<dyn Fn(RoomEventView) -> Vec<(String, String)>>;

impl RoomSettingsWindow {
    /// A second call replaces the first list. An empty list hides the group.
    pub(crate) fn set_room_events(&self, events: Vec<(String, String)>) {
        let imp = self.imp();
        imp.room_events_group.set_visible(!events.is_empty());
        // Keep a copy for a window that takes over a second open.
        imp.room_events.replace(events.clone());
        self.refresh_sidebar();
        if let Some(old) = imp.room_events_list.take() {
            imp.room_events_group.remove(&old);
        }
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .build();
        list.add_css_class("boxed-list");
        imp.room_events_group.add(&list);
        imp.room_events_list.replace(Some(list.clone()));
        // Paged: a large room can hold thousands of events.
        let newest_first: Vec<(String, String)> = events.into_iter().rev().collect();
        crate::support::paged::append_paged(
            &list,
            std::rc::Rc::new(newest_first),
            &gettextrs::gettext("Show Older Room Events"),
            std::rc::Rc::new(|(text, time): &(String, String)| room_event_row(text, time)),
        );
    }

    pub(crate) fn set_room_events_source(&self, source: RoomEventsSource) {
        self.imp().room_events_source.replace(Some(source));
        self.refresh_room_events();
    }

    /// Holds `chat` only weakly.
    pub(crate) fn set_room_events_from(&self, chat: &crate::chat::ChatView) {
        let chat = chat.downgrade();
        self.set_room_events_source(std::rc::Rc::new(move |view: RoomEventView| {
            chat.upgrade()
                .map(|chat| chat.room_events_for(view.open, view.choices))
                .unwrap_or_default()
        }));
    }

    pub(super) fn refresh_room_events(&self) {
        let imp = self.imp();
        let source = imp.room_events_source.borrow().clone();
        let Some(source) = source else {
            return;
        };
        let view = imp
            .room
            .borrow()
            .as_ref()
            .map(RoomObject::room_id)
            .filter(|id| !id.is_empty())
            .map(|id| crate::settings::room_event_view(&id))
            .unwrap_or_default();
        self.set_room_events(source(view));
    }
}

fn room_event_row(text: &str, time: &str) -> gtk::Widget {
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(text))
        .build();
    if !time.is_empty() {
        let stamp = gtk::Label::builder()
            .label(time)
            .valign(gtk::Align::Center)
            .build();
        stamp.add_css_class("dimmed");
        stamp.add_css_class("caption");
        row.add_suffix(&stamp);
    }
    row.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action_rows(widget: &gtk::Widget) -> Vec<adw::ActionRow> {
        let mut found = Vec::new();
        let mut child = widget.first_child();
        while let Some(next) = child {
            if let Some(row) = next.downcast_ref::<adw::ActionRow>() {
                found.push(row.clone());
            } else {
                found.extend(action_rows(&next));
            }
            child = next.next_sibling();
        }
        found
    }

    #[test]
    fn room_events_paged() {
        skip_without_gtk!();
        let dialog = RoomSettingsWindow::default();
        let events: Vec<(String, String)> = (0..crate::domain::paging::PAGE * 3)
            .map(|n| (format!("event {n}"), String::new()))
            .collect();
        let newest = format!("event {}", events.len() - 1);
        dialog.set_room_events(events);
        let rows = action_rows(dialog.imp().room_events_group.upcast_ref());
        assert_eq!(rows.len(), crate::domain::paging::PAGE);
        assert_eq!(rows[0].title(), newest);
    }

    #[test]
    fn refresh_replaces_room_events() {
        skip_without_gtk!();
        let dialog = RoomSettingsWindow::default();
        let room: RoomObject = glib::Object::builder()
            .property("room-id", "!room:example.org")
            .build();
        dialog.imp().room.replace(Some(room));
        let hidden = std::rc::Rc::new(std::cell::Cell::new(true));
        let source: RoomEventsSource = {
            let hidden = hidden.clone();
            std::rc::Rc::new(move |view: RoomEventView| {
                assert_eq!(view, crate::settings::room_event_view("!room:example.org"));
                if hidden.get() {
                    vec![("Ana joined".to_owned(), "12:00".to_owned())]
                } else {
                    Vec::new()
                }
            })
        };
        let titles = |dialog: &RoomSettingsWindow| -> Vec<String> {
            action_rows(dialog.imp().room_events_group.upcast_ref())
                .iter()
                .map(|row| row.title().to_string())
                .collect()
        };
        dialog.set_room_events(vec![("old".to_owned(), String::new())]);
        dialog.set_room_events_source(source);
        assert_eq!(titles(&dialog), ["Ana joined"], "old list gone");
        dialog.refresh_room_events();
        assert_eq!(titles(&dialog), ["Ana joined"], "no new row");
        hidden.set(false);
        dialog.refresh_room_events();
        assert!(titles(&dialog).is_empty());
        assert!(!dialog.imp().room_events_group.is_visible());
    }
}
