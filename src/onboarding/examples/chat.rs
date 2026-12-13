//! Tour examples for the parts of a conversation. Most are interactive.

use adw::prelude::*;

use super::{autoplay, autoplay_steps, heading, padded, sized, text, with_hint};
use crate::shell::samples;

/// Three tabs with their own conversations. They switch automatically until the user selects one.
pub(crate) fn tabs() -> gtk::Widget {
    let view = adw::TabView::new();
    for (room, lines) in samples::ROOMS.iter().zip([
        &samples::CONVERSATION[..2],
        &samples::THREAD[..],
        &samples::FAMILY[..],
    ]) {
        let title = gettextrs::gettext(room.name);
        let page = view.append(&samples::still_messages(lines));
        page.set_title(&title);
    }
    let bar = adw::TabBar::new();
    bar.set_view(Some(&view));
    bar.set_autohide(false);
    // The tabs sit in the conversation's bar, beside its tools.
    bar.add_css_class("inline");
    bar.set_hexpand(true);
    let header = adw::HeaderBar::new();
    header.add_css_class("room-header");
    header.set_show_start_title_buttons(false);
    header.set_show_end_title_buttons(false);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row.append(&bar);
    for icon in [
        "system-search-symbolic",
        "sidebar-show-right-symbolic",
        "view-more-symbolic",
    ] {
        let button = gtk::Button::from_icon_name(icon);
        button.set_can_target(false);
        row.append(&button);
    }
    header.set_title_widget(Some(&row));
    // A tab in an example can't be dragged out: there is no second window.
    view.connect_create_window(|_| None);
    view.connect_close_page(|view, page| {
        view.close_page_finish(page, false);
        glib::Propagation::Stop
    });
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    column.append(&header);
    column.append(&view);
    let frame = samples::framed_live(&column);
    let auto = view;
    autoplay(&frame, 1700, move |step| {
        let index = i32::try_from((step + 1) % 3).unwrap_or(0);
        auto.set_selected_page(&auto.nth_page(index));
    });
    with_hint(&frame, &gettextrs::gettext("Try it: select a tab."))
}

/// A conversation with a working composer. The example first types one message by itself.
pub(crate) fn composer() -> gtk::Widget {
    let list = samples::still_messages(&samples::CONVERSATION[..2]);
    let entry = gtk::Entry::builder()
        .placeholder_text(gettextrs::gettext("Write a message…"))
        .hexpand(true)
        .build();
    entry.add_css_class("flat");
    let send = gtk::Button::from_icon_name("breve-send-symbolic");
    send.add_css_class("suggested-action");
    send.add_css_class("composer-send");
    crate::support::widgets::name_control(&send, &gettextrs::gettext("Send"));
    let emoji = gtk::Button::from_icon_name("face-smile-symbolic");
    emoji.add_css_class("flat");
    crate::support::widgets::name_control(
        &emoji,
        &gettextrs::gettext("Emoji, GIFs, stickers and search"),
    );
    let field = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    field.add_css_class("composer-box");
    field.append(&entry);
    field.append(&emoji);
    field.append(&send);
    let bar = gtk::Box::new(gtk::Orientation::Vertical, 0);
    bar.add_css_class("composer");
    bar.append(&field);
    // Weak references: the entry and the button hold this closure, and a strong
    // reference to the entry would keep the example alive after the tour.
    let deliver = {
        let (list, entry) = (list.downgrade(), entry.downgrade());
        move || {
            let (Some(list), Some(entry)) = (list.upgrade(), entry.upgrade()) else {
                return;
            };
            let body = entry.text().trim().to_owned();
            if body.is_empty() {
                return;
            }
            let row = samples::message_line(&gettextrs::gettext("You"), &body, true);
            list.append(&row);
            entry.set_text("");
        }
    };
    let on_enter = deliver.clone();
    entry.connect_activate(move |_| on_enter());
    let on_send = deliver.clone();
    send.connect_clicked(move |_| on_send());
    // The button is insensitive while the entry is blank.
    send.set_sensitive(false);
    let waits = send.downgrade();
    entry.connect_changed(move |entry| {
        if let Some(waits) = waits.upgrade() {
            waits.set_sensitive(crate::chat::can_submit(&entry.text()));
        }
    });
    let (target, into) = (entry.clone(), entry);
    emoji.connect_clicked(move |_| {
        let at = target.text().chars().count();
        target.insert_text("🙂", &mut i32::try_from(at).unwrap_or(0));
    });
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    column.append(&list);
    column.append(&bar);
    let frame = samples::framed_live(&column);
    let demo: Vec<char> = gettextrs::gettext("See you on Thursday!").chars().collect();
    // One step per letter, then the send. The timer ends with the demo.
    let steps = demo.len() + 1;
    autoplay_steps(&frame, 140, steps, move |step| {
        if let Some(typed) = demo.get(..=step) {
            into.set_text(&typed.iter().collect::<String>());
        } else {
            deliver();
        }
    });
    with_hint(
        &frame,
        &gettextrs::gettext("Try it: type a message and press Enter."),
    )
}

pub(crate) fn threads() -> gtk::Widget {
    sized(&samples::conversation(&samples::THREAD))
}

/// Picker opened by the expression button. A selected emoji appears in the line below.
pub(crate) fn expression() -> gtk::Widget {
    let column = padded(gtk::Orientation::Vertical, 10);
    let stack = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::Crossfade)
        .vhomogeneous(true)
        .build();
    let chosen = text("", &["title-4"]);
    chosen.set_halign(gtk::Align::Center);
    stack.add_named(&emoji_grid(&chosen), Some("0"));
    stack.add_named(&tiles("image-x-generic-symbolic", "GIF"), Some("1"));
    stack.add_named(&tiles("face-laugh-symbolic", ""), Some("2"));
    let search = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let entry = gtk::SearchEntry::new();
    entry.set_text(&gettextrs::gettext("book club"));
    search.append(&entry);
    search.append(&text(
        &gettextrs::gettext("Web and image results from DuckDuckGo, Wikipedia and Openverse"),
        &["caption", "dimmed"],
    ));
    stack.add_named(&search, Some("3"));
    let tabs = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    tabs.add_css_class("linked");
    tabs.set_halign(gtk::Align::Center);
    let mut buttons: Vec<gtk::ToggleButton> = Vec::new();
    for (index, name) in [
        gettextrs::gettext("Emoji"),
        gettextrs::gettext("GIFs"),
        gettextrs::gettext("Stickers"),
        gettextrs::gettext("Search"),
    ]
    .iter()
    .enumerate()
    {
        let tab = gtk::ToggleButton::with_label(name);
        tab.set_active(index == 0);
        if let Some(first) = buttons.first() {
            tab.set_group(Some(first));
        }
        let target = stack.clone();
        tab.connect_toggled(move |tab| {
            if tab.is_active() {
                target.set_visible_child_name(&index.to_string());
            }
        });
        tabs.append(&tab);
        buttons.push(tab);
    }
    column.append(&tabs);
    column.append(&stack);
    column.append(&chosen);
    let frame = samples::framed_live(&column);
    autoplay(&frame, 1600, move |step| {
        if let Some(tab) = buttons.get((step + 1) % buttons.len()) {
            tab.set_active(true);
        }
    });
    with_hint(
        &frame,
        &gettextrs::gettext("Try it: select a tab, then an emoji."),
    )
}

fn emoji_grid(chosen: &gtk::Label) -> gtk::Grid {
    let grid = gtk::Grid::builder()
        .column_spacing(4)
        .row_spacing(4)
        .halign(gtk::Align::Center)
        .build();
    for (index, emoji) in [
        "😀", "😂", "😍", "👍", "🎉", "❤️", "🙏", "🔥", "😢", "🤔", "👀", "✅",
    ]
    .iter()
    .enumerate()
    {
        let button = gtk::Button::with_label(emoji);
        button.add_css_class("flat");
        let chosen = chosen.clone();
        let emoji = (*emoji).to_owned();
        button.connect_clicked(move |_| chosen.set_label(&format!("{}{emoji}", chosen.label())));
        let index = i32::try_from(index).unwrap_or(0);
        grid.attach(&button, index % 6, index / 6, 1, 1);
    }
    grid
}

fn tiles(icon: &str, caption: &str) -> gtk::Grid {
    let grid = gtk::Grid::builder()
        .column_spacing(8)
        .row_spacing(8)
        .halign(gtk::Align::Center)
        .build();
    for index in 0..6 {
        let tile = gtk::Box::new(gtk::Orientation::Vertical, 0);
        tile.add_css_class("card");
        tile.set_size_request(56, 40);
        let image = gtk::Image::from_icon_name(icon);
        image.set_vexpand(true);
        tile.append(&image);
        if !caption.is_empty() {
            tile.append(&text(caption, &["caption", "dimmed"]));
        }
        grid.attach(&tile, index % 3, index / 3, 1, 1);
    }
    grid
}

pub(crate) fn attachments() -> gtk::Widget {
    let column = padded(gtk::Orientation::Vertical, 10);
    column.append(&text(&gettextrs::gettext("Send 1 Picture?"), &["heading"]));
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let thumb = gtk::Box::new(gtk::Orientation::Vertical, 0);
    thumb.add_css_class("card");
    thumb.set_size_request(72, 56);
    let image = gtk::Image::from_icon_name("image-x-generic-symbolic");
    image.set_pixel_size(32);
    image.set_vexpand(true);
    thumb.append(&image);
    row.append(&thumb);
    let words = gtk::Box::new(gtk::Orientation::Vertical, 2);
    words.set_valign(gtk::Align::Center);
    words.append(&text("weekend.jpg", &[]));
    words.append(&text("1920 × 1080 · 2.4 MB", &["caption", "dimmed"]));
    row.append(&words);
    column.append(&row);
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    buttons.set_halign(gtk::Align::End);
    buttons.append(&gtk::Button::with_label(&gettextrs::gettext("Cancel")));
    let send = gtk::Button::with_label(&gettextrs::gettext("Send"));
    send.add_css_class("suggested-action");
    buttons.append(&send);
    column.append(&buttons);
    sized(&samples::framed(&column))
}

pub(crate) fn reactions() -> gtk::Widget {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let first = &samples::CONVERSATION[0];
    column.append(&samples::still_messages(std::slice::from_ref(first)));
    let chips = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    chips.set_margin_start(56);
    chips.set_margin_top(6);
    chips.set_margin_bottom(6);
    let mut pills = Vec::new();
    for (emoji, count) in [("👍", 3_u32), ("🎉", 1)] {
        let pill = gtk::ToggleButton::with_label(&format!("{emoji} {count}"));
        pill.add_css_class("pill");
        pill.add_css_class("reaction");
        let emoji = emoji.to_owned();
        pill.connect_toggled(move |pill| {
            let now = count + u32::from(pill.is_active());
            pill.set_label(&format!("{emoji} {now}"));
        });
        chips.append(&pill);
        pills.push(pill);
    }
    column.append(&chips);
    let reply = samples::reply(
        &gettextrs::gettext(first.sender),
        &gettextrs::gettext(first.body),
        &gettextrs::gettext("Yes, I'll send my notes in an hour."),
    );
    samples::make_static(reply.upcast_ref());
    column.append(&reply);
    let frame = samples::framed_live(&column);
    autoplay(&frame, 1200, move |step| {
        if let Some(pill) = pills.first() {
            pill.set_active(step % 2 == 0);
        }
    });
    with_hint(
        &frame,
        &gettextrs::gettext("Try it: select a reaction to add yours."),
    )
}

pub(crate) fn find() -> gtk::Widget {
    let column = padded(gtk::Orientation::Vertical, 8);
    let entry = gtk::SearchEntry::new();
    entry.set_text(&gettextrs::gettext("slides"));
    column.append(&entry);
    column.append(&heading(&gettextrs::gettext("2 results")));
    for line in &samples::CONVERSATION[..1] {
        column.append(&text(
            &format!(
                "{} · {}",
                gettextrs::gettext(line.sender),
                gettextrs::gettext(line.body)
            ),
            &["caption"],
        ));
    }
    column.append(&text(
        &gettextrs::gettext("Priya Shah · The slides are ready."),
        &["caption"],
    ));
    let tools = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    tools.set_margin_top(6);
    for label in [
        gettextrs::gettext("Go to a Date"),
        gettextrs::gettext("Files and Widgets"),
    ] {
        tools.append(&gtk::Button::with_label(&label));
    }
    column.append(&tools);
    sized(&samples::framed(&column))
}
