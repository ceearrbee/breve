//! Tour examples for users, encryption, notifications, customizing Breve, Matrix terms and help.

use adw::prelude::*;

use super::{open_menu, padded, sized, text};
use crate::shell::samples;

pub(crate) fn people() -> gtk::Widget {
    let column = padded(gtk::Orientation::Vertical, 8);
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let name = gettextrs::gettext("Priya Shah");
    top.append(&adw::Avatar::new(56, Some(&name), true));
    let words = gtk::Box::new(gtk::Orientation::Vertical, 2);
    words.set_valign(gtk::Align::Center);
    words.append(&text(&name, &["title-4"]));
    words.append(&text("@priya:example.org", &["caption", "dimmed"]));
    words.append(&text(
        &format!("🌱 {}", gettextrs::gettext("Back on Monday")),
        &["caption"],
    ));
    top.append(&words);
    column.append(&top);
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    for (title, value) in [
        (
            gettextrs::gettext("Nickname"),
            gettextrs::gettext("Priya from design"),
        ),
        (
            gettextrs::gettext("Note"),
            gettextrs::gettext("We met at the spring meetup."),
        ),
        (
            gettextrs::gettext("Rooms in common"),
            gettextrs::gettext("Book Club, Work"),
        ),
    ] {
        list.append(
            &adw::ActionRow::builder()
                .title(title)
                .subtitle(value)
                .build(),
        );
    }
    column.append(&list);
    sized(&samples::framed(&column))
}

pub(crate) fn encryption() -> gtk::Widget {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    bar.set_margin_top(10);
    bar.set_margin_bottom(4);
    bar.set_margin_start(12);
    let lock = gtk::Image::from_icon_name("channel-secure-symbolic");
    lock.add_css_class("breve-ink");
    bar.append(&lock);
    bar.append(&text(
        &gettextrs::gettext("Only participants in this conversation can read messages."),
        &["caption"],
    ));
    column.append(&bar);
    column.append(&samples::conversation(&samples::CONVERSATION[..2]));
    sized(&column)
}

pub(crate) fn notifications() -> gtk::Widget {
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    for (title, subtitle, on) in [
        (
            gettextrs::gettext("Direct messages"),
            gettextrs::gettext("Every message"),
            true,
        ),
        (
            gettextrs::gettext("Rooms"),
            gettextrs::gettext("Only mentions"),
            true,
        ),
        (
            gettextrs::gettext("Mention sound"),
            gettextrs::gettext("Play a sound when mentioned"),
            true,
        ),
        (
            gettextrs::gettext("Notification keywords"),
            gettextrs::gettext("slides, Thursday"),
            false,
        ),
    ] {
        let row = adw::ActionRow::builder()
            .title(title)
            .subtitle(subtitle)
            .build();
        if on {
            let switch = gtk::Switch::new();
            switch.set_active(true);
            switch.set_valign(gtk::Align::Center);
            row.add_suffix(&switch);
        }
        list.append(&row);
    }
    let frame = samples::framed(&list);
    frame.remove_css_class("view");
    sized(&frame)
}

const PICTURE_SLOT: i32 = 200;

/// The four layouts with an image each, and the skins, each with a short description.
pub(crate) fn make_it_yours() -> gtk::Widget {
    let column = padded(gtk::Orientation::Vertical, 10);
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    for layout in crate::onboarding::layouts::LAYOUTS {
        let row = adw::ActionRow::builder()
            .title(layout.title())
            .subtitle(layout.body())
            .activatable(false)
            .build();
        // One width for every image keeps the text of each row lined up.
        let slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
        slot.set_width_request(PICTURE_SLOT);
        slot.set_valign(gtk::Align::Center);
        slot.set_margin_top(4);
        slot.set_margin_bottom(4);
        slot.append(&crate::onboarding::layout_choice::picture(layout.id));
        row.add_prefix(&slot);
        list.append(&row);
    }
    column.append(&list);
    let skins = gtk::Grid::builder()
        .column_homogeneous(true)
        .column_spacing(8)
        .row_spacing(2)
        .build();
    for (index, (skin, look)) in [
        ("Breve", gettextrs::gettext("Rounded with motion")),
        ("GNOME", gettextrs::gettext("Native GNOME style")),
        ("Aero", gettextrs::gettext("Windows 7 glass")),
    ]
    .into_iter()
    .enumerate()
    {
        let index = i32::try_from(index).unwrap_or_default();
        let pill = gtk::Button::with_label(skin);
        pill.add_css_class("pill");
        skins.attach(&pill, index, 0, 1, 1);
        let caption = text(&look, &["caption", "dimmed"]);
        caption.set_xalign(0.5);
        caption.set_justify(gtk::Justification::Center);
        skins.attach(&caption, index, 1, 1, 1);
    }
    column.append(&skins);
    sized(&samples::framed(&column))
}

/// Matrix terms with their meanings. This one is text to read and a screen reader reads it,
/// unlike the other examples.
pub(crate) fn words() -> gtk::Widget {
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    for (term, meaning) in [
        (
            gettextrs::gettext("Room"),
            gettextrs::gettext("A group conversation."),
        ),
        (
            gettextrs::gettext("Space"),
            gettextrs::gettext("A collection of rooms, such as for a team or club."),
        ),
        (
            gettextrs::gettext("Direct message"),
            gettextrs::gettext("A private one-on-one conversation."),
        ),
        (
            gettextrs::gettext("Homeserver"),
            gettextrs::gettext("The server hosting your account, such as matrix.org."),
        ),
        (
            gettextrs::gettext("Recovery key"),
            gettextrs::gettext("A secret key that unlocks your encrypted history on new devices."),
        ),
        (
            gettextrs::gettext("Verify"),
            gettextrs::gettext("Confirm that a device belongs to you or someone you trust."),
        ),
    ] {
        let row = adw::ActionRow::builder()
            .title(term)
            .subtitle(meaning)
            .activatable(false)
            .focusable(false)
            .build();
        list.append(&row);
    }
    sized(&list)
}

pub(crate) fn help() -> gtk::Widget {
    open_menu(
        "open-menu-symbolic",
        &gettextrs::gettext("Main menu"),
        &[
            ("system-users-symbolic", gettextrs::gettext("Profiles…")),
            ("emblem-system-symbolic", gettextrs::gettext("Settings")),
            ("help-about-symbolic", gettextrs::gettext("Help")),
        ],
    )
}
