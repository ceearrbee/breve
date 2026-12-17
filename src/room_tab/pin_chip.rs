//! Pin chip in the info line. It shows the pin count and opens a popover of the pins. A row opens
//! the timeline at its message and the last row opens the Pins tab. The list reloads on each open.

use crate::support::generation::Generation;

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::RoomTab;
use crate::matrix::PinnedMessage;
use crate::support::i18n::ngettext;

const LINE_MAX: usize = 80;

thread_local! {
    static ROUND: crate::support::generation::Generation = const { crate::support::generation::Generation::new() };
}

pub(crate) fn chip_label(count: usize) -> String {
    count.to_string()
}

pub(crate) fn chip_name(count: usize) -> String {
    let count_u32 = u32::try_from(count).unwrap_or(u32::MAX);
    ngettext("{n} pinned message", "{n} pinned messages", count_u32)
        .replace("{n}", &count.to_string())
}

pub(crate) fn one_line(body: &str) -> String {
    let line = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= LINE_MAX {
        return line;
    }
    let cut: String = line.chars().take(LINE_MAX - 1).collect();
    format!("{}…", cut.trim_end())
}

impl RoomTab {
    pub(super) fn show_pin_count(&self, count: usize) {
        let imp = self.imp();
        imp.pin_chip.set_visible(count > 0);
        if count == 0 {
            imp.pin_popover.popdown();
            return;
        }
        let name = chip_name(count);
        imp.pin_chip_label.set_label(&chip_label(count));
        imp.pin_chip.set_tooltip_text(Some(&name));
        imp.pin_chip
            .update_property(&[gtk::accessible::Property::Label(&name)]);
    }

    pub(super) fn setup_pin_chip(&self) {
        let popover = self.imp().pin_popover.get();
        popover.connect_show(weak!(self as tab, move |_| tab.load_pin_list()));
    }

    fn load_pin_list(&self) {
        let Some(room) = self.room_object().and_then(|room| room.room()) else {
            return;
        };
        let round = ROUND.with(Generation::bump);
        self.fill_pin_list(None);
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::pinned_with_earlier(&room).await },
            move |tab, answer| {
                if ROUND.with(|now| now.is_current(round)) {
                    tab.fill_pin_list(Some(answer));
                }
            },
        );
    }

    fn fill_pin_list(&self, answer: Option<Result<Vec<PinnedMessage>, String>>) {
        let list = self.imp().pin_list.get();
        crate::support::widgets::empty_box(&list);
        let rows = gtk::ListBox::new();
        rows.set_selection_mode(gtk::SelectionMode::None);
        rows.add_css_class("navigation-sidebar");
        match answer {
            None => {
                let spinner = adw::Spinner::new();
                spinner.set_margin_top(12);
                spinner.set_margin_bottom(12);
                list.append(&spinner);
            }
            Some(Err(reason)) => {
                let label = gtk::Label::new(Some(&reason));
                label.set_wrap(true);
                label.add_css_class("dimmed");
                list.append(&label);
            }
            Some(Ok(pins)) => {
                for pin in pins.into_iter().rev() {
                    rows.append(&self.pin_row(pin));
                }
                list.append(&rows);
            }
        }
        let all = gtk::Button::builder()
            .label(gettextrs::gettext("Show All Pins"))
            .action_name("room.pinned")
            .build();
        all.add_css_class("flat");
        let popover = self.imp().pin_popover.downgrade();
        all.connect_clicked(move |_| {
            if let Some(popover) = popover.upgrade() {
                popover.popdown();
            }
        });
        list.append(&all);
    }

    fn pin_row(&self, pin: PinnedMessage) -> gtk::Button {
        let sender = gtk::Label::new(Some(&pin.sender));
        sender.set_xalign(0.0);
        sender.set_hexpand(true);
        sender.set_ellipsize(gtk::pango::EllipsizeMode::End);
        sender.add_css_class("heading");
        let when = gtk::Label::new(Some(&super::pins::text::stamp_ms(pin.timestamp_ms)));
        when.add_css_class("dimmed");
        when.add_css_class("caption");
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        top.append(&sender);
        top.append(&when);
        let body = gtk::Label::new(Some(&one_line(&pin.body)));
        body.set_xalign(0.0);
        body.set_ellipsize(gtk::pango::EllipsizeMode::End);
        body.set_single_line_mode(true);
        body.add_css_class("dimmed");
        let column = gtk::Box::new(gtk::Orientation::Vertical, 2);
        column.append(&top);
        column.append(&body);
        if let Some(note) = super::pins::text::earlier_note(&pin) {
            let note = gtk::Label::new(Some(&note));
            note.set_xalign(0.0);
            note.add_css_class("dimmed");
            note.add_css_class("caption");
            column.append(&note);
        }
        let button = gtk::Button::builder().child(&column).build();
        button.add_css_class("flat");
        button.connect_clicked(weak!(self as tab, move |_| {
            tab.imp().pin_popover.popdown();
            tab.open_pin(&pin);
        }));
        button
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chip_names_its_count() {
        assert_eq!(chip_label(3), "3");
        assert_eq!(chip_name(1), "1 pinned message");
        assert_eq!(chip_name(3), "3 pinned messages");
    }

    #[test]
    fn pin_line_one_bounded_line() {
        assert_eq!(one_line("a\nb\r\n c"), "a b c");
        let long = "x".repeat(200);
        let line = one_line(&long);
        assert_eq!(line.chars().count(), LINE_MAX);
        assert!(line.ends_with('…'));
    }

    #[test]
    fn earlier_pin_row_has_note() {
        skip_without_gtk!();
        let tab = RoomTab::default();
        let lines = |earlier: bool| {
            let row = tab.pin_row(PinnedMessage {
                earlier_room: earlier.then(|| "!old:example.org".to_owned()),
                ..PinnedMessage::default()
            });
            row.child()
                .map_or(0, |column| column.observe_children().n_items())
        };
        assert_eq!((lines(false), lines(true)), (2, 3));
    }

    #[test]
    fn chip_follows_count() {
        skip_without_gtk!();
        let tab = RoomTab::default();
        tab.show_pin_count(2);
        assert!(tab.imp().pin_chip.is_visible());
        assert_eq!(tab.imp().pin_chip_label.label(), "2");
        assert_eq!(
            tab.imp().pin_chip.tooltip_text().as_deref(),
            Some("2 pinned messages")
        );
        tab.show_pin_count(0);
        assert!(!tab.imp().pin_chip.is_visible());
    }
}
