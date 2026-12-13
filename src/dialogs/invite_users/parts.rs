//! Widgets for Invite People: result pages, user rows, chips and the invite link group.

use adw::prelude::*;

use super::choice::{self, InviteCandidate, Link, Refusal};

pub(super) const HINT: &str = "hint";
pub(super) const SEARCHING: &str = "searching";
pub(super) const ROWS: &str = "rows";
pub(super) const FAILED: &str = "failed";

pub(super) struct Results {
    pub stack: gtk::Stack,
    pub list: gtk::ListBox,
    pub note: gtk::Label,
    pub failure: adw::StatusPage,
    pub try_again: gtk::Button,
}

impl Results {
    pub(super) fn new() -> Self {
        let hint = gtk::Label::builder()
            .label(gettextrs::gettext(
                "Type a name or a user ID, such as @name:example.org.",
            ))
            .wrap(true)
            .css_classes(["dimmed"])
            .margin_top(12)
            .margin_bottom(12)
            .build();
        let spinner = adw::Spinner::builder()
            .width_request(32)
            .height_request(32)
            .margin_top(12)
            .margin_bottom(12)
            .build();
        spinner
            .upcast_ref::<gtk::Widget>()
            .update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
                "Searching",
            ))]);
        let list = crate::support::widgets::boxed_list();
        list.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Results",
        ))]);
        let note = gtk::Label::builder()
            .wrap(true)
            .xalign(0.0)
            .visible(false)
            .css_classes(["dimmed", "caption"])
            .build();
        let rows = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .build();
        rows.append(&list);
        rows.append(&note);
        let try_again = gtk::Button::builder()
            .label(gettextrs::gettext("Try Again"))
            .halign(gtk::Align::Center)
            .css_classes(["pill"])
            .build();
        let failure = adw::StatusPage::builder()
            .icon_name("dialog-warning-symbolic")
            .title(gettextrs::gettext("The Homeserver Didn't Answer"))
            .child(&try_again)
            .css_classes(["compact"])
            .build();
        let stack = gtk::Stack::builder()
            .vhomogeneous(false)
            .transition_type(gtk::StackTransitionType::Crossfade)
            .build();
        stack.add_named(&hint, Some(HINT));
        stack.add_named(&spinner, Some(SEARCHING));
        stack.add_named(&rows, Some(ROWS));
        stack.add_named(&failure, Some(FAILED));
        stack.set_visible_child_name(HINT);
        Self {
            stack,
            list,
            note,
            failure,
            try_again,
        }
    }

    pub(super) fn clear(&self) {
        self.list.remove_all();
    }

    pub(super) fn show_rows(&self, note: Option<&str>) {
        self.note.set_label(note.unwrap_or_default());
        self.note.set_visible(note.is_some());
        self.stack.set_visible_child_name(ROWS);
    }
}

/// A row that can't be selected has an insensitive check box and the reason at the end.
pub(super) fn user_row(
    person: &InviteCandidate,
    refusal: Option<Refusal>,
    selected: bool,
) -> (adw::ActionRow, gtk::CheckButton) {
    let check = gtk::CheckButton::builder()
        .valign(gtk::Align::Center)
        .active(selected)
        .build();
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(person.label()))
        .subtitle(glib::markup_escape_text(&person.user_id))
        .build();
    row.add_prefix(&check);
    if let Some(mark) = refusal.and_then(choice::mark) {
        check.set_sensitive(false);
        check.update_property(&[gtk::accessible::Property::Label(
            &gettextrs::gettext("{name}: {state}")
                .replace("{name}", person.label())
                .replace("{state}", &mark),
        )]);
        let label = gtk::Label::builder()
            .label(&mark)
            .css_classes(["dimmed"])
            .build();
        row.add_suffix(&label);
    } else {
        row.set_activatable_widget(Some(&check));
        check.update_property(&[gtk::accessible::Property::Label(
            &gettextrs::gettext("Select {name}").replace("{name}", person.label()),
        )]);
    }
    (row, check)
}

pub(super) fn chip(person: &InviteCandidate) -> (gtk::Box, gtk::Button) {
    crate::dialogs::chip::chip(person.label(), &person.user_id)
}

pub(super) fn link_group(link: &Link) -> (adw::PreferencesGroup, Option<gtk::Button>) {
    let group = adw::PreferencesGroup::builder()
        .title(gettextrs::gettext("Invite link"))
        .build();
    match link {
        Link::Shown(link) => {
            let copy = gtk::Button::builder()
                .label(gettextrs::gettext("Copy Link"))
                .valign(gtk::Align::Center)
                .build();
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(link))
                .title_selectable(true)
                .build();
            row.add_suffix(&copy);
            group.add(&row);
            (group, Some(copy))
        }
        Link::Missing(why) => {
            group.set_description(Some(why));
            (group, None)
        }
    }
}
