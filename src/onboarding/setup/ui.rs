//! Shared layout helpers for Welcome Setup pages.

use adw::prelude::*;

pub(super) fn column(spacing: i32) -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(spacing)
        .margin_top(18)
        .margin_bottom(18)
        .margin_start(24)
        .margin_end(24)
        .valign(gtk::Align::Center)
        .build()
}

pub(super) fn heading(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .wrap(true)
        .justify(gtk::Justification::Center)
        .css_classes(["title-2"])
        .accessible_role(gtk::AccessibleRole::Heading)
        .build()
}

pub(super) fn clamp(child: &impl IsA<gtk::Widget>, width: i32) -> gtk::Widget {
    adw::Clamp::builder()
        .maximum_size(width)
        .tightening_threshold(width)
        .child(child)
        .build()
        .upcast()
}

pub(super) fn action_row(title: &str, subtitle: &str, action: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle(subtitle)
        .activatable(true)
        .action_name(action)
        .build();
    row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    row
}

pub(super) fn on_style_change(owner: &impl IsA<gtk::Widget>, redraw: impl Fn() + 'static) {
    let handler = adw::StyleManager::default().connect_dark_notify(move |_| redraw());
    crate::support::widgets::on_destroy(owner, move || {
        adw::StyleManager::default().disconnect(handler);
    });
}
