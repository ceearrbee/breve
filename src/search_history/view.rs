//! Widgets of Search and History: a 940 px dialog, filters on the left and results on the right.

use adw::prelude::*;

use super::filters::Panel;
use crate::matrix::connection::Connection;

const HEIGHT: i32 = 720;

pub(super) const LOADING: &str = "loading";
pub(super) const LIST: &str = "list";
pub(super) const EMPTY: &str = "empty";
pub(super) const FAILED: &str = "failed";
pub(super) const NOTHING: &str = "nothing";
pub(super) const BLANK: &str = "blank";

pub(super) struct Ui {
    /// The reference is weak: the dialog holds the session, which holds the widgets.
    pub(super) dialog: glib::WeakRef<adw::Dialog>,
    pub(super) entry: gtk::SearchEntry,
    pub(super) scope: adw::ToggleGroup,
    pub(super) sort: gtk::DropDown,
    pub(super) export: gtk::Button,
    pub(super) filters: Panel,
    pub(super) status: gtk::Label,
    pub(super) retention: gtk::Label,
    pub(super) older: gtk::Button,
    pub(super) encrypted: crate::support::notice::Notice,
    pub(super) rebuilt: crate::support::notice::Notice,
    pub(super) stack: gtk::Stack,
    pub(super) list: gtk::ListBox,
    pub(super) more: gtk::Button,
    pub(super) clear: gtk::Button,
    pub(super) failed: adw::StatusPage,
    pub(super) retry: gtk::Button,
    pub(super) nothing_older: gtk::Button,
    pub(super) empty: adw::StatusPage,
    pub(super) progress: gtk::Label,
    pub(super) stop: gtk::Button,
}

impl Ui {
    pub(super) fn new(room_name: &str) -> (Self, adw::Dialog) {
        let title = gettextrs::gettext("Search and History");
        let dialog = adw::Dialog::builder()
            .title(&title)
            .content_width(crate::support::dialog::BROWSER_WIDTH)
            .content_height(HEIGHT)
            .build();
        let export = gtk::Button::with_label(&gettextrs::gettext("Export Results…"));
        let header = adw::HeaderBar::builder()
            .title_widget(&adw::WindowTitle::new(&title, room_name))
            .build();
        header.pack_end(&export);
        let (bar, entry, scope, sort) = search_bar();
        let filters = Panel::new();
        let (status_bar, status, retention, older) = status_bar();
        // Notes around the results: the encrypted-room note above them, where the list leaves
        // messages out, and the rebuilt-store note below them, where this history ends.
        let encrypted = crate::support::notice::Notice::default();
        encrypted.add_css_class("notice-line");
        encrypted.set_title(&gettextrs::gettext(
            "The homeserver can't read the text of an encrypted room.",
        ));
        encrypted.set_link_label(Some(&gettextrs::gettext("Search This Device")));
        let rebuilt = crate::support::notice::Notice::default();
        rebuilt.add_css_class("notice-line");
        rebuilt.set_title(&gettextrs::gettext(
            "An update rebuilt the history store, so this history starts there.",
        ));
        rebuilt.set_link_label(Some(&gettextrs::gettext("Close")));
        let (stack, list, more, progress, stop) = results_stack();
        let (empty, clear) = state_page(
            "edit-find-symbolic",
            &gettextrs::gettext("No Results"),
            &gettextrs::gettext("Clear Filters"),
        );
        let (failed, retry) = state_page(
            "dialog-warning-symbolic",
            &gettextrs::gettext("Search Failed"),
            &gettextrs::gettext("Try Again"),
        );
        let (nothing, nothing_older) = state_page(
            "document-open-recent-symbolic",
            &gettextrs::gettext("No Messages on This Device"),
            &gettextrs::gettext("Load Older Messages"),
        );
        nothing.set_description(Some(&gettextrs::gettext(
            "This device keeps the messages it has received. Get older messages from the homeserver to add more.",
        )));
        stack.add_named(&empty, Some(EMPTY));
        stack.add_named(&failed, Some(FAILED));
        stack.add_named(&nothing, Some(NOTHING));
        let right = gtk::Box::new(gtk::Orientation::Vertical, 0);
        right.set_hexpand(true);
        right.append(&status_bar);
        right.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        right.append(&encrypted);
        right.append(&stack);
        right.append(&rebuilt);
        let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        body.append(&filters.root);
        body.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        body.append(&right);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&bar);
        content.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        content.append(&body);
        let toolbar = adw::ToolbarView::builder().content(&content).build();
        toolbar.add_top_bar(&header);
        dialog.set_child(Some(&toolbar));
        dialog.set_focus(Some(&entry));
        let ui = Self {
            dialog: dialog.downgrade(),
            entry,
            scope,
            sort,
            export,
            filters,
            status,
            retention,
            older,
            encrypted,
            rebuilt,
            stack,
            list,
            more,
            clear,
            failed,
            retry,
            nothing_older,
            empty,
            progress,
            stop,
        };
        (ui, dialog)
    }

    /// The buttons ask the homeserver and act only while no request runs and the connection is
    /// up. Without a connection, or before sync reports, the tooltip says why.
    pub(super) fn show_older(&self, running: bool, connection: Option<Connection>) {
        let reachable = crate::matrix::connection::reachable(connection);
        for (button, tip) in [
            (&self.older, Some(older_tip())),
            (&self.nothing_older, None),
        ] {
            button.set_sensitive(!running && reachable);
            let tip = if reachable {
                tip
            } else {
                Some(waiting_tip(connection))
            };
            button.set_tooltip_text(tip.as_deref());
        }
    }
}

fn search_bar() -> (gtk::Box, gtk::SearchEntry, adw::ToggleGroup, gtk::DropDown) {
    let entry = gtk::SearchEntry::builder()
        .placeholder_text(gettextrs::gettext("Search this conversation"))
        .hexpand(true)
        .build();
    crate::support::widgets::name_control(&entry, &gettextrs::gettext("Search this conversation"));
    let scope = adw::ToggleGroup::new();
    scope.add(
        adw::Toggle::builder()
            .name("all")
            .label(gettextrs::gettext("All history"))
            .tooltip(gettextrs::gettext("Search messages on the homeserver"))
            .build(),
    );
    scope.add(
        adw::Toggle::builder()
            .name("device")
            .label(gettextrs::gettext("This device"))
            .tooltip(gettextrs::gettext(
                "Search messages cached on this device, even offline.",
            ))
            .build(),
    );
    scope.set_active_name(Some("all"));
    scope
        .upcast_ref::<gtk::Widget>()
        .update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Where to search",
        ))]);
    let sort = gtk::DropDown::from_strings(&[
        &gettextrs::gettext("Newest first"),
        &gettextrs::gettext("Oldest first"),
        &gettextrs::gettext("Best match"),
    ]);
    crate::support::widgets::name_control(&sort, &gettextrs::gettext("Sort"));
    let bar = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .margin_top(4)
        .margin_bottom(10)
        .margin_start(14)
        .margin_end(14)
        .build();
    bar.append(&entry);
    bar.append(&scope);
    bar.append(&gtk::Label::new(Some(&gettextrs::gettext("Sort"))));
    bar.append(&sort);
    (bar, entry, scope, sort)
}

// Count and filters first, then the retention note and Get Older Messages.
fn status_bar() -> (gtk::Box, gtk::Label, gtk::Label, gtk::Button) {
    let status = gtk::Label::builder()
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["caption"])
        .build();
    let retention = gtk::Label::builder()
        .xalign(1.0)
        .visible(false)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["caption", "dimmed"])
        .build();
    let older = gtk::Button::builder()
        .label(gettextrs::gettext("Load Older Messages"))
        .tooltip_text(older_tip())
        .visible(false)
        .css_classes(["flat"])
        .build();
    let bar = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(14)
        .margin_end(14)
        .build();
    bar.append(&status);
    bar.append(&retention);
    bar.append(&older);
    (bar, status, retention, older)
}

fn older_tip() -> String {
    gettextrs::gettext("Load older messages from your homeserver")
}

fn offline_tip() -> String {
    gettextrs::gettext("Not connected to the homeserver")
}

// `None` is a sync that hasn't reported yet.
fn waiting_tip(connection: Option<Connection>) -> String {
    match connection {
        None => gettextrs::gettext("Waiting for the connection to the homeserver"),
        Some(_) => offline_tip(),
    }
}

// The spinner, the list with Show More Results, and an empty page for words in an encrypted room.
fn results_stack() -> (
    gtk::Stack,
    gtk::ListBox,
    gtk::Button,
    gtk::Label,
    gtk::Button,
) {
    let spinner = adw::Spinner::builder()
        .width_request(32)
        .height_request(32)
        .halign(gtk::Align::Center)
        .build();
    let progress = gtk::Label::builder()
        .label(gettextrs::gettext("Searching…"))
        .wrap(true)
        .justify(gtk::Justification::Center)
        .css_classes(["dimmed", "numeric"])
        .build();
    let stop = gtk::Button::builder()
        .label(gettextrs::gettext("Stop"))
        .halign(gtk::Align::Center)
        .css_classes(["pill"])
        .build();
    let loading = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .valign(gtk::Align::Center)
        .margin_start(24)
        .margin_end(24)
        .build();
    loading.append(&spinner);
    loading.append(&progress);
    loading.append(&stop);
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Browse)
        .css_classes(["boxed-list"])
        .build();
    crate::support::widgets::name_control(&list, &gettextrs::gettext("Results"));
    list.set_tooltip_text(None);
    let more = gtk::Button::builder()
        .label(gettextrs::gettext("Show More Results"))
        .halign(gtk::Align::Center)
        .visible(false)
        .build();
    let column = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(10)
        .margin_bottom(14)
        .margin_start(14)
        .margin_end(14)
        .build();
    column.append(&list);
    column.append(&more);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&column)
        .build();
    let stack = gtk::Stack::builder().vexpand(true).build();
    stack.add_named(&loading, Some(LOADING));
    stack.add_named(&scroller, Some(LIST));
    stack.add_named(&gtk::Box::new(gtk::Orientation::Vertical, 0), Some(BLANK));
    (stack, list, more, progress, stop)
}

fn state_page(icon: &str, title: &str, button: &str) -> (adw::StatusPage, gtk::Button) {
    let button = gtk::Button::builder()
        .label(button)
        .halign(gtk::Align::Center)
        .css_classes(["pill"])
        .build();
    let page = adw::StatusPage::builder()
        .icon_name(icon)
        .title(title)
        .child(&button)
        .css_classes(["compact"])
        .build();
    (page, button)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_messages_wait_for_connection() {
        skip_without_gtk!();
        let (ui, _dialog) = Ui::new("Room");
        let (rest, away, soon) = (older_tip(), offline_tip(), waiting_tip(None));
        assert_ne!(away, soon);
        let buttons = [&ui.older, &ui.nothing_older];

        ui.show_older(false, Some(Connection::Online));
        assert!(buttons.iter().all(|button| button.is_sensitive()));
        assert_eq!(ui.older.tooltip_text().as_deref(), Some(rest.as_str()));
        assert!(ui.nothing_older.tooltip_text().is_none());

        for (connection, tip) in [
            (None, &soon),
            (Some(Connection::Offline), &away),
            (Some(Connection::Lost), &away),
        ] {
            ui.show_older(false, connection);
            for button in buttons {
                assert!(!button.is_sensitive(), "{connection:?}");
                assert_eq!(button.tooltip_text().as_deref(), Some(tip.as_str()));
            }
        }

        ui.show_older(true, Some(Connection::Online));
        assert!(buttons.iter().all(|button| !button.is_sensitive()));
        assert_eq!(ui.older.tooltip_text().as_deref(), Some(rest.as_str()));

        ui.show_older(false, Some(Connection::Online));
        assert!(buttons.iter().all(|button| button.is_sensitive()));
        assert_eq!(ui.older.tooltip_text().as_deref(), Some(rest.as_str()));
        assert!(ui.nothing_older.tooltip_text().is_none());
    }
}
