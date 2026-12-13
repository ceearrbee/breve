use crate::support::test_users::{ALICE, BOB};
use matrix_sdk::ruma::events::room::message::{
    RedactedRoomMessageEventContent, RoomMessageEventContentWithoutRelation,
};
use matrix_sdk::ruma::events::AnyTimelineEvent;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{event_id, owned_mxc_uri, room_id, OwnedEventId};
use matrix_sdk::test_utils::mocks::{MatrixMockServer, RoomMessagesResponseTemplate};
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_test::JoinedRoomBuilder;

use super::super::ExportFormat;
use super::*;
use crate::test_support::on_app_runtime;

#[test]
fn edit_adds_no_deleted_words() {
    let line = |id: &str, body: &str| ExportedMessage {
        event_id: Some(id.to_owned()),
        sender: "@carol:localhost".to_owned(),
        sender_id: "@carol:localhost".to_owned(),
        timestamp_ms: 1,
        date: String::new(),
        time: String::new(),
        body: body.to_owned(),
        action: false,
        attachment: None,
    };
    let deleted = "[message deleted]";
    let mut lines = vec![line("$gone", deleted), line("$kept", "old")];
    let edits: HashMap<(String, String), Edited> = [
        (
            ("$gone".to_owned(), "@carol:localhost".to_owned()),
            Edited {
                stamp: (1, "$e1".to_owned()),
                body: "secret".to_owned(),
                action: false,
            },
        ),
        (
            ("$kept".to_owned(), "@carol:localhost".to_owned()),
            Edited {
                stamp: (1, "$e2".to_owned()),
                body: "new".to_owned(),
                action: false,
            },
        ),
    ]
    .into_iter()
    .collect();
    let gone: HashSet<String> = ["$gone".to_owned()].into_iter().collect();
    apply_edits(&mut lines, &edits, &gone);
    assert_eq!(lines[0].body, deleted, "deleted text stays gone");
    assert_eq!(lines[1].body, "new");
}

fn deleted_encrypted_json(id: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "m.room.encrypted",
        "event_id": id,
        "sender": "@carol:localhost",
        "origin_server_ts": 1,
        "content": {},
        "unsigned": {"redacted_because": {
            "type": "m.room.redaction",
            "event_id": "$redaction",
            "sender": "@carol:localhost",
            "origin_server_ts": 2,
            "content": {}
        }}
    })
}

#[test]
fn deleted_encrypted_reads_as_sealed() {
    let event: AnySyncTimelineEvent =
        serde_json::from_value(deleted_encrypted_json("$gone")).expect("a redacted event");
    let Some(Item::Deleted { line, sealed }) = item_of(&event) else {
        panic!("the line of a deleted encrypted event");
    };
    assert!(sealed, "unknown event type");
    assert_eq!(line.body, "[encrypted message deleted]");
    assert!(!line.body.contains("read"), "{}", line.body);
}

fn not_cancelled() -> (Arc<AtomicUsize>, Arc<AtomicBool>) {
    (
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicBool::new(false)),
    )
}

#[test]
fn last_edit_read_per_kind() {
    on_app_runtime(async {
        let room_id = room_id!("!export:localhost");
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id).await;
        let f = EventFactory::new().room(room_id).sender(*ALICE);
        let edit = |body: &str| RoomMessageEventContentWithoutRelation::text_plain(body);
        let chunk = vec![
            f.text_msg("* not yours")
                .sender(*BOB)
                .edit(event_id!("$first"), edit("not yours"))
                .into_raw_timeline(),
            f.text_msg("* last")
                .edit(event_id!("$first"), edit("last"))
                .server_ts(30)
                .into_raw_timeline(),
            f.text_msg("* middle")
                .edit(event_id!("$first"), edit("middle"))
                .server_ts(20)
                .into_raw_timeline(),
            f.encrypted("ciphertext", "key", "DEVICE", "session")
                .into_raw_timeline(),
            f.redacted(*ALICE, RedactedRoomMessageEventContent::new())
                .into_raw_timeline(),
            f.poll_start("fallback", "Lunch?", vec!["Yes", "No"])
                .into_raw_timeline(),
            f.image("cat.png".to_owned(), owned_mxc_uri!("mxc://hs/cat"))
                .into_raw_timeline(),
            f.text_msg("first")
                .event_id(event_id!("$first"))
                .into_raw_timeline(),
        ];
        let member = EventFactory::new()
            .room(room_id)
            .member(*ALICE)
            .display_name("Alice")
            .into_raw();
        let response = RoomMessagesResponseTemplate {
            state: vec![member],
            ..RoomMessagesResponseTemplate::default()
        };
        server
            .mock_room_messages()
            .ok(response.events(chunk))
            .mount()
            .await;

        let (progress, cancel) = not_cancelled();
        let export = collect(room, Arc::clone(&progress), cancel)
            .await
            .expect("an export");
        let bodies: Vec<&str> = export.messages.iter().map(|m| m.body.as_str()).collect();
        assert_eq!(
            bodies,
            [
                "last",
                "cat.png",
                "[poll] Lunch?",
                "[message deleted]",
                "[unable to decrypt]"
            ]
        );
        assert!(export.complete);
        assert_eq!(progress.load(Ordering::Relaxed), 5);
        assert_eq!(export.messages[0].sender, "Alice");
        let attachment = export.messages[1].attachment.as_ref().expect("a file");
        assert_eq!(attachment.mxc_uri, "mxc://hs/cat");
        assert_eq!(attachment.kind, "images");
    });
}

#[test]
fn later_edit_wins_any_order() {
    on_app_runtime(async {
        let f = EventFactory::new()
            .room(room_id!("!purge:localhost"))
            .sender(*ALICE);
        let edit = |body: &str| RoomMessageEventContentWithoutRelation::text_plain(body);
        let original = || {
            f.text_msg("first")
                .event_id(event_id!("$m"))
                .server_ts(5)
                .into_raw_timeline()
        };
        let older = f
            .text_msg("* older")
            .edit(event_id!("$m"), edit("older words"))
            .server_ts(10)
            .into_raw_timeline();
        let newer = f
            .text_msg("* newer")
            .edit(event_id!("$m"), edit("newer words"))
            .server_ts(20)
            .into_raw_timeline();
        let export = export_of(vec![older, newer, original()]).await;
        assert_eq!(bodies(&export), ["newer words"]);

        let same = |id, body: &str| {
            f.text_msg("* same")
                .edit(event_id!("$m"), edit(body))
                .event_id(id)
                .server_ts(10)
                .into_raw_timeline()
        };
        for chunk in [
            vec![
                same(event_id!("$e1"), "one"),
                same(event_id!("$e2"), "two"),
                original(),
            ],
            vec![
                same(event_id!("$e2"), "two"),
                same(event_id!("$e1"), "one"),
                original(),
            ],
        ] {
            assert_eq!(bodies(&export_of(chunk).await), ["two"]);
        }
    });
}

#[test]
fn kept_edit_restores_no_words() {
    on_app_runtime(async {
        let f = EventFactory::new()
            .room(room_id!("!purge:localhost"))
            .sender(*ALICE);
        let chunk = vec![
            f.text_msg("* secret")
                .edit(
                    event_id!("$gone"),
                    RoomMessageEventContentWithoutRelation::text_plain("secret"),
                )
                .into_raw_timeline(),
            f.redacted(*ALICE, RedactedRoomMessageEventContent::new())
                .event_id(event_id!("$gone"))
                .into_raw_timeline(),
        ];
        let export = export_of(chunk).await;
        let bodies: Vec<&str> = export.messages.iter().map(|m| m.body.as_str()).collect();
        assert_eq!(bodies, ["[message deleted]"]);
    });
}

#[test]
fn kept_edit_leaves_sealed_empty() {
    on_app_runtime(async {
        let f = EventFactory::new()
            .room(room_id!("!purge:localhost"))
            .sender(*ALICE);
        let gone = Raw::new(&deleted_encrypted_json("$gone"))
            .expect("raw json")
            .cast_unchecked();
        let chunk = vec![
            f.text_msg("* secret")
                .edit(
                    event_id!("$gone"),
                    RoomMessageEventContentWithoutRelation::text_plain("secret"),
                )
                .into_raw_timeline(),
            gone,
        ];
        let export = export_of(chunk).await;
        let bodies: Vec<&str> = export.messages.iter().map(|m| m.body.as_str()).collect();
        assert_eq!(bodies, ["[encrypted message deleted]"]);
    });
}

// A deleted event as `/messages` returns it, pruned, with the redaction in `unsigned`. Redaction
// removes an edit's relation. A deleted edit looks like a deleted message.
fn pruned(kind: &str, id: &str, ts: u64, by: &str, at: u64) -> Raw<AnyTimelineEvent> {
    Raw::new(&serde_json::json!({
        "type": kind,
        "event_id": id,
        "sender": "@alice:localhost",
        "origin_server_ts": ts,
        "content": {},
        "unsigned": {"redacted_because": {
            "type": "m.room.redaction",
            "event_id": format!("$redaction{at}"),
            "sender": by,
            "origin_server_ts": at,
            "content": {}
        }}
    }))
    .expect("raw json")
    .cast_unchecked()
}

async fn export_of(chunk: Vec<Raw<AnyTimelineEvent>>) -> Export {
    export_in(None, chunk).await
}

async fn export_in(version: Option<&str>, chunk: Vec<Raw<AnyTimelineEvent>>) -> Export {
    let room_id = room_id!("!purge:localhost");
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room = match version {
        None => server.sync_joined_room(&client, room_id).await,
        Some(version) => {
            let create = Raw::new(&serde_json::json!({
                "type": "m.room.create", "state_key": "", "event_id": "$create",
                "sender": "@mod:localhost", "origin_server_ts": 1,
                "content": {"room_version": version, "creator": "@mod:localhost"}
            }))
            .expect("raw json")
            .cast_unchecked();
            server
                .sync_room(
                    &client,
                    JoinedRoomBuilder::new(room_id).add_state_bulk([create]),
                )
                .await
        }
    };
    server
        .mock_room_messages()
        .ok(RoomMessagesResponseTemplate::default().events(chunk))
        .mount()
        .await;
    let (progress, cancel) = not_cancelled();
    collect(room, progress, cancel).await.expect("an export")
}

fn bodies(export: &Export) -> Vec<&str> {
    export.messages.iter().map(|m| m.body.as_str()).collect()
}

#[test]
fn purge_with_edits_one_line() {
    on_app_runtime(async {
        let export = export_of(vec![
            pruned("m.room.message", "$e2", 300, "@mod:localhost", 5_002),
            pruned("m.room.message", "$e1", 200, "@mod:localhost", 5_001),
            pruned("m.room.message", "$m", 100, "@mod:localhost", 5_000),
        ])
        .await;
        assert_eq!(bodies(&export), ["[3 messages deleted]"]);
        assert_eq!(export.messages[0].event_id.as_deref(), Some("$m"));
        for format in [
            ExportFormat::Text,
            ExportFormat::Markdown,
            ExportFormat::Html,
            ExportFormat::Json,
        ] {
            let out = export.render(format);
            assert!(out.contains("[3 messages deleted]"), "{format:?}");
            assert!(!out.contains("[message deleted]"), "{format:?}");
        }
        let json: serde_json::Value =
            serde_json::from_str(&export.render(ExportFormat::Json)).expect("json");
        let messages = json["messages"].as_array().expect("an array");
        assert_eq!(messages.len(), 1, "one group object");
        assert_eq!(messages[0]["body"], "[3 messages deleted]");
        assert_eq!(messages[0]["sender_id"], "@alice:localhost");
    });
}

#[test]
fn named_deleted_edit_joins_lines() {
    let edit = |id: &str, ts: u64, at: u64| {
        let mut event = pruned("m.room.message", id, ts, "@mod:localhost", at)
            .deserialize_as_unchecked::<serde_json::Value>()
            .expect("json");
        event["content"] = serde_json::json!({
            "m.relates_to": {"rel_type": "m.replace", "event_id": "$m"}
        });
        Raw::new(&event)
            .expect("raw json")
            .cast_unchecked::<AnyTimelineEvent>()
    };
    let live = |id: &str, ts: u64| {
        Raw::new(&serde_json::json!({
            "type": "m.room.message",
            "event_id": id,
            "sender": "@bob:localhost",
            "origin_server_ts": ts,
            "content": {"msgtype": "m.text", "body": "words"}
        }))
        .expect("raw json")
        .cast_unchecked::<AnyTimelineEvent>()
    };
    let chunk = move || {
        vec![
            edit("$e2", 300, 5_002),
            live("$other", 250),
            edit("$e1", 200, 5_001),
            live("$first", 150),
            pruned("m.room.message", "$m", 100, "@mod:localhost", 5_000),
        ]
    };
    on_app_runtime(async move {
        let export = export_in(Some("org.matrix.msc3389.11"), chunk()).await;
        assert_eq!(bodies(&export), ["[3 messages deleted]", "words", "words"]);
        assert_eq!(export.messages[0].event_id.as_deref(), Some("$m"));
        let stable = export_in(Some("11"), chunk()).await;
        assert_eq!(stable.messages.len(), 5, "stable room, no join");
    });
}

// With no cached copy, a pruned `m.room.encrypted` deletion reads as a deleted encrypted message.
// A deleted reaction looks the same. The line never joins a group and ends the run it's in.
#[test]
fn uncached_sealed_deletion_never_groups() {
    on_app_runtime(async {
        let by = "@mod:localhost";
        let export = export_of(vec![
            pruned("m.room.encrypted", "$e2", 300, by, 5_002),
            pruned("m.room.encrypted", "$e1", 200, by, 5_001),
            pruned("m.room.message", "$m", 100, by, 5_000),
        ])
        .await;
        assert_eq!(
            bodies(&export),
            [
                "[message deleted]",
                "[encrypted message deleted]",
                "[encrypted message deleted]"
            ]
        );
        assert_eq!(export.messages[0].event_id.as_deref(), Some("$m"));

        let between = export_of(vec![
            pruned("m.room.message", "$m2", 300, by, 5_002),
            pruned("m.room.encrypted", "$e", 200, by, 5_001),
            pruned("m.room.message", "$m1", 100, by, 5_000),
        ])
        .await;
        assert_eq!(
            bodies(&between),
            [
                "[message deleted]",
                "[encrypted message deleted]",
                "[message deleted]"
            ]
        );

        let alone = export_of(vec![pruned("m.room.encrypted", "$e", 100, by, 5_000)]).await;
        assert_eq!(bodies(&alone), ["[encrypted message deleted]"]);
    });
}

#[test]
fn named_sealed_edit_joins_message() {
    let sealed = |id: &str, ts: u64, at: u64, rel: serde_json::Value| {
        let mut event = pruned("m.room.encrypted", id, ts, "@mod:localhost", at)
            .deserialize_as_unchecked::<serde_json::Value>()
            .expect("json");
        event["content"] = serde_json::json!({ "m.relates_to": rel });
        Raw::new(&event)
            .expect("raw json")
            .cast_unchecked::<AnyTimelineEvent>()
    };
    let chunk = move || {
        let replace = serde_json::json!({"rel_type": "m.replace", "event_id": "$m"});
        let annotate =
            serde_json::json!({"rel_type": "m.annotation", "event_id": "$m", "key": "x"});
        vec![
            sealed("$reaction", 300, 5_002, annotate),
            sealed("$edit", 200, 5_001, replace),
            pruned("m.room.encrypted", "$m", 100, "@mod:localhost", 5_000),
        ]
    };
    on_app_runtime(async move {
        let export = export_in(Some("org.matrix.msc3389.11"), chunk()).await;
        assert_eq!(
            bodies(&export),
            ["[2 messages deleted]", "[encrypted message deleted]"]
        );
        assert_eq!(export.messages[0].event_id.as_deref(), Some("$m"));
        let stable = export_in(Some("11"), chunk()).await;
        assert_eq!(stable.messages.len(), 3, "stable room, no join");
    });
}

#[test]
fn sealed_deletion_by_other_alone() {
    on_app_runtime(async {
        let export = export_of(vec![
            pruned("m.room.encrypted", "$e2", 300, "@other:localhost", 5_002),
            pruned("m.room.encrypted", "$e1", 200, "@mod:localhost", 5_001),
            pruned("m.room.message", "$m", 100, "@mod:localhost", 5_000),
        ])
        .await;
        assert_eq!(
            bodies(&export),
            [
                "[message deleted]",
                "[encrypted message deleted]",
                "[encrypted message deleted]"
            ]
        );
    });
}

fn synced(event: &serde_json::Value) -> Raw<AnySyncTimelineEvent> {
    Raw::new(event).expect("raw json").cast_unchecked()
}

fn cached_deleted(kind: &str, id: &str) -> Raw<AnySyncTimelineEvent> {
    synced(&serde_json::json!({
        "type": kind,
        "event_id": id,
        "sender": "@alice:localhost",
        "origin_server_ts": 100,
        "content": {},
        "unsigned": {"redacted_because": {
            "type": "m.room.redaction",
            "event_id": "$cached_redaction",
            "sender": "@mod:localhost",
            "origin_server_ts": 5_000,
            "content": {}
        }}
    }))
}

async fn export_with_cache(
    cached: Vec<Raw<AnySyncTimelineEvent>>,
    chunk: Vec<Raw<AnyTimelineEvent>>,
) -> Export {
    let room_id = room_id!("!cache:localhost");
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let ids: Vec<OwnedEventId> = cached
        .iter()
        .filter_map(|event| event.get_field("event_id").ok().flatten())
        .collect();
    let joined = cached
        .into_iter()
        .fold(JoinedRoomBuilder::new(room_id), |room, event| {
            room.add_timeline_event(event)
        });
    let room = server.sync_room(&client, joined).await;
    let (cache, _drop_handles) = crate::matrix::room_cache::of(&room)
        .await
        .expect("the cache of the room");
    for _ in 0..200 {
        let mut held = 0;
        for id in &ids {
            if cache.find_event(id).await.ok().flatten().is_some() {
                held += 1;
            }
        }
        if held == ids.len() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    server
        .mock_room_messages()
        .ok(RoomMessagesResponseTemplate::default().events(chunk))
        .mount()
        .await;
    let (progress, cancel) = not_cancelled();
    collect(room, progress, cancel).await.expect("an export")
}

#[test]
fn cached_copy_makes_plain_deleted() {
    on_app_runtime(async {
        let by = "@mod:localhost";
        let export = export_with_cache(
            vec![cached_deleted("m.room.message", "$known")],
            vec![pruned("m.room.encrypted", "$known", 100, by, 5_000)],
        )
        .await;
        assert_eq!(bodies(&export), ["[message deleted]"]);

        let export = export_with_cache(
            vec![
                cached_deleted("m.room.message", "$k1"),
                cached_deleted("m.room.message", "$k2"),
            ],
            vec![
                pruned("m.room.encrypted", "$sealed", 300, by, 5_002),
                pruned("m.room.encrypted", "$k2", 200, by, 5_001),
                pruned("m.room.encrypted", "$k1", 100, by, 5_000),
            ],
        )
        .await;
        assert_eq!(
            bodies(&export),
            ["[2 messages deleted]", "[encrypted message deleted]"]
        );
    });
}

#[test]
fn cached_reaction_makes_no_line() {
    on_app_runtime(async {
        let by = "@mod:localhost";
        let export = export_with_cache(
            vec![cached_deleted("m.reaction", "$reaction")],
            vec![
                pruned("m.room.encrypted", "$reaction", 200, by, 5_001),
                pruned("m.room.message", "$m", 100, by, 5_000),
            ],
        )
        .await;
        assert_eq!(bodies(&export), ["[message deleted]"]);
    });
}

#[test]
fn sealed_or_live_cache_neutral() {
    on_app_runtime(async {
        let live = synced(&serde_json::json!({
            "type": "m.room.message",
            "event_id": "$live",
            "sender": "@alice:localhost",
            "origin_server_ts": 100,
            "content": {"msgtype": "m.text", "body": "the words"}
        }));
        let export = export_with_cache(
            vec![cached_deleted("m.room.encrypted", "$sealed"), live],
            vec![
                pruned("m.room.encrypted", "$live", 200, "@other:localhost", 9_000),
                pruned("m.room.encrypted", "$sealed", 100, "@mod:localhost", 5_000),
            ],
        )
        .await;
        assert_eq!(
            bodies(&export),
            ["[encrypted message deleted]", "[encrypted message deleted]"]
        );
        let text = export.render(ExportFormat::Text);
        assert!(!text.contains("the words"), "{text}");
    });
}

#[test]
fn single_deleted_message_gets_placeholder() {
    on_app_runtime(async {
        let export = export_of(vec![pruned(
            "m.room.message",
            "$m",
            100,
            "@alice:localhost",
            5_000,
        )])
        .await;
        assert_eq!(bodies(&export), ["[message deleted]"]);
    });
}

#[test]
fn split_deletion_splits_line() {
    on_app_runtime(async {
        let room_id = room_id!("!purge:localhost");
        let live = EventFactory::new()
            .room(room_id)
            .sender(*ALICE)
            .text_msg("between")
            .into_raw_timeline();
        let export = export_of(vec![
            pruned("m.room.message", "$f2", 950, "@mod:localhost", 140_004),
            pruned("m.room.message", "$f1", 900, "@mod:localhost", 140_003),
            pruned("m.room.message", "$d2", 700, "@mod:localhost", 70_001),
            pruned("m.room.message", "$d1", 600, "@mod:localhost", 70_000),
            live,
            pruned("m.room.message", "$c", 400, "@other:localhost", 62_000),
            pruned("m.room.message", "$b", 300, "@mod:localhost", 62_000),
            pruned("m.room.message", "$a2", 200, "@mod:localhost", 1_001),
            pruned("m.room.message", "$a1", 100, "@mod:localhost", 1_000),
        ])
        .await;
        assert_eq!(
            bodies(&export),
            [
                "[2 messages deleted]",
                "[message deleted]",
                "[message deleted]",
                "between",
                "[2 messages deleted]",
                "[2 messages deleted]",
            ]
        );
    });
}

#[test]
fn midnight_purge_line_per_day() {
    on_app_runtime(async {
        let midnight = crate::test_support::local_midnight_after(1_772_582_400_000);
        let at = midnight + 600_000;
        let by = "@mod:localhost";
        let export = export_of(vec![
            pruned("m.room.message", "$n2", midnight + 60_000, by, at + 3),
            pruned("m.room.message", "$n1", midnight, by, at + 2),
            pruned("m.room.message", "$l2", midnight - 60_000, by, at + 1),
            pruned("m.room.message", "$l1", midnight - 120_000, by, at),
        ])
        .await;
        let lines: Vec<(&str, &str)> = export
            .messages
            .iter()
            .map(|m| (m.event_id.as_deref().unwrap_or(""), m.body.as_str()))
            .collect();
        assert_eq!(
            lines,
            [
                ("$l1", "[2 messages deleted]"),
                ("$n1", "[2 messages deleted]")
            ]
        );
        assert_ne!(export.messages[0].date, export.messages[1].date);
        let markdown = export.render(ExportFormat::Markdown);
        for message in &export.messages {
            assert!(
                markdown.contains(&format!("## {}", message.date)),
                "{markdown}"
            );
        }
    });
}

#[test]
fn deleted_lines_join_per_deleter() {
    let line = |id: &str, sender: &str| ExportedMessage {
        event_id: Some(id.to_owned()),
        sender: sender.to_owned(),
        sender_id: sender.to_owned(),
        timestamp_ms: 1,
        date: String::new(),
        time: String::new(),
        body: "[message deleted]".to_owned(),
        action: false,
        attachment: None,
    };
    let redaction = |by: &str, at_ms: u64| Redaction {
        by: by.to_owned(),
        at_ms,
    };
    let redactions: HashMap<String, Joins> = [
        ("$a", redaction("@mod:example.org", 1_000)),
        ("$b", redaction("@mod:example.org", 1_001)),
        ("$c", redaction("@mod:example.org", 1_002)),
    ]
    .into_iter()
    .map(|(id, redaction)| (id.to_owned(), (redaction, None, false)))
    .collect();
    let lines = vec![
        line("$a", "@carol:example.org"),
        line("$b", "@carol:example.org"),
        line("$c", "@bob:example.org"),
        line("$d", "@bob:example.org"),
    ];
    let joined = join_deleted(lines, &redactions);
    let shown: Vec<(&str, &str)> = joined
        .iter()
        .map(|l| (l.event_id.as_deref().unwrap_or(""), l.body.as_str()))
        .collect();
    assert_eq!(
        shown,
        [
            ("$a", "[2 messages deleted]"),
            ("$c", "[message deleted]"),
            ("$d", "[message deleted]"),
        ]
    );
}

#[test]
fn action_and_edit_keep_form() {
    on_app_runtime(async {
        let f = EventFactory::new()
            .room(room_id!("!purge:localhost"))
            .sender(*ALICE);
        let chunk = vec![
            f.text_msg("* now text")
                .edit(
                    event_id!("$second"),
                    RoomMessageEventContentWithoutRelation::text_plain("now text"),
                )
                .into_raw_timeline(),
            f.emote("* bows")
                .edit(
                    event_id!("$first"),
                    RoomMessageEventContentWithoutRelation::emote_plain("bows"),
                )
                .into_raw_timeline(),
            f.emote("grins")
                .event_id(event_id!("$second"))
                .into_raw_timeline(),
            f.text_msg("plain").into_raw_timeline(),
            f.emote("waves")
                .event_id(event_id!("$first"))
                .into_raw_timeline(),
        ];
        let export = export_of(chunk).await;
        let lines: Vec<(&str, bool)> = export
            .messages
            .iter()
            .map(|m| (m.body.as_str(), m.action))
            .collect();
        assert_eq!(
            lines,
            [("bows", true), ("plain", false), ("now text", false)]
        );
    });
}

#[test]
fn canceled_export_asks_nothing() {
    on_app_runtime(async {
        let room_id = room_id!("!export:localhost");
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id).await;
        server
            .mock_room_messages()
            .ok(RoomMessagesResponseTemplate::default())
            .expect(0)
            .mount()
            .await;

        let (progress, cancel) = not_cancelled();
        cancel.store(true, Ordering::Relaxed);
        let export = collect(room, progress, cancel).await.expect("an export");
        assert!(export.messages.is_empty());
        assert!(!export.complete);
    });
}

#[test]
fn endless_history_hits_page_limit() {
    on_app_runtime(async {
        let room_id = room_id!("!export:localhost");
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id).await;
        // A new token per page. The repeat check doesn't end it.
        let pages = AtomicUsize::new(0);
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path_regex(r"/messages$"))
            .respond_with(move |_: &wiremock::Request| {
                let page = pages.fetch_add(1, Ordering::Relaxed);
                wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "start": format!("t{page}"),
                    "end": format!("t{}", page + 1),
                    "chunk": []
                }))
            })
            .expect(3)
            .mount(server.server())
            .await;

        let (progress, cancel) = not_cancelled();
        let export = collect_pages(room, progress, cancel, 3)
            .await
            .expect("an export");
        assert!(!export.complete);
        server.server().verify().await;
    });
}

#[test]
fn export_pages_open_cache_once() {
    on_app_runtime(async {
        let room_id = room_id!("!opens:localhost");
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id).await;
        let pages = AtomicUsize::new(0);
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path_regex(r"/messages$"))
            .respond_with(move |_: &wiremock::Request| {
                let page = pages.fetch_add(1, Ordering::Relaxed);
                let ts = 300 - 100 * u64::try_from(page).expect("a page");
                let event = pruned(
                    "m.room.encrypted",
                    &format!("$e{page}"),
                    ts,
                    "@mod:example.org",
                    ts,
                );
                let mut body = serde_json::json!({
                    "start": format!("t{page}"),
                    "chunk": [serde_json::to_value(&event).expect("json")]
                });
                if page < 2 {
                    body["end"] = serde_json::json!(format!("t{}", page + 1));
                }
                wiremock::ResponseTemplate::new(200).set_body_json(body)
            })
            .expect(3)
            .mount(server.server())
            .await;

        let (progress, cancel) = not_cancelled();
        let export = collect_pages(room, progress, cancel, 10)
            .await
            .expect("an export");
        assert!(export.complete);
        assert_eq!(export.messages.len(), 3);
        assert_eq!(cache_opens(room_id.as_str()), 1, "one open");
        server.server().verify().await;
    });
}

#[test]
fn refused_first_page_is_error() {
    on_app_runtime(async {
        let room_id = room_id!("!export:localhost");
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id).await;
        let (progress, cancel) = not_cancelled();
        assert!(collect(room, progress, cancel).await.is_err());
    });
}
