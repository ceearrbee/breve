//! Real row widgets with sample users and messages for onboarding. The model objects have no client
//! and send no request, and samples ignore pointer and focus (see [`make_static`]).

use adw::prelude::*;

use crate::models::{ItemKind, RoomObject, TimelineItemObject};
use crate::support::i18n::N_;

#[derive(Clone)]
pub(crate) struct SampleRoom {
    pub(crate) name: &'static str,
    pub(crate) last_message: &'static str,
    pub(crate) unread: u32,
    /// Minutes since the last message. A small value plays the active-conversation animation.
    pub(crate) minutes_ago: u64,
    /// Other user's status line in a direct message. It is empty for a room.
    pub(crate) status: &'static str,
}

pub(crate) struct SampleLine {
    pub(crate) sender: &'static str,
    pub(crate) body: &'static str,
    pub(crate) own: bool,
    pub(crate) replies: u32,
}

pub(crate) const ROOMS: [SampleRoom; 3] = [
    SampleRoom {
        name: N_("Priya Shah"),
        last_message: N_("The slides are ready."),
        unread: 2,
        minutes_ago: 12,
        status: N_("🏢 At the office"),
    },
    SampleRoom {
        name: N_("Book Club"),
        last_message: N_("Sam: Chapter four for Thursday?"),
        unread: 0,
        minutes_ago: 45,
        status: "",
    },
    SampleRoom {
        name: N_("Family"),
        last_message: N_("Mom: Photos from the weekend"),
        unread: 5,
        minutes_ago: 90,
        status: "",
    },
];

pub(crate) const CONVERSATION: [SampleLine; 3] = [
    SampleLine {
        sender: N_("Priya Shah"),
        body: N_("Can you look at the slides before the meeting?"),
        own: false,
        replies: 0,
    },
    SampleLine {
        sender: N_("You"),
        body: N_("Yes, I'll send my notes in an hour."),
        own: true,
        replies: 0,
    },
    SampleLine {
        sender: N_("Priya Shah"),
        body: N_("Thank you!"),
        own: false,
        replies: 0,
    },
];

pub(crate) const FAMILY: [SampleLine; 2] = [
    SampleLine {
        sender: N_("Mom"),
        body: N_("Photos from the weekend are in the album."),
        own: false,
        replies: 0,
    },
    SampleLine {
        sender: N_("You"),
        body: N_("They look great. Thank you!"),
        own: true,
        replies: 0,
    },
];

pub(crate) const THREAD: [SampleLine; 2] = [
    SampleLine {
        sender: N_("Sam Okafor"),
        body: N_("Which book do we read next?"),
        own: false,
        replies: 4,
    },
    SampleLine {
        sender: N_("Lena Novak"),
        body: N_("The meeting is at seven on Thursday."),
        own: false,
        replies: 0,
    },
];

/// Makes `widget` ignore pointer and focus and hides it from screen readers.
pub(crate) fn make_static(widget: &gtk::Widget) {
    widget.set_can_target(false);
    widget.set_can_focus(false);
    widget.set_focusable(false);
    widget.set_accessible_role(gtk::AccessibleRole::Presentation);
}

pub(crate) fn framed(child: &impl IsA<gtk::Widget>) -> gtk::Box {
    let frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
    if let Some(class) = crate::appearance::room_skin_class(&crate::appearance::app_skin()) {
        frame.add_css_class(&class);
    }
    frame.add_css_class("card");
    frame.add_css_class("view");
    frame.add_css_class("onboarding-sample");
    frame.set_overflow(gtk::Overflow::Hidden);
    frame.append(child);
    make_static(frame.upcast_ref());
    frame
}

/// Like [`framed`] but takes pointer and keyboard input. Wrap rows that belong to no real room,
/// such as message rows, with [`make_static`].
pub(crate) fn framed_live(child: &impl IsA<gtk::Widget>) -> gtk::Box {
    let frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
    if let Some(class) = crate::appearance::room_skin_class(&crate::appearance::app_skin()) {
        frame.add_css_class(&class);
    }
    frame.add_css_class("card");
    frame.add_css_class("view");
    frame.add_css_class("onboarding-sample");
    frame.set_overflow(gtk::Overflow::Hidden);
    frame.append(child);
    frame
}

/// Static message row for examples that add a message the user typed.
pub(crate) fn message_line(sender: &str, body: &str, own: bool) -> gtk::Widget {
    let (row, _) = message_row_with_replies(sender, body, own, false, 0);
    make_static(&row);
    row
}

/// Message rows that ignore the pointer, for use inside an interactive example.
pub(crate) fn still_messages(lines: &[SampleLine]) -> gtk::Box {
    let list = message_list(lines);
    make_static(list.upcast_ref());
    list
}

pub(crate) fn buddy_list(rooms: &[SampleRoom]) -> gtk::Box {
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    list.add_css_class("roster-list");
    let now = crate::support::time::now_ms();
    for (index, sample) in rooms.iter().enumerate() {
        let room: RoomObject = glib::Object::new();
        room.set_room_id(format!("!sample{index}:example.org"));
        room.set_display_name(gettextrs::gettext(sample.name));
        room.set_last_message(gettextrs::gettext(sample.last_message));
        room.set_unread_count(sample.unread);
        room.set_has_unread(sample.unread > 0);
        room.set_last_ts(now.saturating_sub(sample.minutes_ago * 60_000));
        if !sample.status.is_empty() {
            room.set_is_direct(true);
            room.set_partner_status(gettextrs::gettext(sample.status));
        }
        let row = crate::roster::row::RoomRow::default();
        row.bind(&room);
        list.append(&row);
    }
    framed(&list)
}

#[cfg(test)]
pub(crate) fn message_row(sender: &str, body: &str, own: bool, mention: bool) -> gtk::Widget {
    message_row_with_replies(sender, body, own, mention, 0).0
}

// Returns the row and its item, with `replies` thread replies.
fn message_row_with_replies(
    sender: &str,
    body: &str,
    own: bool,
    mention: bool,
    replies: u32,
) -> (gtk::Widget, TimelineItemObject) {
    let item: TimelineItemObject = glib::Object::new();
    item.set_reply_count(replies);
    item.set_kind(ItemKind::Message);
    item.set_sender(sender);
    item.set_timestamp("14:35");
    item.set_body(body);
    item.set_is_own(own);
    item.set_highlighted(mention);
    let row = crate::chat::ChatRow::default();
    row.bind_item(&item, None);
    // Bump the revision so the mention tint refreshes.
    item.set_revision(item.revision().wrapping_add(1));
    (row.upcast(), item)
}

pub(crate) fn reply(sender: &str, quoted: &str, answer: &str) -> gtk::Box {
    let item: TimelineItemObject = glib::Object::new();
    item.set_kind(ItemKind::Message);
    item.set_sender(gettextrs::gettext("You"));
    item.set_timestamp("14:36");
    item.set_body(answer);
    item.set_is_own(true);
    item.set_reply_quote(format!(
        "↩ {}: {}",
        glib::markup_escape_text(sender),
        glib::markup_escape_text(quoted)
    ));
    let row = crate::chat::ChatRow::default();
    row.bind_item(&item, None);
    item.set_revision(item.revision().wrapping_add(1));
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    list.add_css_class("message-list");
    if let Some(class) = crate::chat::list_class(crate::settings::message_style()) {
        list.add_css_class(class);
    }
    list.append(&row);
    framed(&list)
}

fn message_list(lines: &[SampleLine]) -> gtk::Box {
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    list.add_css_class("message-list");
    if let Some(class) = crate::chat::list_class(crate::settings::message_style()) {
        list.add_css_class(class);
    }
    for line in lines {
        let (row, _) = message_row_with_replies(
            &gettextrs::gettext(line.sender),
            &gettextrs::gettext(line.body),
            line.own,
            false,
            line.replies,
        );
        list.append(&row);
    }
    list
}

pub(crate) fn conversation(lines: &[SampleLine]) -> gtk::Box {
    framed(&message_list(lines))
}

#[cfg(test)]
pub(crate) fn tab_strip(titles: &[&str], selected: usize) -> adw::TabBar {
    let view = adw::TabView::new();
    for title in titles {
        let page = view.append(&gtk::Label::new(Some(title)));
        page.set_title(title);
    }
    if let Some(page) = u32::try_from(selected)
        .ok()
        .filter(|index| *index < view.n_pages().cast_unsigned())
        .map(|index| view.nth_page(index.cast_signed()))
    {
        view.set_selected_page(&page);
    }
    let bar = adw::TabBar::new();
    bar.set_view(Some(&view));
    bar.set_autohide(false);
    bar
}

/// Stands in for the composer in `chat.blp`, which needs a room. It has the same classes and icons.
#[cfg(test)]
pub(crate) fn composer() -> gtk::Box {
    let tray = gtk::Box::new(gtk::Orientation::Vertical, 2);
    tray.add_css_class("composer");
    let field = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    field.add_css_class("composer-box");
    let icon_button = |icon: &str, class: &str| {
        let button = gtk::Button::from_icon_name(icon);
        button.add_css_class("flat");
        button.add_css_class(class);
        button.set_valign(gtk::Align::End);
        button
    };
    field.append(&icon_button("mail-attachment-symbolic", "action-attach"));
    let text = gtk::Label::new(Some(&gettextrs::gettext("Write a message…")));
    text.add_css_class("composer-placeholder");
    text.set_xalign(0.0);
    text.set_hexpand(true);
    field.append(&text);
    field.append(&icon_button("face-smile-symbolic", "action-emoji"));
    field.append(&icon_button("format-text-rich-symbolic", "action-format"));
    let send = gtk::Button::from_icon_name("breve-send-symbolic");
    send.add_css_class("suggested-action");
    send.add_css_class("composer-send");
    send.set_valign(gtk::Align::End);
    send.set_sensitive(false);
    field.append(&send);
    tray.append(&field);
    let status = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    status.add_css_class("composer-status");
    tray.append(&status);
    tray
}

#[cfg(test)]
pub(crate) fn window_in_small() -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let list = buddy_list(&ROOMS);
    list.set_size_request(200, -1);
    let chat = conversation(&CONVERSATION[..2]);
    chat.set_hexpand(true);
    row.append(&list);
    row.append(&chat);
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(widget: &gtk::Widget) -> Vec<gtk::Widget> {
        let mut out = Vec::new();
        let mut child = widget.first_child();
        while let Some(current) = child {
            child = current.next_sibling();
            out.push(current);
        }
        out
    }

    fn count<T: IsA<gtk::Widget>>(widget: &gtk::Widget) -> usize {
        usize::from(widget.is::<T>()) + children(widget).iter().map(count::<T>).sum::<usize>()
    }

    #[gtk::test]
    fn buddy_list_row_per_sample() {
        skip_without_gtk!();
        let list = buddy_list(&ROOMS);
        assert_eq!(
            count::<crate::roster::row::RoomRow>(list.upcast_ref()),
            ROOMS.len()
        );
    }

    #[gtk::test]
    fn conversation_real_row_per_line() {
        skip_without_gtk!();
        let pane = conversation(&CONVERSATION);
        assert_eq!(
            count::<crate::chat::ChatRow>(pane.upcast_ref()),
            CONVERSATION.len()
        );
    }

    #[gtk::test]
    fn thread_sample_carries_reply_count() {
        skip_without_gtk!();
        let (_, item) = message_row_with_replies("Sam", "Which book?", false, false, 4);
        assert_eq!(item.reply_count(), 4);
        let pane = conversation(&THREAD);
        assert_eq!(
            count::<crate::chat::ChatRow>(pane.upcast_ref()),
            THREAD.len()
        );
    }

    #[gtk::test]
    fn sample_ignores_pointer_and_focus() {
        skip_without_gtk!();
        for sample in [buddy_list(&ROOMS), conversation(&CONVERSATION)] {
            assert!(!sample.can_target());
            assert!(!sample.can_focus());
        }
    }

    #[gtk::test]
    fn bad_tab_index_selects_first() {
        skip_without_gtk!();
        let bar = tab_strip(&["One", "Two"], 9);
        let view = bar.view().expect("a view");
        assert_eq!(view.n_pages(), 2);
        assert_eq!(
            view.selected_page().map(|page| page.title()),
            Some("One".into())
        );
    }
}
