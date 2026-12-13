use super::*;

#[test]
fn decrypted_event_notifies_per_rules() {
    use matrix_sdk::ruma::push::{Action, HighlightTweakValue, Tweak};
    assert!(notifies(None), "no verdict keeps it");
    assert!(notifies(Some(&[Action::Notify])));
    assert!(notifies(Some(&[
        Action::Notify,
        Action::SetTweak(Tweak::Sound("default".into()))
    ])));
    assert!(!notifies(Some(&[])), "no action");
    assert!(!notifies(Some(&[Action::SetTweak(Tweak::Highlight(
        HighlightTweakValue::Yes
    ))])));
}

#[test]
fn invitation_names_who_asked() {
    assert_eq!(super::invite_body(Some("Ana")), "Ana invited you");
    assert_eq!(super::invite_body(None), "You have an invite");
}

#[test]
fn backlog_only_before_start() {
    let start = UNIX_EPOCH + Duration::from_secs(1_000);
    let before = MilliSecondsSinceUnixEpoch(UInt::from(700_000u32));
    let after = MilliSecondsSinceUnixEpoch(UInt::from(1_001_000u32));
    assert!(is_backlog(before, start));
    assert!(!is_backlog(after, start));
}

#[test]
fn fast_clock_event_not_backlog() {
    let start = UNIX_EPOCH + Duration::from_secs(1_000);
    let early = MilliSecondsSinceUnixEpoch(UInt::from(970_000u32));
    assert!(!is_backlog(early, start));
}

#[test]
fn notification_body_dm_vs_group() {
    assert_eq!(notification_body(true, false, "Alice", "hi", true), "hi");
    assert_eq!(
        notification_body(false, false, "Alice", "hi", true),
        "<b>Alice</b>: hi"
    );
}

#[test]
fn action_names_its_sender() {
    let message: AnySyncTimelineEvent = serde_json::from_value(serde_json::json!({
        "type": "m.room.message",
        "event_id": "$e:localhost",
        "sender": "@bob:localhost",
        "origin_server_ts": 1,
        "content": { "msgtype": "m.emote", "body": "waves" },
    }))
    .unwrap();
    let message = message_text(&message).expect("a message");
    assert!(message.emote);
    assert_eq!(
        action_markup("A&B", &message_markup(&message)),
        "<i>* A&amp;B waves</i>"
    );
}

// A group gives an action no bold lead: it names its sender. The sender name's markup is escaped.
// Text keeps the lead.
#[test]
fn group_action_no_sender_lead() {
    let message = |plain: &str, emote, is_thread| Message {
        plain: plain.to_owned(),
        emote,
        image_source: None,
        formatted: None,
        is_thread,
    };
    let group =
        |message: &Message, show| note_body(Some(message), false, "A&B", show, "New message");
    let waves = message("waves", true, false);
    assert_eq!(group(&waves, true), "<i>* A&amp;B waves</i>");
    assert_eq!(
        group(&message("waves", true, true), true),
        "💬 <i>* A&amp;B waves</i>"
    );
    assert_eq!(
        group(&message("hi", false, false), true),
        "<b>A&amp;B</b>: hi"
    );
    assert_eq!(group(&waves, false), "New message", "no content, no action");
    // An event with no text names its sender in a group, and its kind where it has one.
    assert_eq!(
        note_body(None, false, "A&B", true, "Sent a sticker"),
        "<b>A&amp;B</b>: Sent a sticker"
    );
    assert_eq!(
        note_body(None, true, "A&B", true, "Sent a sticker"),
        "Sent a sticker"
    );
    assert_eq!(
        note_body(None, false, "A&B", false, "Sent a sticker"),
        "New message",
        "kind stays private"
    );
    assert_eq!(
        note_body(Some(&waves), true, "A&B", true, "New message"),
        "<i>* A&amp;B waves</i>"
    );
}

#[test]
fn mention_entry_carries_emote_flag() {
    let notification = |emote| Notification {
        room_id: matrix_sdk::ruma::room_id!("!room:localhost").to_owned(),
        title: "Room".to_owned(),
        room_name: "Room".to_owned(),
        body: String::new(),
        kind: NoticeKind::Message { mention: true },
        sender_avatar: None,
        message_image: None,
        room_avatar: None,
        event_id: Some(matrix_sdk::ruma::event_id!("$e:localhost").to_owned()),
        sender: "Ana".to_owned(),
        sender_id: "@alice:example.org".to_owned(),
        timestamp_ms: 1,
        content: "waves".to_owned(),
        emote,
    };
    assert!(notification(true).mention_entry().expect("an entry").emote);
    assert!(!notification(false).mention_entry().expect("an entry").emote);
    assert_eq!(
        notification(false)
            .mention_entry()
            .expect("an entry")
            .sender_id,
        "@alice:example.org"
    );
}

// The mention log keeps one line per body, never a 64 KB one that the bell list and Home would lay
// out whole.
#[test]
fn mention_text_cuts_long_body() {
    let (sender, body) = mention_text("Ana\u{202E}\n", &"a".repeat(70_000));
    assert_eq!(body.chars().count(), 512);
    assert_eq!(sender, "Ana");
}

#[test]
fn notification_body_marks_thread_replies() {
    assert_eq!(notification_body(true, true, "Alice", "hi", true), "💬 hi");
    assert_eq!(
        notification_body(false, true, "Alice", "hi", true),
        "💬 <b>Alice</b>: hi"
    );
}

#[test]
fn spoiler_stays_hidden_in_notification() {
    assert_eq!(
        html_to_notif(r#"the end: <span data-mx-spoiler="film">he lives</span>!"#),
        "the end: (spoiler)!"
    );
}

#[test]
fn long_body_is_clipped() {
    let long = "é".repeat(70_000);
    let message = Message {
        plain: long.clone(),
        emote: false,
        image_source: None,
        formatted: Some(format!("<b>{long}</b>")),
        is_thread: false,
    };
    let markup = message_markup(&message);
    assert_eq!(markup.chars().count(), NOTIFY_CHARS);
    assert!(!markup.contains("<b>"));
    let hidden = Message {
        plain: format!("{long} he lives"),
        emote: false,
        image_source: None,
        formatted: Some(format!("{long}<span data-mx-spoiler>he lives</span>")),
        is_thread: false,
    };
    assert_eq!(message_markup(&hidden), "(spoiler)");
}

#[test]
fn html_to_notif_subset_escapes() {
    assert_eq!(
        html_to_notif("<strong>bold</strong> & <em>it</em>"),
        "<b>bold</b> &amp; <i>it</i>"
    );
    assert_eq!(
        html_to_notif(r#"<a href="https://a.test">Room</a>"#),
        "Room"
    );
    assert_eq!(
        html_to_notif(
            r#"<a href="https://matrix.to/#/@alice:example.org">@ana</a> https://example.org/x?a=1&amp;b=2"#
        ),
        "@ana https://example.org/x?a=1&amp;b=2"
    );
    assert_eq!(html_to_notif("<code>x</code>"), "x");
}

#[test]
fn body_hides_content_when_disabled() {
    // With content hidden, every variant gives the same generic body, so no sender text or thread
    // marker leaks.
    let generic = notification_body(true, false, "Alice", "secret", false);
    assert_eq!(
        notification_body(false, false, "Bob", "other", false),
        generic
    );
    assert_eq!(
        notification_body(false, true, "Bob", "other", false),
        generic
    );
    assert!(!generic.contains("secret"));
    assert!(!generic.contains("Alice"));
}

#[test]
fn text_only_for_room_messages() {
    let message: AnySyncTimelineEvent = serde_json::from_value(serde_json::json!({
        "type": "m.room.message",
        "event_id": "$e:localhost",
        "sender": "@bob:localhost",
        "origin_server_ts": 1,
        "content": { "msgtype": "m.text", "body": "hello there" },
    }))
    .unwrap();
    let message = message_text(&message).expect("a message");
    assert_eq!(message.plain, "hello there");
    assert!(!message.is_thread);

    let state: AnySyncTimelineEvent = serde_json::from_value(serde_json::json!({
        "type": "m.room.topic",
        "event_id": "$t:localhost",
        "sender": "@bob:localhost",
        "origin_server_ts": 1,
        "state_key": "",
        "content": { "topic": "new topic" },
    }))
    .unwrap();
    assert!(message_text(&state).is_none());

    // An image shows its kind, not the file name the sender's device gave it.
    let picture: AnySyncTimelineEvent = serde_json::from_value(serde_json::json!({
        "type": "m.room.message",
        "event_id": "$p:localhost",
        "sender": "@bob:localhost",
        "origin_server_ts": 1,
        "content": { "msgtype": "m.image", "body": "IMG_2041.jpg", "url": "mxc://x/p" },
    }))
    .unwrap();
    assert_eq!(
        message_text(&picture).expect("a message").plain,
        "Sent a picture"
    );
}

#[test]
fn message_text_detects_thread_replies() {
    let reply: AnySyncTimelineEvent = serde_json::from_value(serde_json::json!({
        "type": "m.room.message",
        "event_id": "$reply:localhost",
        "sender": "@bob:localhost",
        "origin_server_ts": 1,
        "content": {
            "msgtype": "m.text",
            "body": "in the thread",
            "m.relates_to": {
                "rel_type": "m.thread",
                "event_id": "$root:localhost",
            },
        },
    }))
    .unwrap();
    let message = message_text(&reply).expect("a message");
    assert_eq!(message.plain, "in the thread");
    assert!(message.is_thread);
}

#[test]
fn avatar_sent_only_where_decodable() {
    let header = |width: u32, height: u32| {
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        bytes.extend(width.to_be_bytes());
        bytes.extend(height.to_be_bytes());
        bytes
    };
    let usable_avatar = |bytes: Option<Vec<u8>>| {
        crate::support::runtime::block_on_worker(super::super::notification_image::usable(bytes))
    };
    assert!(usable_avatar(Some(header(64, 64))).is_some());
    assert!(usable_avatar(Some(header(u32::MAX / 2, u32::MAX / 2))).is_none());
    assert!(usable_avatar(Some(b"MZ no picture".to_vec())).is_none());
    assert!(usable_avatar(None).is_none());
}

// Waits for a late key are bounded. With every wait taken, the event gets one try.
#[matrix_sdk_test::async_test]
async fn test_missing_key_waits_within_bound() {
    let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
    let room = crate::test_support::mock_joined_room(
        &server,
        matrix_sdk::ruma::room_id!("!e2e:localhost"),
    )
    .await;
    let event: Raw<AnySyncTimelineEvent> = Raw::new(&serde_json::json!({
        "type": "m.room.encrypted",
        "event_id": "$e:localhost",
        "sender": "@other:localhost",
        "origin_server_ts": 1,
        "content": {
            "algorithm": "m.megolm.v1.aes-sha2",
            "ciphertext": "AwgA",
            "sender_key": "abc",
            "device_id": "DEV",
            "session_id": "sess"
        }
    }))
    .unwrap()
    .cast_unchecked();
    let parsed = event.deserialize().unwrap();
    let waited =
        tokio::time::timeout(DECRYPT_BACKOFF / 2, resolve_message(&room, &event, &parsed)).await;
    assert!(waited.is_err(), "waits for key");
    let _taken = KEY_WAITS
        .try_acquire_many(KEY_WAIT_LIMIT)
        .expect("no other wait");
    let resolved =
        tokio::time::timeout(DECRYPT_BACKOFF / 2, resolve_message(&room, &event, &parsed)).await;
    assert!(matches!(resolved, Ok(Resolution::Missing)));
}

fn state(
    kind: &str,
    key: &str,
    content: &serde_json::Value,
) -> Raw<matrix_sdk::ruma::events::AnySyncStateEvent> {
    Raw::new(&serde_json::json!({
        "type": kind, "state_key": key, "sender": "@carol:localhost",
        "event_id": format!("${kind}{key}"), "origin_server_ts": 1, "content": content
    }))
    .expect("an event")
    .cast_unchecked()
}

// A room notice names the room even with the room switch off. The space follows its own switch.
#[matrix_sdk_test::async_test]
async fn test_room_notice_names_room_space() {
    use matrix_sdk::ruma::room_id;
    use matrix_sdk_test::JoinedRoomBuilder;

    let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let design = room_id!("!design:localhost");
    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id!("!space:localhost")).add_state_bulk([
                state("m.room.create", "", &serde_json::json!({"type": "m.space"})),
                state("m.room.name", "", &serde_json::json!({"name": "Studio"})),
                state(
                    "m.space.child",
                    design.as_str(),
                    &serde_json::json!({"via": ["localhost"]}),
                ),
            ]),
        )
        .await;
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(design).add_state_bulk([state(
                "m.room.name",
                "",
                &serde_json::json!({"name": "Design"}),
            )]),
        )
        .await;

    let all = layout::Layout {
        room: true,
        space: true,
        show_sender_avatar: true,
    };
    let (title, name, picture) = room_notice(&room, layout::Layout { room: false, ..all }).await;
    assert_eq!(title, "Design · Studio");
    assert_eq!(name, "Design");
    assert!(picture.is_none(), "no room picture");
    let (title, _, _) = room_notice(
        &room,
        layout::Layout {
            space: false,
            ..all
        },
    )
    .await;
    assert_eq!(title, "Design");
}

// A room can name any space as its parent. The notice names a space only if that space lists
// the room, which keeps a room from borrowing a trusted space's name.
#[matrix_sdk_test::async_test]
async fn test_unlisted_parent_adds_no_space() {
    use matrix_sdk::ruma::room_id;
    use matrix_sdk_test::JoinedRoomBuilder;

    let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let space = room_id!("!finance:localhost");
    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(space).add_state_bulk([
                state("m.room.create", "", &serde_json::json!({"type": "m.space"})),
                state(
                    "m.room.name",
                    "",
                    &serde_json::json!({"name": "Finance Team"}),
                ),
            ]),
        )
        .await;
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id!("!payroll:localhost")).add_state_bulk([
                state("m.room.name", "", &serde_json::json!({"name": "Payroll"})),
                state(
                    "m.space.parent",
                    space.as_str(),
                    &serde_json::json!({"via": ["localhost"], "canonical": true}),
                ),
            ]),
        )
        .await;

    let all = layout::Layout {
        room: true,
        space: true,
        show_sender_avatar: true,
    };
    let (title, _, _) = room_notice(&room, all).await;
    assert_eq!(title, "Payroll");
}

#[test]
fn only_messages_play_message_sound() {
    assert_eq!(
        NoticeKind::Message { mention: true }.message_cue(),
        Some(true)
    );
    assert_eq!(
        NoticeKind::Message { mention: false }.message_cue(),
        Some(false)
    );
    assert_eq!(NoticeKind::Removal.message_cue(), None);
    assert_eq!(NoticeKind::Invite.message_cue(), None);
    assert_eq!(NoticeKind::Call { ring: true }.message_cue(), None);
}

fn image_message() -> Message {
    Message {
        plain: "Sent a picture".to_owned(),
        emote: false,
        image_source: Some(MediaSource::Plain("mxc://x/p".into())),
        formatted: None,
        is_thread: false,
    }
}

#[test]
fn picture_fetched_only_when_shown() {
    let message = image_message();
    assert!(picture_source(Some(&message), true).is_some());
    assert!(picture_source(Some(&message), false).is_none());
}

#[test]
fn picture_needs_image_message() {
    let text = Message {
        image_source: None,
        ..image_message()
    };
    assert!(picture_source(Some(&text), true).is_none());
    assert!(picture_source(None, true).is_none());
}
