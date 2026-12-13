//! Upload line of a media echo, with a thin bar, the percent and Cancel (which discards the echo).
//! Shown while the send queue reports an upload, and built on first use so text rows pay nothing.

use super::*;
use crate::models::{is_showing_bar, upload_fraction, upload_label};

const BAR_WIDTH: i32 = 180;

#[derive(Debug)]
pub(in crate::chat) struct UploadLine {
    pub(in crate::chat) line: gtk::Box,
    pub(in crate::chat) bar: gtk::ProgressBar,
    pub(in crate::chat) label: gtk::Label,
}

impl ChatRow {
    /// Rows are recycled, so every branch sets the line. A stalled send shows the failed-send line,
    /// and this one steps aside.
    pub(crate) fn refresh_upload(&self, item: &TimelineItemObject) {
        let permille = item.upload_permille();
        let show = is_showing_bar(item.send_status(), permille) && !item.send_stalled();
        if show {
            self.ensure_upload_line();
        }
        if let Some(parts) = self.imp().upload_line.borrow().as_ref() {
            parts.line.set_visible(show);
            if show {
                parts.bar.set_fraction(upload_fraction(permille));
                parts.label.set_label(&upload_label(permille));
            }
        }
    }

    fn ensure_upload_line(&self) {
        let imp = self.imp();
        if imp.upload_line.borrow().is_some() {
            return;
        }
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        line.set_halign(gtk::Align::Start);
        line.set_margin_top(2);
        let bar = gtk::ProgressBar::new();
        bar.add_css_class("upload-bar");
        bar.set_valign(gtk::Align::Center);
        bar.set_width_request(BAR_WIDTH);
        bar.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Upload progress",
        ))]);
        let label = gtk::Label::new(None);
        label.add_css_class("dimmed");
        label.add_css_class("caption");
        label.add_css_class("numeric");
        let cancel = gtk::Button::with_label(&gettextrs::gettext("Cancel"));
        cancel.add_css_class("flat");
        cancel.add_css_class("caption");
        cancel.add_css_class("upload-cancel");
        cancel.set_tooltip_text(Some(&gettextrs::gettext(
            "Cancel upload without sending the message.",
        )));
        cancel.connect_clicked(weak!(self as row, move |_| row.fire_discard_send()));
        line.append(&bar);
        line.append(&label);
        line.append(&cancel);
        let status = imp.send_status_box.get();
        if let Some(column) = status.parent().and_downcast::<gtk::Box>() {
            column.insert_child_after(&line, Some(&status));
        }
        imp.upload_line
            .replace(Some(UploadLine { line, bar, label }));
    }
}
