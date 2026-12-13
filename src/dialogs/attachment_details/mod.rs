//! Details pane of an attachment. Each row of [`crate::domain::attachment_details`] has a copy
//! button. Actions are Save As, Open in Another App, Copy Link to Message and Show in Conversation.

mod dialog;

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use adw::prelude::*;
use matrix_sdk::Room;

use crate::domain::attachment_details::{rows, Facts, Row};
use crate::matrix::RoomFile;

pub(crate) use dialog::present;

// Handler for Show in Conversation. It replaces the default, which opens the room, and receives
// the event ID.
type OnShow = Rc<dyn Fn(&str)>;

/// The caller keeps this value and adds [`Self::widget`] or [`Self::scrolled`] to its layout.
pub(crate) struct AttachmentDetails {
    root: gtk::Box,
    list: gtk::ListBox,
    link: gtk::Button,
    show: gtk::Button,
    current: RefCell<Option<(Room, RoomFile)>>,
    on_show: RefCell<Option<OnShow>>,
}

impl AttachmentDetails {
    pub(crate) fn new() -> Rc<Self> {
        let list = crate::support::widgets::boxed_list();
        list.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Attachment details",
        ))]);
        let heading = gtk::Label::builder()
            .label(gettextrs::gettext("Details"))
            .xalign(0.0)
            .css_classes(["heading"])
            .build();
        let save = action_button(&gettextrs::gettext("_Save As…"), "document-save-symbolic");
        let open = action_button(
            &gettextrs::gettext("Open in _Another App"),
            "document-open-symbolic",
        );
        let link = action_button(
            &gettextrs::gettext("Copy _Link to Message"),
            "edit-copy-symbolic",
        );
        let show = action_button(
            &gettextrs::gettext("Show in _Conversation"),
            "go-jump-symbolic",
        );
        let actions = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .build();
        for button in [&save, &open, &link, &show] {
            actions.append(button);
        }
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .css_classes(["attachment-details"])
            .build();
        root.append(&heading);
        root.append(&list);
        root.append(&actions);
        let pane = Rc::new(Self {
            root,
            list,
            link,
            show,
            current: RefCell::default(),
            on_show: RefCell::default(),
        });
        pane.connect_button(&save, Self::save);
        pane.connect_button(&open, Self::open_elsewhere);
        pane.connect_button(&pane.link, Self::copy_link);
        pane.connect_button(&pane.show, Self::show_in_conversation);
        pane.set_sent(false);
        pane
    }

    /// The pane without a scroller or margins, for a parent that scrolls.
    pub(crate) fn widget(&self) -> &gtk::Widget {
        self.root.upcast_ref()
    }

    /// The pane in a scroller with margins, for a sidebar or dialog. Call once: the pane can
    /// have only one parent.
    pub(crate) fn scrolled(&self) -> gtk::ScrolledWindow {
        self.root.set_margin_top(12);
        self.root.set_margin_bottom(12);
        self.root.set_margin_start(12);
        self.root.set_margin_end(12);
        gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&self.root)
            .vexpand(true)
            .build()
    }

    /// Replaces the default Show in Conversation action. The handler must open the room itself.
    /// The gallery uses it to close its dialog first.
    pub(crate) fn set_on_show(&self, on_show: impl Fn(&str) + 'static) {
        self.on_show.replace(Some(Rc::new(on_show)));
    }

    /// `None` empties the pane.
    pub(crate) fn set_file(&self, room: &Room, file: Option<&RoomFile>) {
        self.list.remove_all();
        let Some(file) = file else {
            self.current.replace(None);
            self.set_sent(false);
            return;
        };
        let room_name = room
            .cached_display_name()
            .map(|name| crate::matrix::clean_name(&name.to_string()));
        for row in rows(&Facts::of(file, room_name.as_deref())) {
            self.list.append(&fact_row(&row));
        }
        self.set_sent(file.event_id.is_some());
        self.current.replace(Some((room.clone(), file.clone())));
    }

    // A file that is still uploading has no message to link or show.
    fn set_sent(&self, sent: bool) {
        let why = (!sent).then(|| gettextrs::gettext("Available once the file finishes sending."));
        for button in [&self.link, &self.show] {
            button.set_sensitive(sent);
            button.set_tooltip_text(why.as_deref());
        }
    }

    fn connect_button(self: &Rc<Self>, button: &gtk::Button, run: fn(&Self)) {
        let weak: Weak<Self> = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(pane) = weak.upgrade() {
                run(&pane);
            }
        });
    }

    fn file(&self) -> Option<(Room, RoomFile)> {
        self.current.borrow().clone()
    }

    fn save(&self) {
        if let Some((room, file)) = self.file() {
            crate::chat::save_attachment(&self.root, room, &file);
        }
    }

    fn open_elsewhere(&self) {
        if let Some((room, file)) = self.file() {
            crate::chat::open_attachment_elsewhere(&self.root, room, &file);
        }
    }

    fn copy_link(&self) {
        let Some((room, event_id)) = self.file().and_then(|(room, file)| {
            let event_id = matrix_sdk::ruma::OwnedEventId::try_from(file.event_id?).ok()?;
            Some((room, event_id))
        }) else {
            return;
        };
        crate::support::widgets::on_tokio_ok(
            &self.root,
            async move { crate::chat::message_link(&room, event_id).await },
            |root, link| {
                root.clipboard().set_text(&link);
                crate::support::widgets::toast_near(root, &gettextrs::gettext("Link copied"));
            },
        );
    }

    fn show_in_conversation(&self) {
        let Some((room, Some(event_id))) = self.file().map(|(room, file)| (room, file.event_id))
        else {
            return;
        };
        let on_show = self.on_show.borrow().clone();
        if let Some(on_show) = on_show {
            on_show(&event_id);
        } else {
            show_message(room.room_id().as_str(), &event_id);
        }
    }
}

pub(crate) fn show_message(room_id: &str, event_id: &str) {
    if let Some(app) = crate::application::instance() {
        crate::support::generation::start_open();
        app.open_room_and_jump(room_id, event_id);
    }
}

fn action_button(label: &str, icon: &str) -> gtk::Button {
    let content = adw::ButtonContent::builder()
        .label(label)
        .use_underline(true)
        .icon_name(icon)
        .halign(gtk::Align::Start)
        .build();
    let button = gtk::Button::builder().child(&content).build();
    button.add_css_class("flat");
    button
}

fn fact_row(row: &Row) -> adw::ActionRow {
    let title = row.field.label();
    let line = adw::ActionRow::builder()
        .title(&title)
        .subtitle(&row.value)
        .subtitle_selectable(true)
        .use_markup(false)
        .css_classes(["property"])
        .build();
    line.add_suffix(&copy_button(&title, row.copy.clone()));
    line
}

fn copy_button(title: &str, text: String) -> gtk::Button {
    let copy = gtk::Button::builder()
        .icon_name("edit-copy-symbolic")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let label = copy_label(title);
    copy.set_tooltip_text(Some(&label));
    copy.update_property(&[gtk::accessible::Property::Label(&label)]);
    copy.connect_clicked(move |button| {
        button.clipboard().set_text(&text);
        crate::support::widgets::toast_near(button, &gettextrs::gettext("Copied"));
    });
    copy
}

fn copy_label(title: &str) -> String {
    // Translators: {name} is a row title such as "Size".
    gettextrs::gettext("Copy {name}").replace("{name}", title)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_button_names_its_row() {
        assert_eq!(copy_label("Size"), "Copy Size");
    }

    #[test]
    fn each_row_has_copy_button() {
        skip_without_gtk!();
        let row = Row {
            field: crate::domain::attachment_details::Field::SentBy,
            value: "Alice <b>(@alice:example.org)".to_owned(),
            copy: "@alice:example.org".to_owned(),
        };
        let line = fact_row(&row);
        assert_eq!(
            line.subtitle().as_deref(),
            Some("Alice <b>(@alice:example.org)")
        );
        assert!(!line.uses_markup(), "a name isn't markup");
        assert!(line.has_css_class("property"));
        let copy = copy_button("Sent by", row.copy);
        assert_eq!(copy.tooltip_text().as_deref(), Some("Copy Sent by"));
        assert_eq!(copy.icon_name().as_deref(), Some("edit-copy-symbolic"));
    }

    #[test]
    fn empty_pane_has_no_actions() {
        skip_without_gtk!();
        let pane = AttachmentDetails::new();
        pane.set_sent(false);
        assert!(pane.list.first_child().is_none());
        assert!(!pane.link.is_sensitive());
        assert!(!pane.show.is_sensitive());
        assert!(pane.show.tooltip_text().is_some_and(|tip| !tip.is_empty()));
        pane.set_sent(true);
        assert!(pane.link.is_sensitive());
        assert!(pane.show.tooltip_text().is_none());
    }
}
