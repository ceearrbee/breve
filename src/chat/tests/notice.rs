//! How an `m.notice` looks on its row.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::*;
use crate::models::ItemKind;
use crate::settings::MessageStyle;

fn bot_message(grouped: bool) -> crate::models::TimelineItemObject {
    let item = item_of(ItemKind::Message);
    item.set_sender("Backup Bot");
    item.set_body("Backup done");
    item.set_grouped(grouped);
    item
}

#[test]
fn notice_mark_clears_on_recycle() {
    skip_without_gtk!();

    let item = item_of(ItemKind::Message);
    item.set_sender("Backup Bot");
    item.set_body("Backup done");
    let row = row_for(&item);
    crate::test_support::pump();
    let imp = row.imp();
    assert!(!imp.notice_mark.get_visible(), "no mark");
    assert!(!imp.body_label.has_css_class("notice"));

    row.show_notice(true);
    assert!(imp.notice_mark.get_visible());
    assert!(imp.body_label.has_css_class("notice"));
    let word = imp
        .notice_mark
        .last_child()
        .and_downcast::<gtk::Label>()
        .expect("the mark ends in a word");
    assert_eq!(word.label(), "Notice");
    assert!(
        !imp.notice_mark.is_ancestor(&imp.header_box.get()),
        "mark outside header"
    );
    assert_eq!(
        imp.notice_mark.parent(),
        imp.body_label.parent(),
        "mark in body column"
    );

    item.set_revision(item.revision().wrapping_add(1));
    crate::test_support::pump();
    assert!(!imp.notice_mark.get_visible());
    assert!(!imp.body_label.has_css_class("notice"));
}

// Binds a real SDK `m.notice` so the content refresh runs; `show_notice` alone proves less.
#[test]
fn sdk_notice_marked_on_refresh() {
    use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;

    skip_without_gtk!();
    let notice = super::emote::item_of_event(
        RoomMessageEventContent::notice_plain("Backup done"),
        "Backup Bot",
    );
    assert!(notice.is_notice());
    let row = row_for(&notice);
    crate::test_support::pump();
    let imp = row.imp();
    assert!(imp.notice_mark.get_visible(), "refresh shows mark");
    assert!(imp.body_label.has_css_class("notice"));

    notice.set_revision(notice.revision().wrapping_add(1));
    crate::test_support::pump();
    assert!(imp.notice_mark.get_visible());
    assert!(imp.body_label.has_css_class("notice"));

    let message = super::emote::item_of_event(
        RoomMessageEventContent::text_plain("Backup done"),
        "Backup Bot",
    );
    assert!(!message.is_notice());
    let plain = row_for(&message);
    crate::test_support::pump();
    assert!(!plain.imp().notice_mark.get_visible());
    assert!(!plain.imp().body_label.has_css_class("notice"));
}

// The header is hidden on a continuation row and in IRC style, and the mark must still be drawn.
#[test]
fn notice_marked_where_header_hidden() {
    skip_without_gtk!();

    for (style, grouped) in [
        (MessageStyle::Warm, false),
        (MessageStyle::Warm, true),
        (MessageStyle::Rows, true),
        (MessageStyle::Bubbles, true),
        (MessageStyle::Irc, false),
        (MessageStyle::Irc, true),
    ] {
        crate::settings::set_message_style(style);
        let row = row_for(&bot_message(grouped));
        let imp = row.imp();
        if grouped || style == MessageStyle::Irc {
            assert!(
                !imp.header_box.is_visible(),
                "no header ({style:?}, grouped={grouped})"
            );
        }
        row.show_notice(true);
        assert!(
            imp.notice_mark.is_visible(),
            "mark drawn ({style:?}, grouped={grouped})"
        );
    }
}

#[test]
fn notice_mark_follows_body_side() {
    skip_without_gtk!();
    crate::settings::set_message_style(MessageStyle::Bubbles);
    crate::settings::OWN_MESSAGES_ON_RIGHT.set(true);

    let item = bot_message(false);
    item.set_is_own(true);
    let row = row_for(&item);
    let imp = row.imp();
    assert_eq!(imp.body_label.halign(), gtk::Align::End);
    assert_eq!(imp.notice_mark.halign(), imp.body_label.halign());
}
