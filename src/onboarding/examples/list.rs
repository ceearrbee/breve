//! The examples for the buddy list, its icon column, the user's own name, and Home.

use adw::prelude::*;

use super::{autoplay, heading, open_menu, padded, sized, text, with_hint};
use crate::shell::samples;
use crate::support::widgets::SetClass;

#[cfg(test)]
pub(crate) fn overview() -> gtk::Widget {
    samples::window_in_small().upcast()
}

pub(crate) fn tour_overview() -> gtk::Widget {
    let picture = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Contain)
        .can_shrink(true)
        .height_request(250)
        .overflow(gtk::Overflow::Hidden)
        .css_classes(["layout-picture"])
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let sync_pic = weak!(picture, move || {
        let path = if adw::StyleManager::default().is_dark() {
            "/io/github/ceearrbee/Breve/pictures/dark/tour-window.png"
        } else {
            "/io/github/ceearrbee/Breve/pictures/tour-window.png"
        };
        picture.set_resource(Some(path));
    });
    sync_pic();
    let handler = adw::StyleManager::default().connect_dark_notify(move |_| sync_pic());
    crate::support::widgets::on_destroy(&picture, move || {
        adw::StyleManager::default().disconnect(handler);
    });
    adw::Bin::builder().child(&picture).build().upcast()
}

pub(crate) fn buddy_list() -> gtk::Widget {
    sized(&samples::buddy_list(&samples::ROOMS))
}

// One icon-column filter: icon, name, description and the sample conversations it keeps.
type Filter = (
    &'static str,
    String,
    String,
    fn(&samples::SampleRoom) -> bool,
);

/// Icon column beside a small buddy list. Each icon filters it and shows its description below.
pub(crate) fn icon_strip() -> gtk::Widget {
    let filters: [Filter; 4] = [
        (
            "view-grid-symbolic",
            gettextrs::gettext("All conversations"),
            gettextrs::gettext("All conversations"),
            |_| true,
        ),
        (
            "system-users-symbolic",
            gettextrs::gettext("Direct messages"),
            gettextrs::gettext("Direct messages only"),
            |room| room.name == samples::ROOMS[0].name,
        ),
        (
            "starred-symbolic",
            gettextrs::gettext("Favorites"),
            gettextrs::gettext("Favorites only"),
            |room| room.name == samples::ROOMS[2].name,
        ),
        (
            "mail-unread-symbolic",
            gettextrs::gettext("Unread"),
            gettextrs::gettext("Conversations with unread messages"),
            |room| room.unread > 0,
        ),
    ];
    let stack = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::Crossfade)
        .vhomogeneous(false)
        .build();
    let column = gtk::Box::new(gtk::Orientation::Vertical, 6);
    column.set_margin_top(8);
    column.set_margin_bottom(8);
    column.set_margin_start(6);
    column.set_margin_end(6);
    column.add_css_class("rail-head");
    let home = gtk::Image::from_icon_name("user-home-symbolic");
    home.set_margin_bottom(4);
    column.append(&home);
    let mut buttons: Vec<gtk::ToggleButton> = Vec::new();
    for (index, (icon, name, meaning, keep)) in filters.iter().enumerate() {
        let rooms: Vec<samples::SampleRoom> = samples::ROOMS
            .iter()
            .filter(|room| keep(room))
            .map(samples::SampleRoom::clone)
            .collect();
        let page = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let list = samples::buddy_list(&rooms);
        list.set_vexpand(true);
        page.append(&list);
        page.append(&text(&format!("{name}: {meaning}"), &["caption", "dimmed"]));
        stack.add_named(&page, Some(&index.to_string()));
        let button = gtk::ToggleButton::builder()
            .icon_name(*icon)
            .tooltip_text(name.as_str())
            .active(index == 0)
            .build();
        button.add_css_class("flat");
        button.update_property(&[gtk::accessible::Property::Label(name)]);
        if let Some(first) = buttons.first() {
            button.set_group(Some(first));
        }
        let target = stack.clone();
        button.connect_toggled(move |button| {
            if button.is_active() {
                target.set_visible_child_name(&index.to_string());
            }
        });
        column.append(&button);
        buttons.push(button);
    }
    column.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    for name in [gettextrs::gettext("Book Club"), gettextrs::gettext("Work")] {
        let avatar = adw::Avatar::new(28, Some(&name), true);
        avatar.set_halign(gtk::Align::Center);
        column.append(&avatar);
    }
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.append(&column);
    stack.set_hexpand(true);
    stack.set_margin_top(8);
    stack.set_margin_end(8);
    stack.set_margin_bottom(8);
    row.append(&stack);
    let frame = samples::framed_live(&row);
    autoplay(&frame, 1600, move |step| {
        if let Some(button) = buttons.get((step + 1) % buttons.len()) {
            button.set_active(true);
        }
    });
    with_hint(
        &frame,
        &gettextrs::gettext("Try it: select an icon to filter the list."),
    )
}

pub(crate) fn collapse() -> gtk::Widget {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.set_homogeneous(true);
    let names = padded(gtk::Orientation::Vertical, 8);
    for room in &samples::ROOMS {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let name = gettextrs::gettext(room.name);
        line.append(&adw::Avatar::new(24, Some(&name), true));
        line.append(&text(&name, &["caption"]));
        names.append(&line);
    }
    let avatars = padded(gtk::Orientation::Vertical, 8);
    for room in &samples::ROOMS {
        let name = gettextrs::gettext(room.name);
        let avatar = adw::Avatar::new(28, Some(&name), true);
        avatar.set_halign(gtk::Align::Center);
        avatars.append(&avatar);
    }
    let away = padded(gtk::Orientation::Vertical, 8);
    for icon in [
        "user-home-symbolic",
        "view-grid-symbolic",
        "starred-symbolic",
    ] {
        let image = gtk::Image::from_icon_name(icon);
        image.set_halign(gtk::Align::Center);
        away.append(&image);
    }
    let mut frames = Vec::new();
    for (stage, caption) in [
        (names, gettextrs::gettext("1. Names")),
        (avatars, gettextrs::gettext("2. Pictures")),
        (away, gettextrs::gettext("3. Icons only")),
    ] {
        let column = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let frame = samples::framed(&stage);
        column.append(&frame);
        let label = gtk::Label::new(Some(&caption));
        label.add_css_class("caption");
        column.append(&label);
        row.append(&column);
        frames.push(frame);
    }
    let auto = frames.clone();
    autoplay(&row, 1300, move |step| {
        for (index, frame) in auto.iter().enumerate() {
            frame.set_class("onboarding-spot", index == step % auto.len());
        }
    });
    sized(&row)
}

pub(crate) fn account() -> gtk::Widget {
    let row = padded(gtk::Orientation::Horizontal, 12);
    row.add_css_class("identity-card");
    let name = gettextrs::gettext("Alex Morgan");
    let avatar = adw::Avatar::new(48, Some(&name), true);
    avatar.set_valign(gtk::Align::Start);
    row.append(&avatar);
    let words = gtk::Box::new(gtk::Orientation::Vertical, 4);
    words.append(&text(&name, &["heading"]));
    let state = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    dot.add_css_class("presence");
    dot.add_css_class("online");
    dot.set_valign(gtk::Align::Center);
    state.append(&dot);
    state.append(&text(&gettextrs::gettext("Available"), &["caption"]));
    words.append(&state);
    words.append(&text(
        &format!("🎧 {}", gettextrs::gettext("In a meeting until three")),
        &["caption", "dimmed"],
    ));
    row.append(&words);
    sized(&samples::framed(&row))
}

pub(crate) fn home() -> gtk::Widget {
    let column = padded(gtk::Orientation::Vertical, 8);
    column.append(&heading(&gettextrs::gettext("2 unread conversations")));
    let chips = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    for (index, name) in [
        gettextrs::gettext("All"),
        gettextrs::gettext("Friends"),
        gettextrs::gettext("Work"),
    ]
    .iter()
    .enumerate()
    {
        chips.append(
            &gtk::ToggleButton::builder()
                .label(name)
                .active(index == 0)
                .css_classes(["space-chip-filter"])
                .build(),
        );
    }
    column.append(&chips);
    column.append(&heading(&gettextrs::gettext("Direct Messages")));
    column.append(&samples::buddy_list(&samples::ROOMS[..1]));
    column.append(&heading(&gettextrs::gettext("Rooms")));
    column.append(&samples::buddy_list(&samples::ROOMS[2..3]));
    sized(&samples::framed(&column))
}

pub(crate) fn start() -> gtk::Widget {
    open_menu(
        "list-add-symbolic",
        &gettextrs::gettext("New or join"),
        &[
            (
                "avatar-default-symbolic",
                gettextrs::gettext("New Direct Message…"),
            ),
            ("system-users-symbolic", gettextrs::gettext("New Room…")),
            ("view-grid-symbolic", gettextrs::gettext("New Space…")),
            ("system-search-symbolic", gettextrs::gettext("Join a Room…")),
        ],
    )
}
