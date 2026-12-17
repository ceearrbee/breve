use super::*;

fn entry(body: &str) -> ArchiveEntry {
    ArchiveEntry {
        event_id: "$a".to_owned(),
        sender: "@alice:example.org".to_owned(),
        body: body.to_owned(),
        timestamp_ms: 1_772_582_400_000,
        edited_ms: None,
        body_state: BodyState::Readable,
        redaction: None,
        edit_of: None,
        group_size: 1,
        action: false,
        thread_root: None,
        lone_edit: false,
        kind: Kind::Message,
    }
}

fn found(body: &str) -> Found {
    Found::from(entry(body))
}

#[test]
fn removed_message_hides_its_words() {
    let mut removed = entry("the words");
    removed.body_state = BodyState::Deleted;
    removed.body = String::new();
    let line = Found::from(removed).line("Alice");
    assert_eq!(line, "This message was deleted");
    assert!(!line.contains("the words"));
}

// A row that stands alone keeps the one-message line.
#[test]
fn deleted_group_states_message_count() {
    let mut group = found("");
    group.body_state = BodyState::Deleted;
    group.group_size = 3;
    assert_eq!(group.line("Alice"), "Deleted: 3 messages");
    group.group_size = 2;
    assert_eq!(group.line("Alice"), "Deleted: 2 messages");
    group.group_size = 1;
    assert_eq!(group.line("Alice"), "This message was deleted");
}

#[test]
fn deleted_encrypted_row_hides_count() {
    let mut sealed = found("");
    sealed.body_state = BodyState::DeletedEncrypted;
    sealed.group_size = 4;
    let line = sealed.line("Alice");
    assert_eq!(line, "Deleted encrypted message");
    assert!(!line.contains("read"), "{line}");
}

#[test]
fn unreadable_message_explains_device_limit() {
    let mut sealed = found("");
    sealed.body_state = BodyState::Unreadable;
    assert_eq!(sealed.line("Alice"), "This device can't read this message");
    assert!(!sealed.has_words(), "nothing to quote");
}

// Plain text keeps its text, and a deleted action shows no text and no action form.
#[test]
fn action_reads_as_action() {
    let mut action = found("waves");
    action.action = true;
    assert_eq!(action.line("Alice"), "* Alice waves");
    assert_eq!(found("waves").line("Alice"), "waves");
    action.body_state = BodyState::Deleted;
    action.body = String::new();
    assert_eq!(action.line("Alice"), "This message was deleted");
}

#[test]
fn lone_edit_flag_carries_over() {
    let mut edit = entry("new words");
    edit.lone_edit = true;
    edit.event_id = "$message".to_owned();
    let row = Found::from(edit);
    assert!(row.lone_edit && row.from_device);
    assert_eq!(row.event_id, "$message");
}

#[test]
fn hit_has_rank_and_thread() {
    let hit = SearchHit {
        event_id: "$h".to_owned(),
        sender: "@bob:example.org".to_owned(),
        sender_name: Some("Bo".to_owned()),
        match_order: 3,
        thread_root: Some("$root".to_owned()),
        kind: Kind::Link,
        ..SearchHit::default()
    };
    let row = Found::from(hit);
    assert_eq!(
        (row.match_order, row.kind, row.from_device),
        (3, Kind::Link, false)
    );
    assert_eq!(row.name(), "Bo");
    assert_eq!(row.note(true).as_deref(), Some("in a thread"));
    assert_eq!(found("x").note(true).as_deref(), Some("pinned"));
    assert_eq!(found("x").note(false), None);
}

// A deleted row matches by its sender, never by text it no longer has.
#[test]
fn match_reads_words_and_sender() {
    let row = found("About the books");
    assert!(row.matches("books"));
    assert!(row.matches("alice"));
    assert!(!row.matches("zebra"));
    assert!(row.matches(""));
    let mut gone = found("the books");
    gone.body_state = BodyState::Deleted;
    assert!(!gone.matches("books"));
    assert!(gone.matches("alice"));
}

#[test]
fn each_order_sorts_its_way() {
    let mut rows: Vec<Found> = [(10, 2), (30, 1), (20, 1)]
        .into_iter()
        .map(|(ts, rank)| Found {
            timestamp_ms: ts,
            match_order: rank,
            ..Found::default()
        })
        .collect();
    let stamps = |rows: &[Found]| rows.iter().map(|r| r.timestamp_ms).collect::<Vec<_>>();
    sort(&mut rows, SearchOrder::Newest);
    assert_eq!(stamps(&rows), [30, 20, 10]);
    sort(&mut rows, SearchOrder::Oldest);
    assert_eq!(stamps(&rows), [10, 20, 30]);
    sort(&mut rows, SearchOrder::BestMatch);
    assert_eq!(stamps(&rows), [30, 20, 10]);
}

#[test]
fn room_event_has_its_line() {
    let event = RoomEventEntry {
        event_id: "$e".to_owned(),
        sender: "@alice:example.org".to_owned(),
        state_key: "@alice:example.org".to_owned(),
        event_type: "m.room.member".to_owned(),
        content: serde_json::json!({"membership": "join"}),
        prev: None,
        timestamp_ms: 5,
    };
    let row = Found::of_room_event(&event, "Alice joined".to_owned(), true);
    assert_eq!(row.line("Alice"), "Alice joined");
    assert_eq!(row.kind, Kind::RoomEvent);
    assert!(!row.has_words());
}

#[test]
fn room_event_subject_is_state_key() {
    let event = crate::matrix::RoomEventEntry {
        event_id: "$kick".to_owned(),
        sender: "@mod:example.org".to_owned(),
        state_key: "@alice:example.org".to_owned(),
        event_type: "m.room.member".to_owned(),
        content: serde_json::json!({"membership": "leave"}),
        prev: Some(serde_json::json!({"membership": "join"})),
        timestamp_ms: 5,
    };
    let row = Found::of_room_event(&event, "Mod removed Alice".to_owned(), false);
    assert_eq!(row.subject, "@alice:example.org");
    assert_eq!(row.sender, "@mod:example.org");
}

#[test]
fn hit_names_earlier_room_only() {
    let hit = |room_id: &str| SearchHit {
        room_id: room_id.to_owned(),
        thread_root: Some("$root".to_owned()),
        ..SearchHit::default()
    };
    let own = Found::of_hit(hit("!new:example.org"), "!new:example.org");
    assert_eq!(own.earlier_room, None);
    assert_eq!(own.note(false).as_deref(), Some("in a thread"));
    let old = Found::of_hit(hit("!old:example.org"), "!new:example.org");
    assert_eq!(old.earlier_room.as_deref(), Some("!old:example.org"));
    assert_eq!(old.note(true).as_deref(), Some("in the earlier room"));
}
