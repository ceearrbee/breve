//! Progress and result pages of the export dialog.

use adw::prelude::*;

use super::text;
use crate::matrix::{ExportSnapshot, ExportStage};

#[derive(Debug, Clone)]
pub(super) struct ProgressPage {
    pub(super) root: gtk::Box,
    title: gtk::Label,
    messages: gtk::Label,
    files_row: gtk::ListBoxRow,
    files: gtk::Label,
    bar: gtk::ProgressBar,
    pub(super) stop: gtk::Button,
}

impl ProgressPage {
    pub(super) fn new() -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(18)
            .margin_top(24)
            .margin_bottom(24)
            .margin_start(24)
            .margin_end(24)
            .build();
        let spinner = adw::Spinner::builder()
            .width_request(32)
            .height_request(32)
            .halign(gtk::Align::Center)
            .build();
        let title = gtk::Label::builder()
            .label(text::stage_title(ExportStage::Reading))
            .css_classes(["title-3"])
            .wrap(true)
            .build();
        let list = crate::support::widgets::boxed_list();
        let messages = suffix_label();
        let messages_row = adw::ActionRow::builder()
            .title(gettextrs::gettext("Messages"))
            .build();
        messages_row.add_suffix(&messages);
        list.append(&messages_row);

        let files = suffix_label();
        let files_head = adw::ActionRow::builder()
            .title(gettextrs::gettext("Files"))
            .build();
        files_head.add_suffix(&files);
        let bar = gtk::ProgressBar::builder()
            .margin_start(12)
            .margin_end(12)
            .margin_bottom(12)
            .build();
        let files_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        files_box.append(&files_head);
        files_box.append(&bar);
        let files_row = gtk::ListBoxRow::builder()
            .child(&files_box)
            .activatable(false)
            .visible(false)
            .build();
        list.append(&files_row);

        let note = gtk::Label::builder()
            .label(gettextrs::gettext(
                "You can close this dialog. The export continues, and a notification tells you when it's done.",
            ))
            .wrap(true)
            .justify(gtk::Justification::Center)
            .css_classes(["dim-label"])
            .build();
        let stop = gtk::Button::builder()
            .label(gettextrs::gettext("Stop Export"))
            .halign(gtk::Align::Center)
            .css_classes(["pill"])
            .build();
        root.append(&spinner);
        root.append(&title);
        root.append(&list);
        root.append(&note);
        root.append(&stop);
        let page = Self {
            root,
            title,
            messages,
            files_row,
            files,
            bar,
            stop,
        };
        page.show(&ExportSnapshot {
            stage: ExportStage::Reading,
            messages: 0,
            files_total: 0,
            files_done: 0,
            bytes_done: 0,
        });
        page
    }

    /// The Files row appears once the downloads start.
    pub(super) fn show(&self, snapshot: &ExportSnapshot) {
        self.title.set_label(&text::stage_title(snapshot.stage));
        self.messages
            .set_label(&text::messages_read(snapshot.messages));
        let downloading = snapshot.stage == ExportStage::Downloading;
        self.files_row.set_visible(downloading);
        if downloading {
            self.files.set_label(&text::files_line(snapshot));
            self.bar.set_fraction(snapshot.fraction());
        }
    }

    pub(super) fn reset(&self) {
        self.stop.set_sensitive(true);
        self.show(&ExportSnapshot {
            stage: ExportStage::Reading,
            messages: 0,
            files_total: 0,
            files_done: 0,
            bytes_done: 0,
        });
    }
}

fn suffix_label() -> gtk::Label {
    gtk::Label::builder()
        .css_classes(["numeric", "dim-label"])
        .build()
}

#[derive(Debug, Clone)]
pub(super) struct ResultPage {
    pub(super) root: adw::StatusPage,
}

impl ResultPage {
    pub(super) fn new() -> Self {
        Self {
            root: adw::StatusPage::builder().build(),
        }
    }

    /// The last button gets the accent color. The new buttons replace any earlier ones.
    pub(super) fn show(&self, icon: &str, title: &str, body: &str, buttons: &[gtk::Button]) {
        self.root.set_icon_name(Some(icon));
        self.root.set_title(title);
        self.root
            .set_description(Some(&glib::markup_escape_text(body)));
        let row = gtk::Box::builder()
            .spacing(12)
            .halign(gtk::Align::Center)
            .homogeneous(true)
            .build();
        for button in buttons {
            button.add_css_class("pill");
            row.append(button);
        }
        if let Some(last) = buttons.last() {
            last.add_css_class("suggested-action");
        }
        self.root.set_child(Some(&row));
    }
}
