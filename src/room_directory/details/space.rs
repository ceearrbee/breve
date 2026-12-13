//! The Rooms in This Space section (MSC2946) lists the suggested rooms first.
//! A room opens in the pane through the field, like a typed room ID.

use adw::prelude::*;

use super::{note, section, Data};
use crate::room_directory::RoomDirectoryDialog;

// Rooms the section shows before Show All.
const FIRST: usize = 8;

impl RoomDirectoryDialog {
    pub(super) fn render_space(&self, slot: &gtk::Box, data: &Data) {
        if !data.room.is_space {
            super::clear(slot);
            slot.remove_css_class("directory-section");
            return;
        }
        let content = section(slot, &gettextrs::gettext("Rooms in This Space"));
        let page = match &data.space {
            None => {
                let spinner = adw::Spinner::new();
                spinner.set_halign(gtk::Align::Start);
                content.append(&spinner);
                return;
            }
            Some(Err(())) => {
                content.append(&note(&gettextrs::gettext(
                    "Breve couldn't load this space's rooms.",
                )));
                return;
            }
            Some(Ok(page)) => page,
        };
        if page.rooms.is_empty() {
            content.append(&note(&gettextrs::gettext("No rooms in this space.")));
            return;
        }
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["directory-space-rooms"])
            .build();
        let all = crate::room_directory::window::is_showing_all(self.is_wide(), data.space_all);
        let shown = if all {
            page.rooms.len()
        } else {
            FIRST.min(page.rooms.len())
        };
        for (room, suggested) in page.rooms.iter().take(shown) {
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(&room.display_name))
                .subtitle(glib::markup_escape_text(&crate::domain::counts::members(
                    room.members,
                )))
                .activatable(true)
                .build();
            if *suggested {
                let tag = gtk::Label::new(Some(&gettextrs::gettext("Suggested")));
                tag.add_css_class("directory-tag");
                tag.add_css_class("caption");
                tag.set_valign(gtk::Align::Center);
                row.add_suffix(&tag);
            }
            let child = room.clone();
            let via = space_via(data, &child, page.routes.get(room.room_id.as_str()));
            row.connect_activated(weak!(self as dialog, move |_| dialog
                .open_space_room(child.clone(), via.clone())));
            list.append(&row);
        }
        content.append(&list);
        if !all && (page.rooms.len() > FIRST || page.next_batch.is_some()) {
            let all = gtk::Button::builder()
                .label(gettextrs::gettext("Show All"))
                .halign(gtk::Align::Start)
                .css_classes(["flat", "directory-more"])
                .build();
            all.connect_clicked(weak!(self as dialog, move |_| dialog.show_all_space_rooms()));
            content.append(&all);
        } else if all && page.next_batch.is_some() {
            let more = gtk::Button::builder()
                .label(gettextrs::gettext("Get More Rooms"))
                .halign(gtk::Align::Start)
                .css_classes(["flat", "directory-more"])
                .build();
            let next = page.next_batch.clone();
            more.connect_clicked(weak!(self as dialog, move |more| {
                // One page at a time. The answer draws the section again.
                more.set_sensitive(false);
                dialog.load_space(dialog.current_details(), next.clone());
            }));
            content.append(&more);
        }
    }

    /// `from` continues a previous page.
    pub(super) fn load_space(&self, generation: u64, from: Option<String>) {
        let (Some(client), Some(data)) = (self.client(), self.data()) else {
            return;
        };
        let space_id = data.room.room_id;
        let more = from.is_some();
        crate::support::widgets::on_tokio(
            self,
            async move { crate::matrix::public_hierarchy(&client, space_id, from).await },
            move |dialog, answer| {
                // A panic counts as a failed page. The redraw brings Get More Rooms back.
                let answer = answer
                    .map_err(|stopped| stopped.to_string())
                    .and_then(|page| page.map_err(|error| error.to_string()));
                let changed =
                    dialog.update(generation, |data| match (answer, data.space.as_mut()) {
                        (Ok(page), Some(Ok(held))) if more => merge_page(held, page),
                        (Ok(page), _) => data.space = Some(Ok(page)),
                        (Err(error), _) => {
                            tracing::debug!(%error, "no rooms of a space before the join");
                            if !more {
                                data.space = Some(Err(()));
                            }
                        }
                    });
                if changed {
                    dialog.rerender(super::Section::after(super::Cause::Space));
                }
            },
        );
    }

    fn show_all_space_rooms(&self) {
        let generation = self.current_details();
        if self.update(generation, |data| data.space_all = true) {
            self.rerender(super::Section::after(super::Cause::Space));
        }
    }
}

// The `via` of its child event, the server of its ID, then the servers that reach the space.
fn space_via(
    data: &Data,
    room: &crate::domain::directory::PublicRoom,
    child: Option<&Vec<matrix_sdk::ruma::OwnedServerName>>,
) -> Vec<matrix_sdk::ruma::OwnedServerName> {
    let mut via: Vec<matrix_sdk::ruma::OwnedServerName> = child.cloned().unwrap_or_default();
    if let Some(server) = room.room_id.server_name() {
        if !via.iter().any(|seen| seen == server) {
            via.push(server.to_owned());
        }
    }
    for server in &data.via {
        if !via.contains(server) {
            via.push(server.clone());
        }
    }
    via
}

// Adds the rooms of a later `page` that `held` lacks, with their routes.
fn merge_page(held: &mut crate::matrix::HierarchyPage, page: crate::matrix::HierarchyPage) {
    for room in page.rooms {
        if !held
            .rooms
            .iter()
            .any(|(seen, _)| seen.room_id == room.0.room_id)
        {
            held.rooms.push(room);
        }
    }
    for (room_id, via) in page.routes {
        held.routes.entry(room_id).or_insert(via);
    }
    held.next_batch = page.next_batch;
}

#[cfg(test)]
mod tests {
    #[test]
    fn later_page_adds_routes() {
        let route = vec![matrix_sdk::ruma::owned_server_name!("far.example")];
        let mut held = crate::matrix::HierarchyPage {
            rooms: Vec::new(),
            next_batch: Some("1".to_owned()),
            routes: std::collections::HashMap::new(),
        };
        let page = crate::matrix::HierarchyPage {
            rooms: Vec::new(),
            next_batch: None,
            routes: [("!b:example.org".to_owned(), route.clone())].into(),
        };
        super::merge_page(&mut held, page);
        assert_eq!(held.routes.get("!b:example.org"), Some(&route));
        assert_eq!(held.next_batch, None);
    }
}
