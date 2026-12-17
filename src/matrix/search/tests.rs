use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation as Content;
use matrix_sdk::ruma::events::AnyTimelineEvent;
use matrix_sdk::ruma::{event_id, room_id, user_id};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_test::{async_test, JoinedRoomBuilder};

use super::{
    collapse_edit_hits, hit_of, merge_hits, search_device, HitTarget, SearchHit, SearchOrder,
};
use matrix_sdk::ruma::EventId;

fn found(
    builder: matrix_sdk_test::event_factory::EventBuilder<
        matrix_sdk::ruma::events::room::message::RoomMessageEventContent,
    >,
    at: usize,
) -> (SearchHit, Option<String>) {
    let event: AnyTimelineEvent = builder.into_raw_timeline().deserialize().expect("an event");
    hit_of(event, None, at).expect("a hit")
}

#[test]
fn hit_sender_name_strips_hidden() {
    let event = || -> AnyTimelineEvent {
        matrix_sdk_test::event_factory::EventFactory::new()
            .room(matrix_sdk::ruma::room_id!("!r:localhost"))
            .sender(matrix_sdk::ruma::user_id!("@carol:localhost"))
            .text_msg("hello")
            .into_raw_timeline()
            .deserialize()
            .expect("an event")
    };
    let named = |name: &str| hit_of(event(), Some(name), 0).expect("a hit").0;
    assert_eq!(
        named("Ali\u{200B}ce\u{202E}").sender_name.as_deref(),
        Some("Alice")
    );
    assert_eq!(named("\u{200B}\u{202E}").sender_name, None);
    assert_eq!(named("  ").sender_name, None);
}

#[test]
fn edit_hit_reads_new_content() {
    let f = EventFactory::new()
        .room(room_id!("!r:localhost"))
        .sender(user_id!("@alice:localhost"));
    let (plain, edited) = found(f.text_msg("old words").event_id(event_id!("$first")), 0);
    assert!(edited.is_none());
    assert_eq!(
        (plain.event_id.as_str(), plain.body.as_str()),
        ("$first", "old words")
    );

    let (edit, edited) = found(
        f.text_msg("* new words")
            .edit(event_id!("$first"), Content::text_plain("new words"))
            .event_id(event_id!("$fix"))
            .server_ts(200u64),
        1,
    );
    assert_eq!(edited.as_deref(), Some("$fix"));
    assert_eq!(edit.event_id, "$first");
    assert_eq!(edit.edited_ms, Some(200));
    assert_eq!(plain.edited_ms, None);
    assert_eq!(edit.body, "new words");
    assert!(!edit.action);
    assert!(edit.lone_edit);
    assert!(!plain.lone_edit);

    let (action, _) = found(
        f.emote("* bows")
            .edit(event_id!("$second"), Content::emote_plain("bows")),
        2,
    );
    assert_eq!((action.body.as_str(), action.action), ("bows", true));
}

// An edit that arrives first leaves the thread root to the message that follows.
#[test]
fn thread_reply_hit_names_root() {
    let f = EventFactory::new()
        .room(room_id!("!r:localhost"))
        .sender(user_id!("@alice:localhost"));
    let reply = |words: &str| {
        f.text_msg(words)
            .in_thread(event_id!("$root"), event_id!("$root"))
            .event_id(event_id!("$reply"))
    };
    let (hit, _) = found(reply("in the thread"), 0);
    assert_eq!(hit.thread_root.as_deref(), Some("$root"));
    let (plain, _) = found(f.text_msg("in the room"), 1);
    assert_eq!(plain.thread_root, None);

    let hits = collapse_edit_hits(vec![
        found(
            f.text_msg("* edited")
                .edit(event_id!("$reply"), Content::text_plain("edited")),
            0,
        ),
        found(reply("in the thread"), 1),
    ]);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].body, "edited");
    assert_eq!(hits[0].thread_root.as_deref(), Some("$root"));
}

#[test]
fn message_and_edit_one_hit() {
    let f = EventFactory::new()
        .room(room_id!("!r:localhost"))
        .sender(user_id!("@alice:localhost"));
    let edit = |words: &str, id: &EventId, ts: u64| {
        f.text_msg(format!("* {words}"))
            .edit(event_id!("$first"), Content::text_plain(words))
            .event_id(id)
            .server_ts(ts)
    };
    let hits = collapse_edit_hits(vec![
        found(edit("newest", event_id!("$e2"), 300), 0),
        found(f.text_msg("old words").event_id(event_id!("$first")), 1),
        found(edit("middle", event_id!("$e1"), 200), 2),
        found(f.text_msg("other").event_id(event_id!("$other")), 3),
    ]);
    let ids: Vec<&str> = hits.iter().map(|hit| hit.event_id.as_str()).collect();
    assert_eq!(ids, ["$first", "$other"]);
    assert_eq!(hits[0].body, "newest");
    assert_eq!(hits[0].match_order, 0);
    assert!(!hits[0].lone_edit, "message not lone edit");

    let hits = collapse_edit_hits(vec![
        found(f.text_msg("old words").event_id(event_id!("$first")), 0),
        found(edit("newest", event_id!("$e2"), 300), 1),
        found(edit("middle", event_id!("$e1"), 200), 2),
    ]);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].body, "newest");
    assert_eq!(hits[0].match_order, 0);
}

#[test]
fn row_shows_newest_edit() {
    let f = EventFactory::new()
        .room(room_id!("!r:localhost"))
        .sender(user_id!("@alice:localhost"));
    let edit = |words: &str, id: &EventId, ts: u64, at: usize| {
        found(
            f.text_msg(format!("* {words}"))
                .edit(event_id!("$first"), Content::text_plain(words))
                .event_id(id)
                .server_ts(ts),
            at,
        )
    };
    let original = |at: usize| {
        found(
            f.text_msg("old words")
                .event_id(event_id!("$first"))
                .server_ts(100u64),
            at,
        )
    };
    for answer in [
        vec![
            edit("older", event_id!("$e1"), 150, 0),
            original(1),
            edit("newest", event_id!("$e3"), 300, 2),
            edit("middle", event_id!("$e2"), 200, 3),
        ],
        vec![
            original(0),
            edit("older", event_id!("$e1"), 150, 1),
            edit("newest", event_id!("$e3"), 300, 2),
        ],
    ] {
        let hits = collapse_edit_hits(answer);
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0].body, "newest");
        assert_eq!(hits[0].timestamp_ms, 100);
        assert_eq!(hits[0].sender, "@alice:localhost");
        assert_eq!(hits[0].match_order, 0);
    }
}

/// The greater event ID is newest (Matrix spec), in either answer order.
#[test]
fn equal_time_edits_tie() {
    let f = EventFactory::new()
        .room(room_id!("!r:localhost"))
        .sender(user_id!("@alice:localhost"));
    let edit = |words: &str, id: &EventId, at: usize| {
        found(
            f.text_msg(format!("* {words}"))
                .edit(event_id!("$first"), Content::text_plain(words))
                .event_id(id)
                .server_ts(200u64),
            at,
        )
    };
    let original = found(f.text_msg("old words").event_id(event_id!("$first")), 2);
    let hits = collapse_edit_hits(vec![
        edit("two", event_id!("$e2"), 0),
        edit("one", event_id!("$e1"), 1),
        original.clone(),
    ]);
    assert_eq!(hits[0].body, "two");
    let hits = collapse_edit_hits(vec![
        edit("one", event_id!("$e1"), 0),
        edit("two", event_id!("$e2"), 1),
        original,
    ]);
    assert_eq!(hits[0].body, "two");
}

#[test]
fn orphan_edits_give_newest() {
    let f = EventFactory::new()
        .room(room_id!("!r:localhost"))
        .sender(user_id!("@bob:localhost"));
    let edit = |words: &str, id: &EventId, ts: u64, at: usize| {
        found(
            f.text_msg(format!("* {words}"))
                .edit(event_id!("$first"), Content::text_plain(words))
                .event_id(id)
                .server_ts(ts),
            at,
        )
    };
    let hits = collapse_edit_hits(vec![
        edit("older", event_id!("$e1"), 150, 0),
        edit("newest", event_id!("$e2"), 300, 1),
    ]);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].body, "newest");
    assert_eq!(hits[0].timestamp_ms, 300);
    assert_eq!(hits[0].match_order, 0);
}

#[test]
fn forged_edit_changes_no_hit() {
    let alice = EventFactory::new()
        .room(room_id!("!r:localhost"))
        .sender(user_id!("@alice:localhost"));
    let bob = EventFactory::new()
        .room(room_id!("!r:localhost"))
        .sender(user_id!("@bob:localhost"));
    let original = |at| {
        found(
            alice.text_msg("old words").event_id(event_id!("$first")),
            at,
        )
    };
    let forged = |at| {
        found(
            bob.text_msg("* forged")
                .edit(event_id!("$first"), Content::text_plain("forged")),
            at,
        )
    };
    for answer in [vec![original(0), forged(1)], vec![forged(0), original(1)]] {
        let hits = collapse_edit_hits(answer);
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!(hits[0].sender, "@alice:localhost");
        assert_eq!(hits[0].body, "old words");
    }
}

#[test]
fn forged_newer_edit_spares_author() {
    let f = |sender: &matrix_sdk::ruma::UserId| {
        EventFactory::new()
            .room(room_id!("!r:localhost"))
            .sender(sender)
    };
    let (alice, bob) = (
        f(user_id!("@alice:localhost")),
        f(user_id!("@bob:localhost")),
    );
    let real = |at| {
        found(
            alice
                .text_msg("* real words")
                .edit(event_id!("$first"), Content::text_plain("real words"))
                .event_id(event_id!("$e1"))
                .server_ts(100u64),
            at,
        )
    };
    let forged = |at| {
        found(
            bob.text_msg("* forged words")
                .edit(event_id!("$first"), Content::text_plain("forged words"))
                .event_id(event_id!("$e2"))
                .server_ts(200u64),
            at,
        )
    };
    for answer in [vec![real(0), forged(1)], vec![forged(0), real(1)]] {
        let hits = collapse_edit_hits(answer);
        assert_eq!(hits.len(), 2, "{hits:?}");
        let alice_hit = hits.iter().find(|hit| hit.sender == "@alice:localhost");
        let alice_hit = alice_hit.expect("the hit of the author stays");
        assert_eq!(alice_hit.body, "real words");
        assert!(hits.iter().all(|hit| hit.event_id == "$first"));
        assert!(hits.iter().any(|hit| hit.body == "forged words"));
    }
}

// Words never appear under another name. The hit names the message it edits.
#[test]
fn lone_edit_stays_hit() {
    let bob = EventFactory::new()
        .room(room_id!("!r:localhost"))
        .sender(user_id!("@bob:localhost"));
    let hits = collapse_edit_hits(vec![found(
        bob.text_msg("* new words")
            .edit(event_id!("$first"), Content::text_plain("new words")),
        0,
    )]);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].sender, "@bob:localhost");
    assert_eq!(hits[0].event_id, "$first");
    assert_eq!(hits[0].body, "new words");
    assert!(hits[0].lone_edit, "lone edit stays");
}

// The event cache stores an edit as its own event, and replaced words match nothing.
#[async_test]
async fn test_device_search_reads_edit_words() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let id = room_id!("!device:localhost");
    let f = EventFactory::new()
        .room(id)
        .sender(user_id!("@alice:localhost"));
    server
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
    // The event cache ingests the sync on its own task.
    let mut hits = Vec::new();
    for _ in 0..200 {
        hits = search_device(&client, "new words", Some(id)).await;
        if !hits.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].event_id, "$first");
    assert_eq!(hits[0].body, "new words");
    assert_eq!(hits[0].timestamp_ms, 100);
    assert_eq!(hits[0].edited_ms, Some(200));
    assert!(!hits[0].lone_edit, "device has message");
    assert!(search_device(&client, "old words", Some(id))
        .await
        .is_empty());
}

#[test]
fn hit_opens_thread_or_message() {
    let mut reply = hit("$a", 1);
    assert_eq!(
        reply.opens(),
        HitTarget::Message {
            room_id: "!r:example.org",
            event_id: "$a"
        }
    );
    reply.thread_root = Some("$root".to_owned());
    assert_eq!(
        reply.opens(),
        HitTarget::Thread {
            room_id: "!r:example.org",
            root: "$root"
        }
    );
}

#[test]
fn message_opens_thread_or_log() {
    assert_eq!(
        HitTarget::of("!r:example.org", "$a", Some("$root")),
        HitTarget::Thread {
            room_id: "!r:example.org",
            root: "$root"
        }
    );
    assert_eq!(
        HitTarget::of("!r:example.org", "$a", None),
        HitTarget::Message {
            room_id: "!r:example.org",
            event_id: "$a"
        }
    );
}

#[test]
fn only_lone_edit_needs_lookup() {
    let hit = |lone_edit: bool, thread_root: Option<&str>| SearchHit {
        lone_edit,
        thread_root: thread_root.map(str::to_owned),
        ..SearchHit::default()
    };
    assert!(hit(true, None).needs_thread_lookup());
    assert!(!hit(true, Some("$root")).needs_thread_lookup());
    assert!(!hit(false, None).needs_thread_lookup());
    assert!(!hit(false, Some("$root")).needs_thread_lookup());
}

#[test]
fn action_hit_reads_as_action() {
    let mut action = hit("$a", 1);
    action.body = "waves".to_owned();
    action.action = true;
    assert_eq!(action.line("Alice"), "* Alice waves");
    action.action = false;
    assert_eq!(action.line("Alice"), "waves");
}

fn hit(event_id: &str, timestamp_ms: u64) -> SearchHit {
    SearchHit {
        room_id: "!r:example.org".to_owned(),
        event_id: event_id.to_owned(),
        sender: "@carol:example.org".to_owned(),
        body: "words".to_owned(),
        timestamp_ms,
        ..SearchHit::default()
    }
}

#[test]
fn merged_hits_dedupe_newest_first() {
    let merged = merge_hits(
        vec![hit("$a", 10), hit("$b", 30)],
        vec![hit("$b", 30), hit("$c", 20)],
        SearchOrder::Newest,
    );
    let ids: Vec<&str> = merged.iter().map(|hit| hit.event_id.as_str()).collect();
    assert_eq!(ids, ["$b", "$c", "$a"]);
    assert!(merge_hits(Vec::new(), Vec::new(), SearchOrder::Newest).is_empty());
}

#[test]
fn message_hits_join_newest_words() {
    let lone = SearchHit {
        body: "newest".to_owned(),
        timestamp_ms: 300,
        edited_ms: Some(300),
        match_order: 2,
        lone_edit: true,
        ..hit("$a", 300)
    };
    let known = SearchHit {
        body: "middle".to_owned(),
        edited_ms: Some(200),
        thread_root: Some("$root".to_owned()),
        sender_name: Some("Alice".to_owned()),
        match_order: 5,
        ..hit("$a", 100)
    };
    for (first, second) in [(lone.clone(), known.clone()), (known.clone(), lone.clone())] {
        let merged = merge_hits(vec![first], vec![second], SearchOrder::Newest);
        assert_eq!(merged.len(), 1, "{merged:?}");
        let row = &merged[0];
        assert_eq!(row.body, "newest");
        assert_eq!(row.edited_ms, Some(300));
        assert_eq!(row.timestamp_ms, 100);
        assert!(!row.lone_edit);
        assert_eq!(row.thread_root.as_deref(), Some("$root"));
        assert_eq!(row.sender_name.as_deref(), Some("Alice"));
        assert_eq!(row.match_order, 2, "the best place");
    }
    let plain = hit("$b", 100);
    let edited = SearchHit {
        body: "fresh".to_owned(),
        edited_ms: Some(150),
        ..hit("$b", 100)
    };
    let merged = merge_hits(
        vec![edited.clone()],
        vec![plain.clone()],
        SearchOrder::Newest,
    );
    assert_eq!(merged[0].body, "fresh");
    let merged = merge_hits(vec![plain], vec![edited], SearchOrder::Newest);
    assert_eq!(merged[0].body, "fresh");
}

#[test]
fn forged_edit_hidden_beside_real() {
    let forged = SearchHit {
        sender: "@bob:example.org".to_owned(),
        body: "forged".to_owned(),
        edited_ms: Some(900),
        lone_edit: true,
        ..hit("$a", 900)
    };
    let real = hit("$a", 100);
    let real_edited = SearchHit {
        body: "fresh".to_owned(),
        edited_ms: Some(150),
        ..hit("$a", 100)
    };
    for real in [real, real_edited] {
        for (first, second) in [
            (vec![forged.clone()], vec![real.clone()]),
            (vec![real.clone()], vec![forged.clone()]),
        ] {
            let merged = merge_hits(first, second, SearchOrder::Newest);
            assert_eq!(merged.len(), 1, "{merged:?}");
            assert_eq!(merged[0].sender, "@carol:example.org");
            assert_eq!(merged[0].body, real.body);
        }
    }
}

#[test]
fn unfound_edits_stay_per_sender() {
    let lone = |sender: &str, ts: u64| SearchHit {
        sender: sender.to_owned(),
        edited_ms: Some(ts),
        lone_edit: true,
        ..hit("$a", ts)
    };
    let (alice, bob) = (
        lone("@alice:example.org", 100),
        lone("@bob:example.org", 900),
    );
    for (first, second) in [
        (vec![alice.clone()], vec![bob.clone()]),
        (vec![bob.clone()], vec![alice.clone()]),
    ] {
        let merged = merge_hits(first, second, SearchOrder::Newest);
        assert_eq!(merged.len(), 2, "{merged:?}");
    }
}

#[test]
fn later_page_drops_forged_edit() {
    let lone = |sender: &str, ts: u64| SearchHit {
        sender: sender.to_owned(),
        edited_ms: Some(ts),
        lone_edit: true,
        ..hit("$a", ts)
    };
    let page_one = merge_hits(
        vec![lone("@alice:example.org", 100)],
        vec![lone("@bob:example.org", 900)],
        SearchOrder::Newest,
    );
    assert_eq!(page_one.len(), 2);
    let merged = merge_hits(
        page_one,
        vec![SearchHit {
            sender: "@alice:example.org".to_owned(),
            ..hit("$a", 50)
        }],
        SearchOrder::Newest,
    );
    assert_eq!(merged.len(), 1, "{merged:?}");
    assert_eq!(merged[0].sender, "@alice:example.org");
    assert_eq!(merged[0].timestamp_ms, 50);
}

fn ids(hits: &[SearchHit]) -> Vec<&str> {
    hits.iter().map(|hit| hit.event_id.as_str()).collect()
}

#[test]
fn each_order_sorts_hits() {
    let mut hits = vec![
        SearchHit {
            match_order: 1,
            ..hit("$a", 10)
        },
        SearchHit {
            match_order: 0,
            ..hit("$b", 30)
        },
        SearchHit {
            match_order: u32::MAX,
            ..hit("$c", 20)
        },
    ];
    SearchOrder::Oldest.sort(&mut hits, |hit| (hit.match_order, hit.timestamp_ms));
    assert_eq!(ids(&hits), ["$a", "$c", "$b"]);
    SearchOrder::BestMatch.sort(&mut hits, |hit| (hit.match_order, hit.timestamp_ms));
    assert_eq!(ids(&hits), ["$b", "$a", "$c"], "device after homeserver");
    SearchOrder::Newest.sort(&mut hits, |hit| (hit.match_order, hit.timestamp_ms));
    assert_eq!(ids(&hits), ["$b", "$c", "$a"]);
    assert!(SearchOrder::BestMatch.ranked());
    assert!(!SearchOrder::Oldest.ranked());
}

// Edits by the same sender merge whatever their times, and a real edit is never taken for a forged
// one.
#[test]
fn same_sender_edits_merge() {
    let lone = |sender: &str, ts: u64| SearchHit {
        sender: sender.to_owned(),
        edited_ms: Some(ts),
        lone_edit: true,
        ..hit("$a", ts)
    };
    let pages = merge_hits(
        vec![lone("@bob:example.org", 300)],
        vec![lone("@bob:example.org", 400)],
        SearchOrder::Newest,
    );
    assert_eq!(pages.len(), 1);
    assert!(pages[0].lone_edit, "still lone edit");

    let merged = merge_hits(
        pages,
        vec![SearchHit {
            sender: "@alice:example.org".to_owned(),
            ..hit("$a", 50)
        }],
        SearchOrder::Newest,
    );
    assert_eq!(merged.len(), 1, "{merged:?}");
    assert_eq!(merged[0].sender, "@alice:example.org");
}

// A bridge can produce a message and edit with the same timestamp.
#[test]
fn same_time_edit_is_message() {
    let real = hit("$a", 100);
    let real_edit = SearchHit {
        body: "fresh".to_owned(),
        edited_ms: Some(100),
        lone_edit: true,
        ..hit("$a", 100)
    };
    let forged = SearchHit {
        sender: "@bob:example.org".to_owned(),
        edited_ms: Some(900),
        lone_edit: true,
        ..hit("$a", 900)
    };
    let merged = merge_hits(
        merge_hits(vec![real], vec![real_edit], SearchOrder::Newest),
        vec![forged],
        SearchOrder::Newest,
    );
    assert_eq!(merged.len(), 1, "{merged:?}");
    assert_eq!(merged[0].body, "fresh");
}

#[test]
fn reply_fallback_removed_quote_kept() {
    use matrix_sdk::ruma::events::relation::{InReplyTo, Reply};
    use matrix_sdk::ruma::events::room::message::{MessageType, Relation};
    use matrix_sdk::ruma::owned_event_id;
    let text = MessageType::text_plain("> <@erin:example.org> the question\n\nthe answer");
    let reply: Relation<MessageType> = Relation::Reply(Reply::new(InReplyTo::new(
        owned_event_id!("$q:example.org"),
    )));
    assert_eq!(
        super::body_without_fallback(&text, Some(&reply)),
        "the answer"
    );
    assert_eq!(
        super::body_without_fallback::<MessageType>(&text, None),
        "> <@erin:example.org> the question\n\nthe answer"
    );
}

#[test]
fn merge_joins_each_message_once() {
    let hit = |event: &str, sender: &str| super::SearchHit {
        event_id: event.to_owned(),
        sender: sender.to_owned(),
        ..super::SearchHit::default()
    };
    let first: Vec<_> = (0..500)
        .map(|n| hit(&format!("$e{n}"), "@carol:example.org"))
        .collect();
    let mut second: Vec<_> = (250..750)
        .map(|n| hit(&format!("$e{n}"), "@carol:example.org"))
        .collect();
    second.push(hit("$e0", "@dave:example.org"));
    let merged = super::merge_hits(first, second, super::SearchOrder::default());
    assert_eq!(merged.len(), 751);
}

// A repeated token must end the list, or More Results would loop forever.
#[async_test]
async fn test_returned_search_token_ends_list() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    Mock::given(method("POST"))
        .and(path("/_matrix/client/v3/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "search_categories": {
                "room_events": { "results": [], "count": 0, "next_batch": "t1" }
            }
        })))
        .mount(server.server())
        .await;
    let first = super::search_messages(&client, "word", &[], None, SearchOrder::Newest)
        .await
        .expect("a page");
    assert_eq!(first.next_batch.as_deref(), Some("t1"));
    let again = super::search_messages(
        &client,
        "word",
        &[],
        Some("t1".to_owned()),
        SearchOrder::Newest,
    )
    .await
    .expect("a page");
    assert_eq!(again.next_batch, None);
}

// Synapse searches each predecessor that a create event names, so a hit can come from a room that
// nobody asked for.
#[async_test]
async fn test_search_keeps_asked_rooms() {
    use matrix_sdk::ruma::{owned_room_id, RoomId};
    use wiremock::matchers::{body_partial_json, method, path};
    use wiremock::{Mock, ResponseTemplate};
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let result = |room: &RoomId, id: &EventId| {
        let event = EventFactory::new()
            .room(room)
            .sender(user_id!("@alice:localhost"))
            .text_msg("word")
            .event_id(id)
            .into_raw_timeline();
        serde_json::json!({ "rank": 1.0, "result": event })
    };
    let (new, old) = (room_id!("!new:localhost"), room_id!("!old:localhost"));
    let forged = room_id!("!forged:localhost");
    Mock::given(method("POST"))
        .and(path("/_matrix/client/v3/search"))
        .and(body_partial_json(serde_json::json!({
            "search_categories": { "room_events": {
                "filter": { "rooms": ["!new:localhost", "!old:localhost"] }
            } }
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "search_categories": { "room_events": {
                "results": [
                    result(new, event_id!("$new")),
                    result(forged, event_id!("$forged")),
                    result(old, event_id!("$old")),
                ],
                "next_batch": "t1"
            } }
        })))
        .expect(2)
        .mount(server.server())
        .await;
    let rooms = [
        owned_room_id!("!new:localhost"),
        owned_room_id!("!old:localhost"),
    ];
    for from in [None, Some("t0".to_owned())] {
        let page = super::search_messages(&client, "word", &rooms, from, SearchOrder::Newest)
            .await
            .expect("a page");
        let found: Vec<_> = page
            .hits
            .iter()
            .map(|hit| (hit.room_id.as_str(), hit.event_id.as_str()))
            .collect();
        assert_eq!(
            found,
            [("!new:localhost", "$new"), ("!old:localhost", "$old")]
        );
        assert_eq!(page.next_batch.as_deref(), Some("t1"), "both rooms page on");
    }
}
