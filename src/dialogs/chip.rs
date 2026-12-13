//! Selection chip shared by Invite People and Forward Message.

use adw::prelude::*;

/// `tooltip` is the hover text, such as a user ID.
pub(crate) fn chip(label: &str, tooltip: &str) -> (gtk::Box, gtk::Button) {
    let text = gtk::Label::builder()
        .label(label)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .max_width_chars(18)
        .margin_start(10)
        .tooltip_text(tooltip)
        .build();
    let remove = gtk::Button::builder()
        .icon_name("window-close-symbolic")
        .valign(gtk::Align::Center)
        .css_classes(["flat", "circular"])
        .tooltip_text(gettextrs::gettext("Remove"))
        .build();
    remove.update_property(&[gtk::accessible::Property::Label(
        &gettextrs::gettext("Remove {name}").replace("{name}", label),
    )]);
    let chip = gtk::Box::builder().spacing(2).css_classes(["card"]).build();
    chip.append(&text);
    chip.append(&remove);
    (chip, remove)
}
