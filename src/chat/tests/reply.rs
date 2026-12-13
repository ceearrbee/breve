//! Replies: each send carries the reply while it's set, and the timeline tints its target.

use adw::subclass::prelude::*;
use gtk::prelude::*;
use matrix_sdk::ruma::{owned_event_id, OwnedEventId};

use super::{item_of, next_non_typing, view_with_command};
use crate::chat::reply::{message_command, reply_banner, reply_preview};
use crate::chat::TimelineCommand;
use crate::matrix::ReplyBody;
use crate::models::ItemKind;

fn target() -> OwnedEventId {
    owned_event_id!("$target:example.org")
}

#[test]
fn message_replies_only_while_set() {
    assert!(matches!(
        message_command(ReplyBody::Markdown("hi".to_owned()), None, true),
        TimelineCommand::Send(text) if text == "hi"
    ));
    assert!(matches!(
        message_command(ReplyBody::Emote("waves".to_owned()), Some(target()), true),
        TimelineCommand::Reply(id, ReplyBody::Emote(text), true) if id == target() && text == "waves"
    ));
    assert!(matches!(
        message_command(ReplyBody::Markdown("hi".to_owned()), Some(target()), false),
        TimelineCommand::Reply(_, _, false)
    ));
    assert!(matches!(
        message_command(ReplyBody::Plain("*a*".to_owned()), None, true),
        TimelineCommand::SendPlain(text) if text == "*a*"
    ));
    assert!(matches!(
        message_command(
            ReplyBody::Html {
                plain: "a".to_owned(),
                html: "<b>a</b>".to_owned(),
                emote: false,
            },
            None,
            true,
        ),
        TimelineCommand::SendHtml { emote: false, .. }
    ));
}

#[test]
fn banner_names_who_it_answers() {
    assert_eq!(reply_banner(true), "Replying to");
    assert_eq!(reply_banner(false), "Replying to message");
}

#[test]
fn action_banner_names_sender_once() {
    use super::emote::item_of_event;
    use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;

    skip_without_gtk!();
    let (view, _rx) = view_with_command();
    let imp = view.imp();

    let action = item_of_event(RoomMessageEventContent::emote_plain("waves"), "Ana");
    view.show_reply_banner(Some(&action));
    assert!(!imp.reply_banner_name.get_visible(), "name label hidden");
    assert_eq!(imp.reply_banner_preview.label(), "* Ana waves");
    assert!(imp.reply_banner_preview.get_visible());

    let message = item_of_event(RoomMessageEventContent::text_plain("hello"), "Ana");
    view.show_reply_banner(Some(&message));
    assert!(imp.reply_banner_name.get_visible());
    assert_eq!(imp.reply_banner_name.label(), "Ana");
    assert_eq!(imp.reply_banner_preview.label(), "hello");
}

#[test]
fn banner_first_line_without_marks() {
    assert_eq!(
        reply_preview("\n\n**Bold** start\nsecond line"),
        "Bold start"
    );
    assert_eq!(reply_preview("📎 notes.txt (2 KB)"), "📎 notes.txt (2 KB)");
    assert_eq!(reply_preview("   "), "");
}

#[test]
fn typed_emote_is_emote_reply() {
    skip_without_gtk!();
    let (view, mut rx) = view_with_command();
    view.imp().composer.replying.replace(Some(target()));
    view.imp().message_entry.buffer().set_text("/me waves");

    view.imp().send_button.emit_clicked();
    crate::test_support::pump();

    match next_non_typing(&mut rx) {
        TimelineCommand::Reply(id, ReplyBody::Emote(text), true) => {
            assert_eq!(id, target());
            assert_eq!(text, "waves");
        }
        other => panic!("expected an emote reply, got {other:?}"),
    }
    assert!(
        view.imp().composer.replying.borrow().is_none(),
        "send clears reply"
    );
}

#[test]
fn location_message_takes_reply() {
    skip_without_gtk!();
    let (view, mut rx) = view_with_command();
    let room: crate::models::RoomObject = glib::Object::new();
    view.imp().room.replace(Some(room));
    view.imp().composer.replying.replace(Some(target()));
    view.execute_slash_action(crate::chat::slash::SlashAction::SendLocation(
        "geo:51.5,-0.1".to_owned(),
    ));

    match next_non_typing(&mut rx) {
        TimelineCommand::SendLocation { in_reply_to, .. } => {
            assert_eq!(in_reply_to, Some(target()));
        }
        other => panic!("expected a place, got {other:?}"),
    }
    assert!(view.imp().composer.replying.borrow().is_none());
}

#[test]
fn target_tinted_until_reply_ends() {
    skip_without_gtk!();
    let (view, _rx) = view_with_command();
    let item = item_of(ItemKind::Message);
    view.imp().composer.replying.replace(Some(target()));
    view.imp()
        .composer
        .reply_target
        .replace(Some(glib::object::ObjectExt::downgrade(&item)));
    item.set_reply_target(true);

    assert_eq!(view.take_reply(), Some(target()));
    assert!(!item.reply_target(), "send clears tint");
    assert_eq!(view.take_reply(), None, "reply used once");
}

#[test]
fn send_says_save_during_edit() {
    skip_without_gtk!();
    let (view, _rx) = view_with_command();
    let send = view.imp().send_button.get();
    assert_eq!(send.tooltip_text().as_deref(), Some("Send"));
    view.handle_row_action(crate::chat::RowAction::Edit(
        crate::chat::TimelineEventItemId::TransactionId(matrix_sdk::ruma::TransactionId::new()),
        "old words".to_owned(),
    ));
    assert_eq!(send.tooltip_text().as_deref(), Some("Save"));
    view.cancel_compose();
    assert_eq!(send.tooltip_text().as_deref(), Some("Send"));
}
