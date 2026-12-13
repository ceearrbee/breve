//! Recent Messages section. Nothing a member wrote shows until the user asks. The section starts
//! covered at each selection, and shown messages are text only.

use adw::prelude::*;

use super::{note, section, Data, PeekState};
use crate::matrix::room_preview::Preview;
use crate::room_directory::RoomDirectoryDialog;

impl RoomDirectoryDialog {
    pub(super) fn render_messages(&self, slot: &gtk::Box, data: &Data) {
        let content = section(slot, &gettextrs::gettext("Recent Messages"));
        if !data.room.world_readable {
            content.append(&note(&gettextrs::gettext(
                "Only members can read this room's messages.",
            )));
            return;
        }
        match &data.peek {
            PeekState::Covered => {
                let warning = gettextrs::gettext(
                    "Recent messages can contain text or links that you didn't ask to see. Breve shows text only.",
                );
                content.append(&note(&warning));
                let show = gtk::Button::builder()
                    .label(gettextrs::gettext("Show Recent Messages"))
                    .halign(gtk::Align::Start)
                    .build();
                show.update_property(&[gtk::accessible::Property::Description(&warning)]);
                show.connect_clicked(weak!(self as dialog, move |_| dialog.reveal_messages()));
                content.append(&show);
            }
            PeekState::Loading => {
                let spinner = adw::Spinner::new();
                spinner.set_halign(gtk::Align::Start);
                content.append(&spinner);
            }
            PeekState::Shown(Preview::Read(peek)) => {
                if peek.lines.is_empty() {
                    content.append(&note(&gettextrs::gettext("No recent messages.")));
                }
                for line in &peek.lines {
                    content.append(&peek_row(line));
                }
                let cover = gtk::Button::builder()
                    .label(gettextrs::gettext("Hide Messages"))
                    .halign(gtk::Align::Start)
                    .build();
                cover.connect_clicked(weak!(self as dialog, move |_| dialog.cover_messages()));
                content.append(&cover);
            }
            PeekState::Shown(Preview::NoCopy) => content.append(&note(&gettextrs::gettext(
                "Message previews aren't available until you join.",
            ))),
            PeekState::Shown(Preview::NotReadable) => content.append(&note(&gettextrs::gettext(
                "Only members can read this room's messages.",
            ))),
            PeekState::Shown(Preview::Unavailable) => {
                content.append(&note(&gettextrs::gettext(
                    "Breve couldn't load the messages.",
                )));
                let again = gtk::Button::builder()
                    .label(gettextrs::gettext("Try Again"))
                    .halign(gtk::Align::Start)
                    .build();
                again.connect_clicked(weak!(self as dialog, move |_| dialog.reveal_messages()));
                content.append(&again);
            }
        }
    }

    fn reveal_messages(&self) {
        let (Some(client), Some(data)) = (self.client(), self.data()) else {
            return;
        };
        let generation = self.current_details();
        if !self.update(generation, |data| data.peek = PeekState::Loading) {
            return;
        }
        self.rerender(super::Section::after(super::Cause::Messages));
        let (room_id, readable) = (data.room.room_id.clone(), data.room.world_readable);
        crate::support::widgets::on_tokio(
            self,
            async move {
                crate::matrix::room_preview::recent_messages(&client, room_id)
                    .await
                    .for_readable(readable)
            },
            move |dialog, peek| {
                let peek = peek.unwrap_or(crate::matrix::room_preview::Preview::Unavailable);
                if dialog.update(generation, |data| data.peek = PeekState::Shown(peek)) {
                    dialog.rerender(super::Section::after(super::Cause::Messages));
                    dialog.focus_last_in_messages();
                }
            },
        );
    }

    // Moves focus to the section's last control, such as Hide Messages, after a build removed the
    // button that had it.
    fn focus_last_in_messages(&self) {
        let last = self
            .slots()
            .and_then(|slots| slots.get(super::Section::Messages).last_child())
            .and_then(|content| content.last_child());
        if let Some(last) = last {
            last.grab_focus();
        }
    }

    fn cover_messages(&self) {
        let generation = self.current_details();
        if self.update(generation, |data| data.peek = PeekState::Covered) {
            self.rerender(super::Section::after(super::Cause::Messages));
            self.focus_last_in_messages();
        }
    }
}

// The sender, dimmed, and the text. Breve's own text is dimmed too.
fn peek_row(line: &crate::domain::directory::peek_lines::PeekLine) -> gtk::Box {
    let row = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["directory-peek"])
        .build();
    let sender = gtk::Label::builder()
        .label(&line.sender)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["dimmed", "caption"])
        .build();
    let text = gtk::Label::builder()
        .label(&line.text)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .selectable(true)
        .build();
    if line.stands_in {
        text.add_css_class("dimmed");
    }
    row.append(&sender);
    row.append(&text);
    row
}
