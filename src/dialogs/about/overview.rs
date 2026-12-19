//! About page: app identity, what is new in this build, help links, and contact links.

use adw::prelude::*;

use super::{boxed_list, bullets, column, group, link_out, link_row, paragraph, scrolled};

const NEWS_LINES: usize = 3;

pub(super) fn page(
    parent: &impl IsA<gtk::Widget>,
    show_changes: impl Fn() + 'static,
) -> gtk::ScrolledWindow {
    let column = column();
    column.append(&hero());
    if let Some(card) = news(show_changes) {
        column.append(&card);
    }
    column.append(&help(parent));
    column.append(&contact());
    scrolled(&column)
}

fn hero() -> gtk::Box {
    let hero = gtk::Box::new(gtk::Orientation::Vertical, 6);
    hero.set_halign(gtk::Align::Center);
    hero.set_margin_top(12);
    let icon = gtk::Image::from_icon_name(crate::config::APP_ID);
    icon.set_pixel_size(crate::appearance::scaled(96));
    hero.append(&icon);
    let name = gtk::Label::new(Some(&gettextrs::gettext("Breve")));
    name.add_css_class("title-1");
    hero.append(&name);
    hero.append(&version_button());
    // Same summary as the metainfo, the desktop file and Cargo.toml. `tests/smoke.rs` checks that
    // all four match.
    let comment = gtk::Label::new(Some(&gettextrs::gettext("Instant messenger for Matrix")));
    comment.set_wrap(true);
    comment.set_justify(gtk::Justification::Center);
    comment.add_css_class("dimmed");
    hero.append(&comment);
    hero
}

fn version_button() -> gtk::Button {
    let shown = crate::shell::updates::shown_version();
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let text = gtk::Label::new(Some(&shown));
    text.add_css_class("monospace");
    // At large text sizes the version wraps instead of widening the window.
    text.set_wrap(true);
    text.set_wrap_mode(gtk::pango::WrapMode::Char);
    line.append(&text);
    line.append(&gtk::Image::from_icon_name("edit-copy-symbolic"));
    let button = gtk::Button::builder()
        .child(&line)
        .halign(gtk::Align::Center)
        .tooltip_text(gettextrs::gettext("Copy the version"))
        .build();
    button.add_css_class("pill");
    button.add_css_class("about-version");
    button.update_property(&[gtk::accessible::Property::Label(
        &gettextrs::gettext("Copy the version {version}").replace("{version}", &shown),
    )]);
    button.connect_clicked(move |button| {
        button.clipboard().set_text(&format!("Breve {shown}"));
        crate::support::widgets::toast_near(button, &gettextrs::gettext("Version copied"));
    });
    button
}

// `None` when the changelog has no new changes for this build.
fn news(show_changes: impl Fn() + 'static) -> Option<gtk::Box> {
    let entry = crate::domain::changelog::entry_for(crate::config::VERSION)
        .filter(|entry| entry.new_items().next().is_some())?;
    let card = gtk::Box::new(gtk::Orientation::Vertical, 10);
    card.add_css_class("card");
    card.add_css_class("about-news");

    let head = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    let pill = gtk::Label::new(Some(
        &gettextrs::gettext("New in {version}").replace("{version}", &entry.version),
    ));
    pill.add_css_class("about-pill");
    head.append(&pill);
    let counts = paragraph(&counts(&entry), "dimmed");
    counts.add_css_class("caption");
    counts.set_valign(gtk::Align::Center);
    head.append(&counts);
    card.append(&head);

    if !entry.summary.is_empty() {
        card.append(&paragraph(&entry.summary, "about-lead"));
    }
    card.append(&bullets(entry.new_items().take(NEWS_LINES), false));

    let all = gtk::Button::with_label(&gettextrs::gettext("All Changes"));
    all.add_css_class("suggested-action");
    all.add_css_class("pill");
    all.set_halign(gtk::Align::End);
    all.connect_clicked(move |_| show_changes());
    card.append(&all);
    Some(card)
}

pub(super) fn counts(entry: &crate::domain::changelog::Entry) -> String {
    let new = u32::try_from(entry.new_items().count()).unwrap_or(u32::MAX);
    let repaired = u32::try_from(entry.fixed_items().count()).unwrap_or(u32::MAX);
    let changes =
        gettextrs::ngettext("{n} change", "{n} changes", new).replace("{n}", &new.to_string());
    if repaired == 0 {
        return changes;
    }
    let fixes =
        gettextrs::ngettext("{n} fix", "{n} fixes", repaired).replace("{n}", &repaired.to_string());
    gettextrs::gettext("{changes} and {fixes}")
        .replace("{changes}", &changes)
        .replace("{fixes}", &fixes)
}

fn help(parent: &impl IsA<gtk::Widget>) -> adw::PreferencesGroup {
    let help = group(&gettextrs::gettext("Help"));
    let list = boxed_list();
    list.append(&link_row(
        parent,
        &gettextrs::gettext("Manual"),
        &gettextrs::gettext("Full guide with screenshots and search"),
        |anchor| crate::manual::present(anchor.root().and_downcast().as_ref(), Some("index")),
    ));
    list.append(&link_row(
        parent,
        &gettextrs::gettext("Learn Breve"),
        &gettextrs::gettext("Interactive tour, walkthroughs, and tips"),
        |anchor| crate::manual::present(anchor.root().and_downcast().as_ref(), None),
    ));
    list.append(&link_row(
        parent,
        &gettextrs::gettext("Keyboard Shortcuts"),
        &gettextrs::gettext("Keyboard shortcuts by group"),
        crate::dialogs::shortcuts::present,
    ));
    list.append(&link_row(
        parent,
        &gettextrs::gettext("Slash Commands"),
        &gettextrs::gettext("Composer commands starting with /"),
        crate::chat::present_command_reference,
    ));
    help.add(&list);
    help
}

fn contact() -> adw::PreferencesGroup {
    let contact = group(&gettextrs::gettext("Get in Touch"));
    let list = boxed_list();
    list.append(&link_out(
        &gettextrs::gettext("Ask in the Matrix Room"),
        "#breve:mozilla.org",
        crate::config::SUPPORT_ROOM_URI.to_owned(),
    ));
    list.append(&link_out(
        &gettextrs::gettext("Report a Problem"),
        &gettextrs::gettext(
            "Opens GitHub Issues, which needs a GitHub account. Attach the diagnostics from Settings.",
        ),
        crate::config::ISSUES.to_owned(),
    ));
    list.append(&link_out(
        &gettextrs::gettext("Website"),
        &gettextrs::gettext("Home page and downloads"),
        crate::config::WEBSITE.to_owned(),
    ));
    contact.add(&list);
    contact
}
