use super::{has_unread, unread_badge_count, unread_clamp};

#[test]
fn room_name_no_hidden_chars() {
    let room = glib::Object::new::<super::RoomObject>();
    room.set_room_id("!room:example.org");
    room.apply_name("\u{202E}ecilA\u{200B}'s room");
    assert_eq!(room.display_name(), "ecilA's room");
    room.apply_name("Book\u{200B} club");
    assert_eq!(room.display_name(), "Book club");
    room.apply_name("\u{200B}\u{202E}");
    assert_eq!(room.display_name(), "!room:example.org");
    room.apply_name("Plain");
    assert_eq!(room.display_name(), "Plain");
}

#[test]
fn resolved_name_updates_own_message() {
    use gtk::subclass::prelude::*;
    use matrix_sdk::ruma::user_id;

    let room = glib::Object::new::<super::RoomObject>();
    room.set_last_message("alice: hello");
    room.imp().latest.replace(Some((
        user_id!("@alice:example.org").to_owned(),
        "hello".to_owned(),
        None,
        false,
    )));

    room.apply_resolved(
        None,
        Some((user_id!("@bob:example.org").to_owned(), "Bob".to_owned())),
    );
    assert_eq!(room.last_message(), "alice: hello", "stale name");

    room.apply_resolved(
        None,
        Some((
            user_id!("@alice:example.org").to_owned(),
            "Alice".to_owned(),
        )),
    );
    assert_eq!(room.last_message(), "Alice: hello");
}

#[test]
fn own_latest_message_reads_you() {
    use matrix_sdk::ruma::user_id;
    let own = user_id!("@me:example.org");
    assert_eq!(super::preview_lead(own, own), ("You".to_owned(), false));
    assert_eq!(
        super::preview_lead(user_id!("@alice:example.org"), own),
        ("alice".to_owned(), true)
    );
}

#[test]
fn action_names_sender_in_preview() {
    use matrix_sdk::ruma::user_id;

    let own = user_id!("@me:example.org");
    let room = glib::Object::new::<super::RoomObject>();
    let action = |sender: &matrix_sdk::ruma::UserId| super::LatestMessage {
        sender: sender.to_owned(),
        body: "waves".to_owned(),
        time: "10:00".to_owned(),
        ts: 1,
        image: None,
        in_thread: false,
        markup: Some("<i>waves</i>".to_owned()),
        emote: true,
    };
    let (preview, markup, _, _, _, is_action) =
        room.take_latest(Some(action(user_id!("@alice:example.org"))), own);
    assert_eq!(preview, "* alice waves");
    assert_eq!(markup, "<i>* alice <i>waves</i></i>");
    assert!(is_action);
    room.set_last_message(preview);
    room.apply_resolved(
        None,
        Some((
            user_id!("@alice:example.org").to_owned(),
            "Alice".to_owned(),
        )),
    );
    assert_eq!(room.last_message(), "* Alice waves");
    assert_eq!(room.last_message_markup(), "<i>* Alice <i>waves</i></i>");

    let (preview, markup, _, _, _, is_action) = room.take_latest(Some(action(own)), own);
    assert_eq!(preview, "You: waves");
    assert_eq!(markup, "You: <i>waves</i>");
    assert!(!is_action, "own action");
}

#[test]
fn resolved_name_never_replaces_you() {
    use matrix_sdk::ruma::user_id;

    let own = user_id!("@me:example.org");
    let room = glib::Object::new::<super::RoomObject>();
    let parts = super::LatestMessage {
        sender: own.to_owned(),
        body: "hello".to_owned(),
        time: "10:00".to_owned(),
        ts: 1,
        image: None,
        in_thread: false,
        markup: Some("<i>hello</i>".to_owned()),
        emote: false,
    };
    let (preview, markup, ..) = room.take_latest(Some(parts), own);
    assert_eq!(preview, "You: hello");
    assert_eq!(markup, "You: <i>hello</i>", "formatted");
    room.set_last_message(preview);
    room.apply_resolved(None, Some((own.to_owned(), "Me".to_owned())));
    assert_eq!(room.last_message(), "You: hello");
}

#[test]
fn transient_empty_preview_is_ignored() {
    use super::next_preview;

    assert_eq!(
        next_preview("vest: hi", "vest: hello").as_deref(),
        Some("vest: hello")
    );
    // Empty means "not ready yet", not "no messages".
    assert_eq!(next_preview("vest: hi", ""), None);
    assert_eq!(next_preview("vest: hi", "vest: hi"), None);
    assert_eq!(next_preview("", ""), None);
    assert_eq!(next_preview("", "vest: hi").as_deref(), Some("vest: hi"));
}

// The SDK drops a deleted latest message. A room whose latest message isn't read yet, or
// whose latest event changed, keeps its line.
#[test]
fn deleted_latest_message_removes_line() {
    use crate::models::room_preview::erased;

    assert!(erased(true, true), "no latest message now");
    assert!(!erased(true, false), "has latest event");
    assert!(!erased(false, true), "nothing read yet");
}

#[test]
fn transient_zero_stamp_is_ignored() {
    use super::next_stamp;

    assert_eq!(next_stamp(0, 1_700_000_000), Some(1_700_000_000));
    assert_eq!(next_stamp(1_700_000_000, 0), None);
    assert_eq!(next_stamp(1_700_000_000, 1_700_000_000), None);
    assert_eq!(next_stamp(0, 0), None);
    assert_eq!(
        next_stamp(1_700_000_000, 1_700_000_009),
        Some(1_700_000_009)
    );
    assert_eq!(
        next_stamp(1_700_000_009, 1_700_000_000),
        Some(1_700_000_000)
    );
}

#[test]
fn room_event_lights_no_badge() {
    assert_eq!(unread_badge_count(0, 2, 3, false), 0);
    assert_eq!(unread_badge_count(4, 2, 3, false), 4);
}

#[test]
fn setting_counts_room_events() {
    assert_eq!(unread_badge_count(0, 2, 3, true), 3);
    assert_eq!(unread_badge_count(0, 5, 3, true), 5);
    assert_eq!(unread_badge_count(9, 5, 3, true), 9);
}

#[test]
fn unread_clamp_saturates_at_max() {
    assert_eq!(unread_clamp(0), 0);
    assert_eq!(unread_clamp(7), 7);
    assert_eq!(unread_clamp(u64::from(u32::MAX)), u32::MAX);
    assert_eq!(unread_clamp(u64::from(u32::MAX) + 1), u32::MAX);
    assert_eq!(unread_clamp(u64::MAX), u32::MAX);
}

#[test]
fn has_unread_covers_count_marked() {
    assert!(!has_unread(0, false));
    assert!(has_unread(0, true));
    assert!(has_unread(3, false));
    assert!(has_unread(3, true));
}

#[test]
fn dm_row_shows_nickname() {
    use super::contact_room_name;
    assert!(crate::contacts::set_card(
        "@alice:example.org",
        "Alice",
        "",
        None
    ));
    assert_eq!(
        contact_room_name(true, "@alice:example.org", "Alexandra"),
        "Alice"
    );
    assert_eq!(contact_room_name(true, "@bob:example.org", "Bob"), "Bob");
    assert_eq!(
        contact_room_name(false, "@alice:example.org", "Book club"),
        "Book club"
    );
    // The other user isn't resolved yet.
    assert_eq!(contact_room_name(true, "", "Alexandra"), "Alexandra");
}

#[test]
fn later_sync_reuses_sender_name() {
    use matrix_sdk::ruma::user_id;
    let own = user_id!("@me:example.org");
    let alice = user_id!("@alice:example.org");
    let room = glib::Object::new::<super::RoomObject>();
    let parts = |sender: &matrix_sdk::ruma::UserId| super::LatestMessage {
        sender: sender.to_owned(),
        body: "hello".to_owned(),
        time: "10:00".to_owned(),
        ts: 1,
        image: None,
        in_thread: false,
        markup: None,
        emote: false,
    };
    let (first, ..) = room.take_latest(Some(parts(alice)), own);
    room.set_last_message(first);
    room.apply_resolved(None, Some((alice.to_owned(), "Alice Smith".to_owned())));
    assert_eq!(room.last_message(), "Alice Smith: hello");
    let (again, ..) = room.take_latest(Some(parts(alice)), own);
    assert_eq!(super::next_preview(&room.last_message(), &again), None);
    // Another sender leads with their own localpart until their lookup.
    let (other, ..) = room.take_latest(Some(parts(user_id!("@bob:example.org"))), own);
    assert_eq!(other, "bob: hello");
}

#[test]
fn failed_fetch_leaves_shown_picture() {
    use gtk::{gdk, prelude::*};
    skip_without_gtk!();
    let room = glib::Object::new::<super::RoomObject>();
    assert!(room.take_fetched_avatar(None), "no picture shows");
    let texture = gdk::MemoryTexture::new(
        1,
        1,
        gdk::MemoryFormat::R8g8b8a8,
        &glib::Bytes::from_static(&[0, 0, 0, 255]),
        4,
    );
    room.set_avatar(Some(texture.upcast::<gdk::Paintable>()));
    assert!(!room.take_fetched_avatar(None), "avatar present");
    assert!(room.avatar().is_some(), "avatar survives failed fetch");
}
