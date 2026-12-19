//! Saved Messages window (name menu), one row per saved message.
//! The first line shows only when the event cache has it.

use adw::prelude::*;
use matrix_sdk::Client;

use super::Saved;
use crate::new_conversation::{form_window, set_page};

pub(crate) fn present(parent: &impl IsA<gtk::Widget>, client: &Client) {
    let window = form_window(&gettextrs::gettext("Saved Messages"));
    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::new();
    page.add(&group);
    set_page(&window, &page);
    let saved = super::list();
    if saved.is_empty() {
        group.add(&crate::support::widgets::note_row(&gettextrs::gettext(
            "No saved messages. Select Add to Saved Messages in a message's menu.",
        )));
    }
    add_page(&window, &group, client, std::rc::Rc::new(saved), 0);
    window.present(Some(parent));
}

// Rows per page. Each row reads the event cache once, and only opened pages cost reads.
const PAGE: usize = 50;

fn page_end(from: usize, total: usize) -> usize {
    from.saturating_add(PAGE).min(total)
}

fn add_page(
    window: &adw::Dialog,
    group: &adw::PreferencesGroup,
    client: &Client,
    saved: std::rc::Rc<Vec<Saved>>,
    from: usize,
) -> Option<adw::ActionRow> {
    let end = page_end(from, saved.len());
    let mut first = None;
    for one in saved.get(from..end).unwrap_or_default() {
        let added = row(window, client, one);
        group.add(&added);
        first.get_or_insert(added);
    }
    if end >= saved.len() {
        return first;
    }
    let more = adw::ButtonRow::builder()
        .title(gettextrs::gettext("Show More"))
        .build();
    let client = client.clone();
    more.connect_activated(glib::clone!(
        #[weak]
        window,
        #[weak]
        group,
        move |more| {
            group.remove(more);
            // Focus was on Show More, so move it to the first new row.
            if let Some(first) = add_page(&window, &group, &client, saved.clone(), end) {
                first.grab_focus();
            }
        }
    ));
    group.add(&more);
    first
}

// Cached name, else alias, else a placeholder. A raw room ID means nothing to the user.
fn room_label(name: Option<String>, alias: Option<String>) -> String {
    name.filter(|name| !name.trim().is_empty())
        .or(alias)
        .unwrap_or_else(|| gettextrs::gettext("Unknown room"))
}

fn row(window: &adw::Dialog, client: &Client, saved: &Saved) -> adw::ActionRow {
    let known = crate::matrix::room_by_id(client, &saved.room_id);
    let room_name = room_label(
        known
            .as_ref()
            .and_then(|room| room.cached_display_name())
            .map(|name| name.to_string()),
        known
            .as_ref()
            .and_then(|room| room.canonical_alias())
            .map(|alias| alias.to_string()),
    );
    let when = crate::support::time::format_full(saved.at_ms);
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(&room_name))
        .subtitle(glib::markup_escape_text(&when))
        .activatable(true)
        .build();
    let (client_for_text, room_id, event_id) = (
        client.clone(),
        saved.room_id.clone(),
        saved.event_id.clone(),
    );
    crate::support::widgets::on_tokio_ok(
        &row,
        async move { crate::matrix::saved_text(&client_for_text, &room_id, &event_id).await },
        move |row, text| {
            if let Some(text) = text {
                row.set_subtitle(&glib::markup_escape_text(&format!("{text}\n{when}")));
                row.set_subtitle_lines(2);
            }
        },
    );
    let remove = gtk::Button::builder()
        .icon_name("user-trash-symbolic")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    crate::support::widgets::name_control(
        &remove,
        &gettextrs::gettext("Remove from saved messages"),
    );
    let event_id = saved.event_id.clone();
    remove.connect_clicked(weak!(row, move |_| {
        if super::remove(&event_id) {
            row.set_visible(false);
        }
    }));
    row.add_suffix(&remove);
    let (room_id, event_id) = (saved.room_id.clone(), saved.event_id.clone());
    row.connect_activated(weak!(window, move |_| {
        window.close();
        if let Some(app) = crate::application::instance() {
            crate::support::generation::start_open();
            app.open_room_and_jump(&room_id, &event_id);
        }
    }));
    row
}

#[cfg(test)]
mod tests {
    use super::room_label;

    #[test]
    fn unnamed_room_shows_alias() {
        assert_eq!(
            room_label(Some("Kitchen".into()), Some("#k:h".into())),
            "Kitchen"
        );
        assert_eq!(room_label(None, Some("#k:h".into())), "#k:h");
        assert_eq!(room_label(Some(" ".into()), Some("#k:h".into())), "#k:h");
        let unknown = room_label(None, None);
        assert_eq!(unknown, "Unknown room");
        assert!(!unknown.starts_with('!'), "no raw room ID");
    }

    #[test]
    fn page_holds_fifty_rows() {
        assert_eq!(super::page_end(0, 500), 50);
        assert_eq!(super::page_end(450, 500), 500);
        assert_eq!(super::page_end(0, 3), 3);
        assert_eq!(super::page_end(0, 0), 0);
    }
}
