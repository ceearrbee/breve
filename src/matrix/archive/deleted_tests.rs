//! Grouping deleted events into rows. A purged message with its edits is one row.

use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation as Content;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{event_id, user_id, EventId, UserId};
use matrix_sdk_test::event_factory::EventFactory;

use super::{entries_of, group_deleted, ArchiveEntry, BodyState};
use crate::domain::deletion::Redaction;

// A deleted event as `/messages` returns it, pruned, with the redaction in `unsigned`.
// Redaction removes an edit's relation. A redacted edit looks the same.
fn pruned(
    kind: &str,
    id: &str,
    sender: &str,
    ts: u64,
    by: &str,
    at: u64,
) -> Raw<AnySyncTimelineEvent> {
    Raw::new(&serde_json::json!({
        "type": kind,
        "event_id": id,
        "sender": sender,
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

fn deleted(id: &str, sender: &str, ts: u64, by: &str, at: u64) -> Raw<AnySyncTimelineEvent> {
    pruned("m.room.message", id, sender, ts, by, at)
}

fn live(id: &str, sender: &str, ts: u64) -> Raw<AnySyncTimelineEvent> {
    EventFactory::new()
        .sender(UserId::parse(sender).expect("a user id"))
        .text_msg("words")
        .event_id(EventId::parse(id).expect("an event id"))
        .server_ts(ts)
        .into_raw_sync()
}

fn shown(events: &[Raw<AnySyncTimelineEvent>]) -> Vec<(String, usize)> {
    group_deleted(entries_of(events), true)
        .into_iter()
        .map(|entry| (entry.event_id, entry.group_size))
        .collect()
}

fn row(id: &str, size: usize) -> (String, usize) {
    (id.to_owned(), size)
}

#[test]
fn deleted_row_names_deleter() {
    let [gone, kept] = <[ArchiveEntry; 2]>::try_from(entries_of(&[
        deleted(
            "$gone",
            "@alice:example.org",
            100,
            "@mod:example.org",
            5_000,
        ),
        live("$kept", "@alice:example.org", 200),
    ]))
    .expect("two rows");
    assert_eq!(
        gone.redaction,
        Some(Redaction {
            by: "@mod:example.org".to_owned(),
            at_ms: 5_000
        })
    );
    assert_eq!(gone.group_size, 1);
    assert_eq!(kept.redaction, None);
}

#[test]
fn purge_with_edits_one_row() {
    let events = [
        deleted(
            "$message",
            "@alice:example.org",
            100,
            "@mod:example.org",
            5_000,
        ),
        deleted(
            "$edit1",
            "@alice:example.org",
            200,
            "@mod:example.org",
            5_001,
        ),
        deleted(
            "$edit2",
            "@alice:example.org",
            300,
            "@mod:example.org",
            5_002,
        ),
    ];
    let [group] = <[ArchiveEntry; 1]>::try_from(group_deleted(entries_of(&events), true))
        .expect("one row for the purge");
    assert_eq!(group.event_id, "$message");
    assert_eq!(group.timestamp_ms, 100);
    assert_eq!(group.group_size, 3);
    assert!(group.body_state.is_deleted());
    assert!(group.body.is_empty());
}

#[test]
fn single_deleted_message_groups_alone() {
    let events = [deleted(
        "$gone",
        "@alice:example.org",
        100,
        "@alice:example.org",
        5_000,
    )];
    assert_eq!(shown(&events), [row("$gone", 1)]);
}

#[test]
fn other_person_deletion_own_row() {
    let events = [
        deleted("$a", "@alice:example.org", 100, "@mod:example.org", 5_000),
        deleted("$b", "@alice:example.org", 200, "@other:example.org", 5_001),
    ];
    assert_eq!(shown(&events), [row("$a", 1), row("$b", 1)]);
}

#[test]
fn other_sender_deletion_own_row() {
    let events = [
        deleted("$a", "@alice:example.org", 100, "@mod:example.org", 5_000),
        deleted("$b", "@bob:example.org", 200, "@mod:example.org", 5_001),
    ];
    assert_eq!(shown(&events), [row("$a", 1), row("$b", 1)]);
}

#[test]
fn deletion_61_seconds_later_splits() {
    let pair = |gap: u64| {
        shown(&[
            deleted("$a", "@alice:example.org", 100, "@mod:example.org", 10_000),
            deleted(
                "$b",
                "@alice:example.org",
                200,
                "@mod:example.org",
                10_000 + gap,
            ),
        ])
    };
    assert_eq!(pair(60_000), [row("$a", 2)]);
    assert_eq!(pair(61_000), [row("$a", 1), row("$b", 1)]);
}

#[test]
fn live_row_between_splits_deleted() {
    let events = [
        deleted("$a", "@alice:example.org", 100, "@mod:example.org", 5_000),
        live("$between", "@bob:example.org", 150),
        deleted("$b", "@alice:example.org", 200, "@mod:example.org", 5_001),
    ];
    assert_eq!(
        shown(&events),
        [row("$a", 1), row("$between", 1), row("$b", 1)]
    );
}

#[test]
fn rows_group_in_time_order() {
    let events = [
        deleted("$a", "@alice:example.org", 100, "@mod:example.org", 5_000),
        deleted("$b", "@alice:example.org", 300, "@mod:example.org", 5_001),
        live("$between", "@bob:example.org", 200),
    ];
    assert_eq!(
        shown(&events),
        [row("$a", 1), row("$between", 1), row("$b", 1)]
    );
}

#[test]
fn purge_spans_kept_edit() {
    let ana = EventFactory::new().sender(user_id!("@alice:example.org"));
    let events = [
        deleted(
            "$message",
            "@alice:example.org",
            100,
            "@mod:example.org",
            5_000,
        ),
        ana.text_msg("* secret")
            .edit(event_id!("$message"), Content::text_plain("secret"))
            .event_id(event_id!("$kept"))
            .server_ts(150u64)
            .into_raw_sync(),
        deleted(
            "$edit",
            "@alice:example.org",
            200,
            "@mod:example.org",
            5_001,
        ),
    ];
    assert_eq!(shown(&events), [row("$message", 2)]);
}

#[test]
fn unnamed_redaction_never_groups() {
    let unnamed = |id: &str, ts: u64| {
        Raw::new(&serde_json::json!({
            "type": "m.room.message",
            "event_id": id,
            "sender": "@alice:example.org",
            "origin_server_ts": ts,
            "content": {},
            "unsigned": {"redacted_because": {"type": "m.room.redaction"}}
        }))
        .expect("raw json")
        .cast_unchecked::<AnySyncTimelineEvent>()
    };
    let events = [
        unnamed("$a", 100),
        unnamed("$b", 200),
        deleted("$c", "@alice:example.org", 300, "@mod:example.org", 5_000),
        deleted("$d", "@alice:example.org", 400, "@mod:example.org", 5_001),
    ];
    let rows = group_deleted(entries_of(&events), true);
    assert_eq!(rows[0].redaction, None);
    assert_eq!(
        rows.iter()
            .map(|entry| (entry.event_id.as_str(), entry.group_size))
            .collect::<Vec<_>>(),
        [("$a", 1), ("$b", 1), ("$c", 2)]
    );
}

// A pruned encrypted event can be a deleted reaction. It never joins a group and ends a run.
#[test]
fn deleted_encrypted_never_joins_group() {
    let sealed = |id: &str, ts: u64, at: u64| {
        pruned(
            "m.room.encrypted",
            id,
            "@alice:example.org",
            ts,
            "@mod:example.org",
            at,
        )
    };
    let events = [
        deleted("$a", "@alice:example.org", 100, "@mod:example.org", 5_000),
        sealed("$sealed", 200, 5_001),
        deleted("$b", "@alice:example.org", 300, "@mod:example.org", 5_002),
    ];
    assert_eq!(
        shown(&events),
        [row("$a", 1), row("$sealed", 1), row("$b", 1)]
    );
    let after = [
        deleted("$a", "@alice:example.org", 100, "@mod:example.org", 5_000),
        deleted("$b", "@alice:example.org", 200, "@mod:example.org", 5_001),
        sealed("$sealed", 300, 5_002),
    ];
    assert_eq!(shown(&after), [row("$a", 2), row("$sealed", 1)]);
    let only_sealed = [sealed("$s1", 100, 5_000), sealed("$s2", 200, 5_001)];
    let rows = group_deleted(entries_of(&only_sealed), true);
    assert_eq!(rows.len(), 2, "one row per event");
    assert!(rows
        .iter()
        .all(|entry| entry.body_state == BodyState::DeletedEncrypted && entry.group_size == 1));
}

#[test]
fn encrypted_deletion_by_other_alone() {
    let events = [
        deleted("$a", "@alice:example.org", 100, "@mod:example.org", 5_000),
        pruned(
            "m.room.encrypted",
            "$bob",
            "@bob:example.org",
            200,
            "@mod:example.org",
            5_001,
        ),
        pruned(
            "m.room.encrypted",
            "$other",
            "@bob:example.org",
            300,
            "@other:example.org",
            5_002,
        ),
    ];
    assert_eq!(
        shown(&events),
        [row("$a", 1), row("$bob", 1), row("$other", 1)]
    );
}

#[test]
fn unnamed_encrypted_deletion_never_joins() {
    let unnamed = Raw::new(&serde_json::json!({
        "type": "m.room.encrypted",
        "event_id": "$sealed",
        "sender": "@alice:example.org",
        "origin_server_ts": 200,
        "content": {},
        "unsigned": {"redacted_because": {"type": "m.room.redaction"}}
    }))
    .expect("raw json")
    .cast_unchecked::<AnySyncTimelineEvent>();
    let events = [
        deleted("$a", "@alice:example.org", 100, "@mod:example.org", 5_000),
        unnamed,
        deleted("$b", "@alice:example.org", 300, "@mod:example.org", 5_001),
    ];
    assert_eq!(
        shown(&events),
        [row("$a", 1), row("$sealed", 1), row("$b", 1)]
    );
}

#[test]
fn midnight_purge_splits_by_day() {
    let midnight = crate::test_support::local_midnight_after(1_772_582_400_000);
    let at = midnight + 600_000;
    let events = [
        deleted(
            "$late",
            "@alice:example.org",
            midnight - 120_000,
            "@mod:example.org",
            at,
        ),
        deleted(
            "$later",
            "@alice:example.org",
            midnight - 60_000,
            "@mod:example.org",
            at + 1,
        ),
        deleted(
            "$next",
            "@alice:example.org",
            midnight,
            "@mod:example.org",
            at + 2,
        ),
        deleted(
            "$next2",
            "@alice:example.org",
            midnight + 60_000,
            "@mod:example.org",
            at + 3,
        ),
    ];
    assert_eq!(shown(&events), [row("$late", 2), row("$next", 2)]);
    let rows = group_deleted(entries_of(&events), true);
    let days: Vec<String> = rows
        .iter()
        .map(|entry| crate::support::time::day_key(entry.timestamp_ms))
        .collect();
    assert_ne!(days[0], days[1], "own day per row");
}

#[test]
fn live_rows_keep_place_count() {
    let events = [
        live("$a", "@alice:example.org", 100),
        deleted("$b", "@alice:example.org", 200, "@mod:example.org", 5_000),
        deleted("$c", "@alice:example.org", 300, "@mod:example.org", 5_001),
        live("$d", "@alice:example.org", 400),
    ];
    assert_eq!(shown(&events), [row("$a", 1), row("$b", 2), row("$d", 1)]);
}

#[test]
fn named_edit_joins_other_rows() {
    let edit = |id: &str, ts: u64, at: u64| {
        Raw::new(&serde_json::json!({
            "type": "m.room.message",
            "event_id": id,
            "sender": "@alice:example.org",
            "origin_server_ts": ts,
            "content": {"m.relates_to": {"rel_type": "m.replace", "event_id": "$message"}},
            "unsigned": {"redacted_because": {
                "type": "m.room.redaction",
                "event_id": format!("$redaction{at}"),
                "sender": "@mod:example.org",
                "origin_server_ts": at,
                "content": {}
            }}
        }))
        .expect("raw json")
        .cast_unchecked::<AnySyncTimelineEvent>()
    };
    let events = [
        deleted(
            "$message",
            "@alice:example.org",
            100,
            "@mod:example.org",
            5_000,
        ),
        live("$other", "@bob:example.org", 150),
        edit("$edit1", 200, 5_001),
        live("$more", "@bob:example.org", 250),
        edit("$edit2", 300, 5_002),
        deleted(
            "$alone",
            "@alice:example.org",
            400,
            "@mod:example.org",
            5_003,
        ),
    ];
    assert_eq!(
        shown(&events),
        [
            row("$message", 3),
            row("$other", 1),
            row("$more", 1),
            row("$alone", 1)
        ]
    );
    let pruned_rows = group_deleted(entries_of(&events), false);
    let sizes: Vec<_> = pruned_rows
        .iter()
        .map(|entry| (entry.event_id.as_str(), entry.group_size))
        .collect();
    assert_eq!(
        sizes,
        [
            ("$message", 1),
            ("$other", 1),
            ("$edit1", 1),
            ("$more", 1),
            ("$edit2", 2)
        ]
    );
}

#[test]
fn empty_input_gives_no_rows() {
    assert!(group_deleted(Vec::new(), true).is_empty());
}

// An encrypted reaction stays alone, and under a stable room version nothing encrypted joins.
#[test]
fn named_encrypted_edit_joins_message() {
    let sealed = |id: &str, ts: u64, at: u64, rel: serde_json::Value| {
        Raw::new(&serde_json::json!({
            "type": "m.room.encrypted",
            "event_id": id,
            "sender": "@alice:example.org",
            "origin_server_ts": ts,
            "content": {"m.relates_to": rel},
            "unsigned": {"redacted_because": {
                "type": "m.room.redaction",
                "event_id": format!("$redaction{at}"),
                "sender": "@mod:example.org",
                "origin_server_ts": at,
                "content": {}
            }}
        }))
        .expect("raw json")
        .cast_unchecked::<AnySyncTimelineEvent>()
    };
    let replace = serde_json::json!({"rel_type": "m.replace", "event_id": "$message"});
    let annotate =
        serde_json::json!({"rel_type": "m.annotation", "event_id": "$message", "key": "x"});
    let events = [
        pruned(
            "m.room.encrypted",
            "$message",
            "@alice:example.org",
            100,
            "@mod:example.org",
            5_000,
        ),
        live("$other", "@bob:example.org", 150),
        sealed("$edit", 200, 5_001, replace),
        sealed("$reaction", 300, 5_002, annotate),
    ];
    assert_eq!(
        shown(&events),
        [row("$message", 2), row("$other", 1), row("$reaction", 1)]
    );
    let stable: Vec<_> = group_deleted(entries_of(&events), false)
        .into_iter()
        .map(|entry| (entry.event_id, entry.group_size))
        .collect();
    assert_eq!(
        stable,
        [
            row("$message", 1),
            row("$other", 1),
            row("$edit", 1),
            row("$reaction", 1)
        ]
    );
}
