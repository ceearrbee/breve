//! A room's compose state. The draft survives an edit, a thread and a room change, and nothing from
//! the previous room reaches the next one.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::mock_rooms;

fn main_view(room: &crate::models::RoomObject, text: &str) -> crate::chat::ChatView {
    let view = crate::chat::ChatView::default();
    view.imp().room.replace(Some(room.clone()));
    view.imp().composer.save_drafts.set(true);
    view.set_composer_text(text);
    view
}

fn an_edit() -> crate::chat::RowAction {
    crate::chat::RowAction::Edit(
        crate::chat::TimelineEventItemId::TransactionId(matrix_sdk::ruma::TransactionId::new()),
        "the old message".to_owned(),
    )
}

#[test]
fn edit_restores_draft_on_cancel() {
    skip_without_gtk!();
    let (_server, rooms) = mock_rooms(&["!edit:localhost"]);
    let view = main_view(&rooms[0], "half a thought");
    view.handle_row_action(an_edit());
    assert_eq!(view.composer_text(), "the old message");
    assert_eq!(
        crate::chat::drafts::get("!edit:localhost"),
        "half a thought"
    );
    view.cancel_compose();
    assert_eq!(view.composer_text(), "half a thought");
    assert_eq!(
        crate::chat::drafts::get("!edit:localhost"),
        "half a thought"
    );
    crate::chat::drafts::set("!edit:localhost", "");
}

#[test]
fn leaving_edit_saves_draft() {
    skip_without_gtk!();
    let (_server, rooms) = mock_rooms(&["!keep:localhost", "!next:localhost"]);
    let view = main_view(&rooms[0], "half a thought");
    view.handle_row_action(an_edit());
    view.set_composer_text("the new message");
    view.open(&rooms[1]);
    assert_eq!(
        crate::chat::drafts::get("!keep:localhost"),
        "half a thought\n\nthe new message"
    );
    crate::chat::drafts::set("!keep:localhost", "");
}

#[test]
fn room_change_restores_next_draft() {
    skip_without_gtk!();
    let (_server, rooms) = mock_rooms(&["!from:localhost", "!to:localhost"]);
    crate::chat::drafts::set("!to:localhost", "waits in the next room");
    let view = main_view(&rooms[0], "");
    view.handle_row_action(an_edit());
    view.open(&rooms[1]);
    assert_eq!(view.composer_text(), "waits in the next room");
    assert_eq!(
        crate::chat::drafts::get("!to:localhost"),
        "waits in the next room"
    );
    assert!(view.imp().composer.editing.borrow().is_none());
    crate::chat::drafts::set("!to:localhost", "");
}

#[test]
fn thread_draft_apart_from_room() {
    skip_without_gtk!();
    let (_server, rooms) = mock_rooms(&["!thread:localhost"]);
    let root = matrix_sdk::ruma::owned_event_id!("$root:localhost");
    let thread_key = crate::chat::drafts::key("!thread:localhost", Some(root.as_str()));
    crate::chat::drafts::set("!thread:localhost", "for the room");
    let view = main_view(&rooms[0], "for the room");
    view.open_thread(&rooms[0], root.clone());
    assert_eq!(view.composer_text(), "", "thread starts empty");
    view.set_composer_text("a reply in the thread");
    assert_eq!(
        crate::chat::drafts::get("!thread:localhost"),
        "for the room"
    );
    assert_eq!(
        crate::chat::drafts::get(&thread_key),
        "a reply in the thread"
    );
    view.open(&rooms[0]);
    assert_eq!(view.composer_text(), "for the room");
    view.open_thread(&rooms[0], root);
    assert_eq!(view.composer_text(), "a reply in the thread");
    view.set_composer_text("");
    assert_eq!(crate::chat::drafts::get(&thread_key), "");
    assert_eq!(
        crate::chat::drafts::get("!thread:localhost"),
        "for the room"
    );
    crate::chat::drafts::set("!thread:localhost", "");
}

#[test]
fn room_change_forgets_old_members() {
    skip_without_gtk!();
    let (_server, rooms) = mock_rooms(&["!old:localhost", "!new:localhost"]);
    let view = main_view(&rooms[0], "");
    let stamp = view.imp().compose_generation.current();
    view.imp()
        .composer
        .complete
        .members
        .replace(vec![("Alice".to_owned(), "@alice:localhost".to_owned())]);
    view.imp().composer.complete.members_loading.set(true);
    view.open(&rooms[1]);
    assert!(view.imp().composer.complete.members.borrow().is_empty());
    assert!(!view.imp().composer.complete.members_loading.get());
    assert!(!view.imp().compose_generation.is_current(stamp));
}

#[test]
fn late_draft_fills_empty_composer() {
    skip_without_gtk!();
    let context = glib::MainContext::new();
    let (_server, room) = context.block_on(crate::test_support::on_runtime(async {
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(
            &server,
            matrix_sdk::ruma::room_id!("!late:localhost"),
        )
        .await;
        (server, room)
    }));
    let thread_root = matrix_sdk::ruma::owned_event_id!("$root:localhost");
    let view_for = |text: &str, thread: Option<&matrix_sdk::ruma::OwnedEventId>| {
        let view = crate::chat::ChatView::default();
        view.imp()
            .room
            .replace(Some(crate::models::RoomObject::new(&room)));
        view.imp().thread_root.replace(thread.cloned());
        view.set_composer_text(text);
        view.imp().composer.save_drafts.set(true);
        view
    };
    let empty = view_for("", None);
    let typed = view_for("typed", None);
    let thread = view_for("", Some(&thread_root));
    let thread_key = crate::chat::drafts::key("!late:localhost", Some(thread_root.as_str()));
    crate::chat::drafts::set("!late:localhost", "from the file");
    for view in [&empty, &typed, &thread] {
        view.take_loaded_draft();
    }
    assert_eq!(empty.composer_text(), "from the file");
    assert_eq!(typed.composer_text(), "typed");
    assert_eq!(thread.composer_text(), "", "thread composer empty");
    crate::chat::drafts::set(&thread_key, "thread from the file");
    thread.take_loaded_draft();
    assert_eq!(thread.composer_text(), "thread from the file");
    crate::chat::drafts::set("!late:localhost", "");
    crate::chat::drafts::set(&thread_key, "");
}

#[test]
fn restored_draft_no_typing_notice() {
    skip_without_gtk!();
    let (_server, rooms) = mock_rooms(&["!restore:localhost"]);
    let root = matrix_sdk::ruma::owned_event_id!("$root:localhost");
    let thread_key = crate::chat::drafts::key("!restore:localhost", Some(root.as_str()));
    crate::chat::drafts::set("!restore:localhost", "kept for later");
    crate::chat::drafts::set(&thread_key, "kept in the thread");
    let no_typing = |rx: &mut tokio::sync::mpsc::UnboundedReceiver<_>| {
        while let Ok(command) = rx.try_recv() {
            assert!(
                !matches!(command, crate::matrix::TimelineCommand::Typing(_)),
                "no typing notice"
            );
        }
    };

    let (view, mut rx) = super::view_with_command();
    view.open(&rooms[0]);
    no_typing(&mut rx);
    assert_eq!(view.composer_text(), "kept for later");

    let (thread, mut rx) = super::view_with_command();
    thread.open_thread(&rooms[0], root.clone());
    no_typing(&mut rx);
    assert_eq!(thread.composer_text(), "kept in the thread");

    let (late, mut rx) = super::view_with_command();
    late.imp().room.replace(Some(rooms[0].clone()));
    late.imp().composer.save_drafts.set(true);
    late.take_loaded_draft();
    no_typing(&mut rx);
    assert_eq!(late.composer_text(), "kept for later");

    crate::chat::drafts::set("!restore:localhost", "");
    crate::chat::drafts::set(&thread_key, "");
}

#[test]
fn restore_retains_stored_thread_draft() {
    skip_without_gtk!();
    let (_server, rooms) = mock_rooms(&["!swap:localhost"]);
    let view = main_view(&rooms[0], "words of the first thread");
    let root = matrix_sdk::ruma::owned_event_id!("$second:localhost");
    let second = crate::chat::drafts::key("!swap:localhost", Some(root.as_str()));
    crate::chat::drafts::set(&second, "stored for the second thread");
    view.imp().thread_root.replace(Some(root));
    view.restore_draft("");
    assert_eq!(
        crate::chat::drafts::get(&second),
        "stored for the second thread"
    );
    crate::chat::drafts::set(&second, "");
    crate::chat::drafts::set("!swap:localhost", "");
}

#[test]
fn edit_knows_text_changed() {
    skip_without_gtk!();
    let (_server, rooms) = mock_rooms(&["!changed:localhost"]);
    let view = main_view(&rooms[0], "");
    assert!(!view.edit_has_changes(), "no edit, no change");
    view.handle_row_action(an_edit());
    assert!(!view.edit_has_changes());
    view.set_composer_text("the new message");
    assert!(view.edit_has_changes());
    view.cancel_compose();
    assert!(!view.edit_has_changes());
}

#[test]
fn unchanged_edit_ends_on_reply() {
    skip_without_gtk!();
    let (_server, rooms) = mock_rooms(&["!reply:localhost"]);
    let view = main_view(&rooms[0], "draft");
    view.handle_row_action(an_edit());
    view.handle_row_action(crate::chat::RowAction::Reply(
        "$target:localhost".to_owned(),
    ));
    assert!(view.imp().composer.editing.borrow().is_none());
    assert_eq!(view.composer_text(), "draft");
    crate::chat::drafts::set("!reply:localhost", "");
}

#[test]
fn discarded_message_returns_to_composer() {
    skip_without_gtk!();
    let (_server, rooms) = mock_rooms(&["!giveback:localhost"]);
    let view = main_view(&rooms[0], "");
    view.handle_row_action(crate::chat::RowAction::DiscardSend(
        crate::chat::TimelineEventItemId::TransactionId(matrix_sdk::ruma::TransactionId::new()),
        Some("words that did not send".to_owned()),
    ));
    assert_eq!(view.composer_text(), "words that did not send");
    crate::chat::drafts::set("!giveback:localhost", "");
}

#[test]
fn reply_elsewhere_asks_before_drop() {
    skip_without_gtk!();
    let (_server, rooms) = mock_rooms(&["!guard:localhost"]);
    let view = main_view(&rooms[0], "");
    let window = gtk::Window::new();
    window.set_child(Some(&view));
    window.present();
    crate::test_support::pump();
    view.handle_row_action(an_edit());
    view.set_composer_text("the changed message");
    view.enter_reply(matrix_sdk::ruma::owned_event_id!("$target:localhost"));
    assert!(
        view.imp().composer.editing.borrow().is_some(),
        "the question waits"
    );
    assert_eq!(view.composer_text(), "the changed message");
    window.close();
    crate::test_support::pump();
    crate::chat::drafts::set("!guard:localhost", "");
}

#[test]
fn second_view_mirrors_first_draft() {
    skip_without_gtk!();
    let (_server, rooms) = mock_rooms(&["!two:localhost"]);
    let first = main_view(&rooms[0], "hello");
    let second = main_view(&rooms[0], "hello");
    first.set_composer_text("hello world");
    second.mirror_draft();
    assert_eq!(second.composer_text(), "hello world");
    second.set_composer_text(&format!("{}!", second.composer_text()));
    assert_eq!(crate::chat::drafts::get("!two:localhost"), "hello world!");
    crate::chat::drafts::set("!two:localhost", "");
}

#[test]
fn edit_ends_on_newer_draft() {
    skip_without_gtk!();
    let (_server, rooms) = mock_rooms(&["!both:localhost"]);
    let first = main_view(&rooms[0], "old");
    let second = main_view(&rooms[0], "old");
    second.handle_row_action(an_edit());
    first.set_composer_text("new words");
    second.mirror_draft();
    assert_eq!(second.composer_text(), "the old message", "the edit stays");
    second.cancel_compose();
    assert_eq!(second.composer_text(), "new words");
    crate::chat::drafts::set("!both:localhost", "");
}
