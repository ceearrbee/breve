use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::serde::Raw;

use super::{entries_of, redactable_messages, ArchiveEntry, BodyState};

fn entry(id: &str, sender: &str, body: &str, ts: u64) -> ArchiveEntry {
    ArchiveEntry {
        event_id: id.to_owned(),
        sender: sender.to_owned(),
        body: body.to_owned(),
        timestamp_ms: ts,
        edited_ms: None,
        body_state: BodyState::Readable,
        redaction: None,
        edit_of: None,
        group_size: 1,
        action: false,
        thread_root: None,
        lone_edit: false,
        kind: crate::domain::message_kind::Kind::Message,
    }
}

fn listed(events: &[Raw<AnySyncTimelineEvent>]) -> Vec<ArchiveEntry> {
    entries_of(events)
}

#[matrix_sdk_test::async_test]
async fn test_archive_lists_edited_message_once() {
    use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation as Content;
    use matrix_sdk::ruma::{event_id, room_id, user_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::JoinedRoomBuilder;

    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let id = room_id!("!archive:localhost");
    let f = EventFactory::new()
        .room(id)
        .sender(user_id!("@alice:localhost"));
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(id)
                .add_timeline_event(
                    f.text_msg("old words")
                        .event_id(event_id!("$first"))
                        .server_ts(100u64),
                )
                .add_timeline_event(
                    f.text_msg("* new words")
                        .edit(event_id!("$first"), Content::text_plain("new words"))
                        .server_ts(200u64),
                ),
        )
        .await;
    // The event cache takes the sync on a task of its own.
    let mut entries = Vec::new();
    for _ in 0..200 {
        entries = super::read(&room).await;
        if entries.iter().any(|entry| entry.body == "new words") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].event_id, "$first");
    assert_eq!(entries[0].body, "new words");
    assert_eq!(entries[0].timestamp_ms, 100);
}

#[test]
fn action_is_kept_as_action() {
    use matrix_sdk::ruma::user_id;
    use matrix_sdk_test::event_factory::EventFactory;

    let factory = EventFactory::new().sender(user_id!("@alice:example.org"));
    let [action, text, notice] = <[ArchiveEntry; 3]>::try_from(listed(&[
        factory.emote("waves").into_raw_sync(),
        factory.text_msg("hi").into_raw_sync(),
        factory.notice("hi").into_raw_sync(),
    ]))
    .expect("three entries");
    assert!(action.action);
    assert_eq!(action.body, "waves");
    assert!(!text.action);
    assert!(!notice.action);
}

// An original ($first, at 100) and two edits of it by its sender, at 200 and 300. The
// factory writes the "* words" fallback at the top.
fn edited_events() -> Vec<Raw<AnySyncTimelineEvent>> {
    use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation as Content;
    use matrix_sdk::ruma::{event_id, user_id};
    use matrix_sdk_test::event_factory::EventFactory;

    let factory = EventFactory::new().sender(user_id!("@alice:example.org"));
    vec![
        factory
            .text_msg("old words")
            .event_id(event_id!("$first"))
            .server_ts(100u64)
            .into_raw_sync(),
        factory
            .text_msg("* middle")
            .edit(event_id!("$first"), Content::text_plain("middle"))
            .event_id(event_id!("$edit1"))
            .server_ts(200u64)
            .into_raw_sync(),
        factory
            .text_msg("* newest")
            .edit(event_id!("$first"), Content::text_plain("newest"))
            .event_id(event_id!("$edit2"))
            .server_ts(300u64)
            .into_raw_sync(),
    ]
}

#[test]
fn purge_list_groups_message_edits() {
    let groups = redactable_messages(&edited_events(), "@alice:example.org");
    assert_eq!(groups, [["$first", "$edit1", "$edit2"]]);
}

#[test]
fn edit_before_original_joins_group() {
    let mut events = edited_events();
    events.reverse();
    let groups = redactable_messages(&events, "@alice:example.org");
    assert_eq!(groups, [["$edit2", "$edit1", "$first"]]);
}

#[test]
fn purge_list_holds_uncached_edits() {
    use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation as Content;
    use matrix_sdk::ruma::{event_id, user_id, EventId};
    use matrix_sdk_test::event_factory::EventFactory;

    let ana = EventFactory::new().sender(user_id!("@alice:example.org"));
    let edit = |target: &EventId, id: &EventId| {
        ana.text_msg("* lost")
            .edit(target, Content::text_plain("lost"))
            .event_id(id)
            .into_raw_sync()
    };
    let groups = redactable_messages(
        &[
            edit(event_id!("$older"), event_id!("$orphan1")),
            edit(event_id!("$other"), event_id!("$orphan3")),
            edit(event_id!("$older"), event_id!("$orphan2")),
        ],
        "@alice:example.org",
    );
    assert_eq!(groups, [vec!["$orphan1", "$orphan2"], vec!["$orphan3"]]);
}

#[test]
fn edit_of_redacted_message_is_listed() {
    use matrix_sdk::ruma::events::room::message::{
        RedactedRoomMessageEventContent, RoomMessageEventContentWithoutRelation as Content,
    };
    use matrix_sdk::ruma::{event_id, user_id};
    use matrix_sdk_test::event_factory::EventFactory;

    let user = user_id!("@alice:example.org");
    let ana = EventFactory::new().sender(user);
    let groups = redactable_messages(
        &[
            ana.redacted(user, RedactedRoomMessageEventContent::new())
                .event_id(event_id!("$gone"))
                .into_raw_sync(),
            ana.text_msg("* words")
                .edit(event_id!("$gone"), Content::text_plain("words"))
                .event_id(event_id!("$edit"))
                .into_raw_sync(),
        ],
        "@alice:example.org",
    );
    assert_eq!(groups, [["$edit"]]);
}

#[test]
fn purge_list_skips_others_redacted() {
    use matrix_sdk::ruma::events::room::message::{
        RedactedRoomMessageEventContent, RoomMessageEventContentWithoutRelation as Content,
    };
    use matrix_sdk::ruma::{event_id, user_id};
    use matrix_sdk_test::event_factory::EventFactory;

    let (ana_id, bob_id) = (user_id!("@alice:example.org"), user_id!("@bob:example.org"));
    let ana = EventFactory::new().sender(ana_id);
    let bob = EventFactory::new().sender(bob_id);
    let groups = redactable_messages(
        &[
            ana.text_msg("kept")
                .event_id(event_id!("$mine"))
                .into_raw_sync(),
            bob.text_msg("other")
                .event_id(event_id!("$other"))
                .into_raw_sync(),
            bob.text_msg("* forged")
                .edit(event_id!("$mine"), Content::text_plain("forged"))
                .event_id(event_id!("$forged"))
                .into_raw_sync(),
            ana.redacted(ana_id, RedactedRoomMessageEventContent::new())
                .event_id(event_id!("$gone"))
                .into_raw_sync(),
        ],
        "@alice:example.org",
    );
    assert_eq!(groups, [["$mine"]]);
    assert!(redactable_messages(&[], "@alice:example.org").is_empty());
}

// The text comes from `m.new_content`. The top level only holds the "* new text" fallback.
#[test]
fn edit_collapses_into_its_original() {
    let entries = listed(&edited_events());
    assert_eq!(entries.len(), 1, "no edit row: {entries:?}");
    assert_eq!(entries[0].event_id, "$first");
    assert_eq!(entries[0].body, "newest", "no `* ` fallback");
    assert_eq!(entries[0].timestamp_ms, 100);
    assert_eq!(entries[0].edited_ms, Some(300));
}

#[test]
fn newest_edit_wins_any_order() {
    let mut events = edited_events();
    events.reverse();
    let entries = listed(&events);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].body, "newest");
    assert_eq!(entries[0].event_id, "$first");
}

#[test]
fn edit_brings_its_message_type() {
    use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation as Content;
    use matrix_sdk::ruma::{event_id, user_id};
    use matrix_sdk_test::event_factory::EventFactory;

    let factory = EventFactory::new().sender(user_id!("@alice:example.org"));
    let entries = listed(&[
        factory
            .emote("waves")
            .event_id(event_id!("$wave"))
            .server_ts(100u64)
            .into_raw_sync(),
        factory
            .emote("* waves again")
            .edit(event_id!("$wave"), Content::emote_plain("waves again"))
            .server_ts(110u64)
            .into_raw_sync(),
        factory
            .emote("grins")
            .event_id(event_id!("$grin"))
            .server_ts(120u64)
            .into_raw_sync(),
        factory
            .text_msg("* now text")
            .edit(event_id!("$grin"), Content::text_plain("now text"))
            .server_ts(130u64)
            .into_raw_sync(),
    ]);
    let [wave, grin] = <[ArchiveEntry; 2]>::try_from(entries).expect("two rows");
    assert_eq!(wave.body, "waves again");
    assert!(wave.action, "edit keeps action");
    assert_eq!(grin.body, "now text");
    assert!(!grin.action, "edit ends action");
}

#[test]
fn thread_reply_names_thread() {
    use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation as Content;
    use matrix_sdk::ruma::{event_id, user_id};
    use matrix_sdk_test::event_factory::EventFactory;

    let factory = EventFactory::new().sender(user_id!("@alice:example.org"));
    let entries = listed(&[
        factory
            .text_msg("in the thread")
            .in_thread(event_id!("$root"), event_id!("$root"))
            .event_id(event_id!("$reply"))
            .server_ts(100u64)
            .into_raw_sync(),
        factory
            .text_msg("* edited")
            .edit(event_id!("$reply"), Content::text_plain("edited"))
            .server_ts(200u64)
            .into_raw_sync(),
        factory
            .text_msg("in the room")
            .event_id(event_id!("$plain"))
            .server_ts(300u64)
            .into_raw_sync(),
    ]);
    let [reply, plain] = <[ArchiveEntry; 2]>::try_from(entries).expect("two rows");
    assert_eq!(reply.thread_root.as_deref(), Some("$root"));
    assert_eq!(reply.body, "edited");
    assert_eq!(plain.thread_root, None);
}

#[test]
fn foreign_edit_is_ignored() {
    use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation as Content;
    use matrix_sdk::ruma::{event_id, user_id};
    use matrix_sdk_test::event_factory::EventFactory;

    let ana = EventFactory::new().sender(user_id!("@alice:example.org"));
    let bob = EventFactory::new().sender(user_id!("@bob:example.org"));
    let entries = listed(&[
        ana.text_msg("mine")
            .event_id(event_id!("$mine"))
            .server_ts(100u64)
            .into_raw_sync(),
        bob.text_msg("* forged")
            .edit(event_id!("$mine"), Content::text_plain("forged"))
            .server_ts(200u64)
            .into_raw_sync(),
    ]);
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].body, "mine");
}

#[test]
fn orphan_edits_collapse_to_one_row() {
    use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation as Content;
    use matrix_sdk::ruma::{event_id, user_id};
    use matrix_sdk_test::event_factory::EventFactory;

    let ana = EventFactory::new().sender(user_id!("@alice:example.org"));
    let first = ana
        .text_msg("first")
        .event_id(event_id!("$a"))
        .server_ts(100u64)
        .into_raw_sync();
    let fix_one = ana
        .text_msg("* typo fixed")
        .edit(event_id!("$older"), Content::text_plain("typo fixed"))
        .event_id(event_id!("$fix1"))
        .server_ts(200u64)
        .into_raw_sync();
    let second = ana
        .text_msg("second")
        .event_id(event_id!("$b"))
        .server_ts(300u64)
        .into_raw_sync();
    let fix_two = ana
        .text_msg("* typo fixed again")
        .edit(event_id!("$older"), Content::text_plain("typo fixed again"))
        .event_id(event_id!("$fix2"))
        .server_ts(400u64)
        .into_raw_sync();
    let entries = listed(&[first, fix_one, second, fix_two]);
    let ids: Vec<&str> = entries
        .iter()
        .map(|entry| entry.event_id.as_str())
        .collect();
    assert_eq!(ids, ["$a", "$b", "$older"], "{entries:?}");
    let row = &entries[2];
    assert_eq!(row.body, "typo fixed again");
    assert_eq!(row.sender, "@alice:example.org");
    assert_eq!(row.timestamp_ms, 400);
    assert_eq!(row.edited_ms, Some(400));
    assert_eq!(row.body_state, BodyState::Readable);
    assert!(row.lone_edit);
    assert!(!entries[0].lone_edit && !entries[1].lone_edit);
}

#[test]
fn orphan_edits_keep_two_rows() {
    use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation as Content;
    use matrix_sdk::ruma::{event_id, user_id, EventId, UserId};
    use matrix_sdk_test::event_factory::EventFactory;

    let edit = |sender: &UserId, words: &str, id: &EventId, ts: u64| {
        EventFactory::new()
            .sender(sender)
            .text_msg(format!("* {words}"))
            .edit(event_id!("$older"), Content::text_plain(words))
            .event_id(id)
            .server_ts(ts)
            .into_raw_sync()
    };
    let entries = listed(&[
        edit(
            user_id!("@alice:example.org"),
            "real",
            event_id!("$e1"),
            100,
        ),
        edit(
            user_id!("@bob:example.org"),
            "forged",
            event_id!("$e2"),
            200,
        ),
    ]);
    let rows: Vec<(&str, &str, &str)> = entries
        .iter()
        .map(|e| (e.event_id.as_str(), e.sender.as_str(), e.body.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("$older", "@alice:example.org", "real"),
            ("$older", "@bob:example.org", "forged")
        ]
    );
}

#[test]
fn unreadable_message_takes_edit_words() {
    use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation as Content;
    use matrix_sdk::ruma::{event_id, user_id};
    use matrix_sdk_test::event_factory::EventFactory;

    let ana = EventFactory::new().sender(user_id!("@alice:example.org"));
    let unreadable: Raw<AnySyncTimelineEvent> = Raw::new(&serde_json::json!({
        "type": "m.room.encrypted",
        "event_id": "$utd",
        "sender": "@alice:example.org",
        "origin_server_ts": 100,
        "content": {
            "algorithm": "m.megolm.v1.aes-sha2",
            "ciphertext": "AwgAEpABhetEzzZzyYrxtEVUtQ",
            "sender_key": "sender-key",
            "device_id": "DEVICE",
            "session_id": "session"
        }
    }))
    .expect("raw json")
    .cast_unchecked();
    let entries = listed(&[
        unreadable,
        ana.text_msg("* readable")
            .edit(event_id!("$utd"), Content::text_plain("readable"))
            .event_id(event_id!("$fix"))
            .server_ts(200u64)
            .into_raw_sync(),
    ]);
    let [row] = <[ArchiveEntry; 1]>::try_from(entries).expect("one row");
    assert_eq!(
        (row.event_id.as_str(), row.body.as_str()),
        ("$utd", "readable")
    );
    assert_ne!(row.body_state, BodyState::Unreadable, "now readable");
    assert_eq!((row.timestamp_ms, row.edited_ms), (100, Some(200)));
}

#[test]
fn same_millisecond_edits_tie() {
    use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation as Content;
    use matrix_sdk::ruma::{event_id, user_id};
    use matrix_sdk_test::event_factory::EventFactory;

    let ana = EventFactory::new().sender(user_id!("@alice:example.org"));
    let mut events = vec![
        ana.text_msg("old")
            .event_id(event_id!("$m"))
            .server_ts(100u64)
            .into_raw_sync(),
        ana.text_msg("* one")
            .edit(event_id!("$m"), Content::text_plain("one"))
            .event_id(event_id!("$e1"))
            .server_ts(200u64)
            .into_raw_sync(),
        ana.text_msg("* two")
            .edit(event_id!("$m"), Content::text_plain("two"))
            .event_id(event_id!("$e2"))
            .server_ts(200u64)
            .into_raw_sync(),
    ];
    assert_eq!(listed(&events)[0].body, "two");
    events.reverse();
    assert_eq!(listed(&events)[0].body, "two");
}

#[test]
fn edit_of_edit_is_ignored() {
    use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation as Content;
    use matrix_sdk::ruma::{event_id, user_id, EventId};
    use matrix_sdk_test::event_factory::EventFactory;

    let ana = EventFactory::new().sender(user_id!("@alice:example.org"));
    let edit = |target: &EventId, id: &EventId, words: &str, ts: u64| {
        ana.text_msg(format!("* {words}"))
            .edit(target, Content::text_plain(words))
            .event_id(id)
            .server_ts(ts)
            .into_raw_sync()
    };
    let events = [
        ana.text_msg("old")
            .event_id(event_id!("$m"))
            .server_ts(100u64)
            .into_raw_sync(),
        edit(event_id!("$m"), event_id!("$e1"), "one", 200),
        edit(event_id!("$e1"), event_id!("$e2"), "two", 300),
        edit(event_id!("$e2"), event_id!("$e3"), "three", 400),
    ];
    for events in [events.to_vec(), events.iter().rev().cloned().collect()] {
        let entries = listed(&events);
        assert_eq!(entries.len(), 1, "{entries:?}");
        assert_eq!(
            (entries[0].event_id.as_str(), entries[0].body.as_str()),
            ("$m", "one")
        );
        assert_eq!(entries[0].edited_ms, Some(200));
    }
    let groups = redactable_messages(&events, "@alice:example.org");
    assert_eq!(groups, [["$m", "$e1", "$e2", "$e3"]], "one message");
}

#[test]
fn edit_does_not_undo_redaction() {
    use matrix_sdk::ruma::events::room::message::{
        RedactedRoomMessageEventContent, RoomMessageEventContentWithoutRelation as Content,
    };
    use matrix_sdk::ruma::{event_id, user_id};
    use matrix_sdk_test::event_factory::EventFactory;

    let ana = user_id!("@alice:example.org");
    let factory = EventFactory::new().sender(ana);
    let entries = listed(&[
        factory
            .redacted(ana, RedactedRoomMessageEventContent::new())
            .event_id(event_id!("$gone"))
            .into_raw_sync(),
        factory
            .text_msg("* back")
            .edit(event_id!("$gone"), Content::text_plain("back"))
            .into_raw_sync(),
    ]);
    assert_eq!(entries.len(), 1);
    assert!(entries[0].body_state.is_deleted());
    assert!(entries[0].body.is_empty());
}

#[test]
fn unreadable_message_matches_only_sender() {
    let mut unreadable = entry("$a", "@alice:example.org", "", 100);
    unreadable.body_state = BodyState::Unreadable;
    assert!(unreadable.body.is_empty());
    let found = crate::search_history::found::Found::from(unreadable);
    assert!(!found.matches("anything"));
    assert!(found.matches("alice"));
}

// A deleted encrypted message as `/messages` returns it: no ciphertext, redaction in `unsigned`.
fn redacted_encrypted(id: &str, sender: &str, ts: u64) -> Raw<AnySyncTimelineEvent> {
    Raw::new(&serde_json::json!({
        "type": "m.room.encrypted",
        "event_id": id,
        "sender": sender,
        "origin_server_ts": ts,
        "content": {},
        "unsigned": {"redacted_because": {
            "type": "m.room.redaction",
            "event_id": "$redaction",
            "sender": sender,
            "origin_server_ts": ts + 1,
            "content": {}
        }}
    }))
    .expect("raw json")
    .cast_unchecked()
}

#[test]
fn redacted_encrypted_is_not_unreadable() {
    let [row] = <[ArchiveEntry; 1]>::try_from(listed(&[redacted_encrypted(
        "$utd",
        "@alice:example.org",
        100,
    )]))
    .expect("one row");
    assert_eq!(
        row.body_state,
        BodyState::DeletedEncrypted,
        "no decrypted copy"
    );
    assert!(row.body.is_empty());
}

#[test]
fn redacted_decrypted_is_plain_deleted() {
    use matrix_sdk::ruma::events::room::message::RedactedRoomMessageEventContent;
    use matrix_sdk::ruma::user_id;
    use matrix_sdk_test::event_factory::EventFactory;

    let ana = user_id!("@alice:example.org");
    let [row] = <[ArchiveEntry; 1]>::try_from(listed(&[EventFactory::new()
        .sender(ana)
        .redacted(ana, RedactedRoomMessageEventContent::new())
        .into_raw_sync()]))
    .expect("one row");
    assert!(row.body_state.is_deleted());
    assert_ne!(row.body_state, BodyState::DeletedEncrypted);
}

#[test]
fn edit_adds_no_redacted_words() {
    use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation as Content;
    use matrix_sdk::ruma::{event_id, user_id};
    use matrix_sdk_test::event_factory::EventFactory;

    let ana = EventFactory::new().sender(user_id!("@alice:example.org"));
    let entries = listed(&[
        redacted_encrypted("$utd", "@alice:example.org", 100),
        ana.text_msg("* back")
            .edit(event_id!("$utd"), Content::text_plain("back"))
            .event_id(event_id!("$fix"))
            .server_ts(200u64)
            .into_raw_sync(),
    ]);
    let [row] = <[ArchiveEntry; 1]>::try_from(entries).expect("one row");
    assert!(row.body_state.is_deleted());
    assert!(
        row.body_state == BodyState::DeletedEncrypted,
        "sealed despite edit"
    );
    assert!(row.body.is_empty(), "deleted text stays gone");
}

#[test]
fn purge_list_skips_redacted_encrypted() {
    let groups = redactable_messages(
        &[redacted_encrypted("$utd", "@alice:example.org", 100)],
        "@alice:example.org",
    );
    assert!(groups.is_empty(), "{groups:?}");
}

#[test]
fn purge_list_holds_person_sticker() {
    use matrix_sdk::ruma::events::room::ImageInfo;
    use matrix_sdk::ruma::{event_id, mxc_uri, user_id};
    use matrix_sdk_test::event_factory::EventFactory;

    let sticker = |who: &matrix_sdk::ruma::UserId, id| {
        EventFactory::new()
            .sender(who)
            .sticker("cat", ImageInfo::new(), mxc_uri!("mxc://hs/cat").to_owned())
            .event_id(id)
            .into_raw_sync()
    };
    let events = [
        sticker(user_id!("@alice:example.org"), event_id!("$s1")),
        sticker(user_id!("@bob:example.org"), event_id!("$s2")),
    ];
    assert_eq!(
        redactable_messages(&events, "@alice:example.org"),
        [["$s1"]]
    );
}
