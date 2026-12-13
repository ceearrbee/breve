use std::sync::Arc;

use crate::support::test_users::{ALICE, BOB};
use matrix_sdk::ruma::{event_id, room_id, EventId};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_test::{async_test, JoinedRoomBuilder};
use matrix_sdk_ui::timeline::{RoomExt, Timeline, TimelineItem};

use super::{ItemKind, TimelineItemObject};

async fn poll_timeline(
    server: &MatrixMockServer,
    poll_id: &EventId,
) -> (matrix_sdk::Client, Timeline) {
    let room_id = room_id!("!test:localhost");
    let client = server.client_builder().build().await;
    server.mock_room_state_encryption().plain().mount().await;
    let timeline = server
        .sync_joined_room(&client, room_id)
        .await
        .timeline_builder()
        .event_filter(crate::matrix::timeline::timeline_event_filter)
        .build()
        .await
        .unwrap();
    let _ = timeline.subscribe().await;
    let start = EventFactory::new()
        .poll_start("Lunch?", "Lunch?", vec!["Yes", "No"])
        .sender(*ALICE)
        .event_id(poll_id);
    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id).add_timeline_event(start),
        )
        .await;
    (client, timeline)
}

fn poll_index(items: &[Arc<TimelineItem>]) -> usize {
    items
        .iter()
        .position(|item| TimelineItemObject::new(item).kind() == ItemKind::Poll)
        .expect("a poll item")
}

#[async_test]
async fn test_live_vote_is_content_change() {
    let poll_id = event_id!("$poll:localhost");
    let server = MatrixMockServer::new().await;
    let (client, timeline) = poll_timeline(&server, poll_id).await;
    let items: Vec<_> = timeline.items().await.into_iter().collect();
    let poll = TimelineItemObject::new(&items[poll_index(&items)]);
    let revision = poll.revision();

    // A vote at time 0 doesn't count and a new factory starts at 0. Set the time.
    let vote = EventFactory::new()
        .server_ts(1)
        .poll_response(vec!["0"], poll_id)
        .sender(*BOB);
    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id!("!test:localhost")).add_timeline_event(vote),
        )
        .await;
    let items: Vec<_> = timeline.items().await.into_iter().collect();
    let mask = poll.update(&items[poll_index(&items)]);

    assert!(mask.content(), "vote re-renders");
    assert_ne!(poll.revision(), revision);
    let data = poll.poll().expect("poll data");
    assert_eq!(data.answers[0].voters, [BOB.to_string()]);
}

#[async_test]
async fn test_live_end_is_content_change() {
    let poll_id = event_id!("$poll-end:localhost");
    let server = MatrixMockServer::new().await;
    let (client, timeline) = poll_timeline(&server, poll_id).await;
    let items: Vec<_> = timeline.items().await.into_iter().collect();
    let poll = TimelineItemObject::new(&items[poll_index(&items)]);

    let end = EventFactory::new()
        .poll_end("The poll has ended.", poll_id)
        .sender(*ALICE);
    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id!("!test:localhost")).add_timeline_event(end),
        )
        .await;
    let items: Vec<_> = timeline.items().await.into_iter().collect();
    let mask = poll.update(&items[poll_index(&items)]);

    assert!(mask.content(), "end re-renders");
    assert!(poll.poll().expect("poll data").ended);
}

// A stable event of `kind`, in the form a client that sends `m.poll.*` writes it.
fn stable(
    kind: &str,
    id: &str,
    sender: &str,
    ts: u64,
    content: &serde_json::Value,
) -> matrix_sdk::ruma::serde::Raw<matrix_sdk::ruma::events::AnySyncTimelineEvent> {
    let event = serde_json::json!({
        "type": kind,
        "event_id": id,
        "sender": sender,
        "origin_server_ts": ts,
        "content": content,
    });
    matrix_sdk::ruma::serde::Raw::new(&event)
        .unwrap()
        .cast_unchecked()
}

fn reference(poll: &str) -> serde_json::Value {
    serde_json::json!({ "rel_type": "m.reference", "event_id": poll })
}

#[async_test]
async fn test_stable_poll_tallies_votes() {
    use gtk::prelude::*;
    let text = |body: &str| serde_json::json!([{ "body": body }]);
    let poll = "$stable:localhost";
    let start = stable(
        "m.poll.start",
        poll,
        ALICE.as_str(),
        100,
        &serde_json::json!({
            "m.text": text("Lunch?"),
            "m.poll": {
                "question": { "m.text": text("Lunch?") },
                "answers": [
                    { "m.id": "yes", "m.text": text("Yes") },
                    { "m.id": "no", "m.text": text("No") }
                ]
            }
        }),
    );
    let first = stable(
        "m.poll.response",
        "$v1:localhost",
        BOB.as_str(),
        200,
        &serde_json::json!({ "m.selections": ["yes"], "m.relates_to": reference(poll) }),
    );
    let changed = stable(
        "m.poll.response",
        "$v2:localhost",
        BOB.as_str(),
        250,
        &serde_json::json!({ "m.selections": ["no"], "m.relates_to": reference(poll) }),
    );
    let end = stable(
        "m.poll.end",
        "$end:localhost",
        ALICE.as_str(),
        300,
        &serde_json::json!({ "m.text": text("Ended"), "m.relates_to": reference(poll) }),
    );
    let late = stable(
        "m.poll.response",
        "$v3:localhost",
        ALICE.as_str(),
        400,
        &serde_json::json!({ "m.selections": ["yes"], "m.relates_to": reference(poll) }),
    );
    let items = Box::pin(super::sdk::timeline_items_in(false, |b| {
        b.add_timeline_event(start)
            .add_timeline_event(first)
            .add_timeline_event(changed)
            .add_timeline_event(end)
            .add_timeline_event(late)
    }))
    .await;
    let log = super::TimelineLog::new();
    log.apply(vec![matrix_sdk_ui::eyeball_im::VectorDiff::Reset {
        values: items.into(),
    }]);
    let objects: Vec<TimelineItemObject> = (0..log.len())
        .filter_map(|i| log.model().item(i).and_downcast::<TimelineItemObject>())
        .collect();
    assert!(
        objects.iter().all(|o| o.kind() != ItemKind::Technical),
        "stable poll not technical"
    );
    let poll = objects
        .iter()
        .find(|o| o.kind() == ItemKind::Poll)
        .expect("the stable start is a poll");
    assert_eq!(poll.body(), "Lunch?");
    let data = poll.poll().expect("poll data");
    assert!(data.ended);
    assert!(data.answers[0].voters.is_empty(), "stale votes dropped");
    assert_eq!(data.answers[1].voters, [BOB.to_string()]);
    let hidden = objects
        .iter()
        .filter(|o| o.kind() == ItemKind::Other && o.poll_relation().is_some())
        .count();
    assert_eq!(hidden, 4, "votes and end hidden");
}

#[async_test]
async fn test_stable_vote_on_unstable_counts() {
    use gtk::prelude::*;
    let poll_id = event_id!("$mixed:localhost");
    let start = EventFactory::new()
        .poll_start("Lunch?", "Lunch?", vec!["Yes", "No"])
        .sender(*ALICE)
        .event_id(poll_id);
    let unstable = EventFactory::new()
        .server_ts(1)
        .poll_response(vec!["0"], poll_id)
        .sender(*BOB);
    let stable_vote = stable(
        "m.poll.response",
        "$sv:localhost",
        BOB.as_str(),
        u64::from(u32::MAX),
        &serde_json::json!({ "m.selections": ["1"], "m.relates_to": reference(poll_id.as_str()) }),
    );
    let items = Box::pin(super::sdk::timeline_items_in(false, |b| {
        b.add_timeline_event(start)
            .add_timeline_event(unstable)
            .add_timeline_event(stable_vote)
    }))
    .await;
    let log = super::TimelineLog::new();
    log.apply(vec![matrix_sdk_ui::eyeball_im::VectorDiff::Reset {
        values: items.into(),
    }]);
    let poll = (0..log.len())
        .filter_map(|i| log.model().item(i).and_downcast::<TimelineItemObject>())
        .find(|o| o.kind() == ItemKind::Poll)
        .expect("a poll");
    let data = poll.poll().expect("poll data");
    assert!(data.answers[0].voters.is_empty(), "SDK vote replaced");
    assert_eq!(data.answers[1].voters, [BOB.to_string()]);
}

fn stable_start(
    poll: &str,
    max: u64,
) -> matrix_sdk::ruma::serde::Raw<matrix_sdk::ruma::events::AnySyncTimelineEvent> {
    let text = |body: &str| serde_json::json!([{ "body": body }]);
    stable(
        "m.poll.start",
        poll,
        ALICE.as_str(),
        100,
        &serde_json::json!({
            "m.text": text("Lunch?"),
            "m.poll": {
                "question": { "m.text": text("Lunch?") },
                "max_selections": max,
                "answers": [
                    { "m.id": "yes", "m.text": text("Yes") },
                    { "m.id": "no", "m.text": text("No") }
                ]
            }
        }),
    )
}

fn poll_of(items: Vec<Arc<TimelineItem>>) -> crate::models::PollData {
    use gtk::prelude::*;
    let log = super::TimelineLog::new();
    log.apply(vec![matrix_sdk_ui::eyeball_im::VectorDiff::Reset {
        values: items.into(),
    }]);
    (0..log.len())
        .filter_map(|i| log.model().item(i).and_downcast::<TimelineItemObject>())
        .find(|o| o.kind() == ItemKind::Poll)
        .and_then(|o| o.poll())
        .expect("a poll")
}

#[async_test]
async fn test_own_stable_vote_end_count() {
    let poll = "$own:localhost";
    let poll_id = matrix_sdk::ruma::OwnedEventId::try_from(poll).unwrap();
    let event = |kind: &str, id: &str, ts: u64, content| {
        stable(
            kind,
            id,
            ALICE.as_str(),
            ts,
            &serde_json::to_value(content).unwrap(),
        )
    };
    let vote = event(
        "m.poll.response",
        "$v:localhost",
        200,
        crate::matrix::timeline::poll_response_content(
            poll_id.clone(),
            vec!["yes".to_owned(), "no".to_owned()],
            true,
        ),
    );
    let end = event(
        "m.poll.end",
        "$e:localhost",
        300,
        crate::matrix::timeline::poll_end_content(poll_id, true),
    );
    let items = Box::pin(super::sdk::timeline_items_in(false, |b| {
        b.add_timeline_event(stable_start(poll, 2))
            .add_timeline_event(vote)
            .add_timeline_event(end)
    }))
    .await;
    let data = poll_of(items);
    assert!(data.stable);
    assert!(data.ended, "creator's end");
    assert_eq!(data.answers[0].voters, [ALICE.to_string()]);
    assert_eq!(
        data.answers[1].voters,
        [ALICE.to_string()],
        "a second answer"
    );
}

// matrix-sdk-ui 0.19.1 keeps an unstable vote as an aggregation on its target and doesn't
// treat a stable start as a poll. No row holds the vote. This test fails once the SDK
// changes that, and the tally can then read the vote.
#[async_test]
async fn test_unstable_vote_not_in_log() {
    use gtk::prelude::*;
    let poll = "$mixed-stable:localhost";
    let poll_id = matrix_sdk::ruma::OwnedEventId::try_from(poll).unwrap();
    let vote = EventFactory::new()
        .server_ts(200)
        .poll_response(vec!["yes"], &poll_id)
        .sender(*BOB);
    let end = EventFactory::new()
        .server_ts(300)
        .poll_end("Ended", &poll_id)
        .sender(*ALICE);
    let items = Box::pin(super::sdk::timeline_items_in(false, |b| {
        b.add_timeline_event(stable_start(poll, 1))
            .add_timeline_event(vote)
            .add_timeline_event(end)
    }))
    .await;
    let log = super::TimelineLog::new();
    log.apply(vec![matrix_sdk_ui::eyeball_im::VectorDiff::Reset {
        values: items.into(),
    }]);
    let rows: Vec<TimelineItemObject> = (0..log.len())
        .filter_map(|i| log.model().item(i).and_downcast::<TimelineItemObject>())
        .collect();
    assert_eq!(
        rows.iter()
            .filter(|o| o.event_id().starts_with('$'))
            .count(),
        1,
        "only the start row"
    );
    let data = rows
        .iter()
        .find(|o| o.kind() == ItemKind::Poll)
        .and_then(TimelineItemObject::poll)
        .expect("a poll");
    assert!(!data.ended);
    assert!(data.answers.iter().all(|a| a.voters.is_empty()));
}

// The next batch seeds from the message above it.
#[async_test]
async fn test_hidden_vote_keeps_run_whole() {
    use gtk::prelude::*;
    use matrix_sdk_ui::eyeball_im::VectorDiff;
    let vote = stable(
        "m.poll.response",
        "$vote:localhost",
        BOB.as_str(),
        110,
        &serde_json::json!({ "m.selections": ["yes"], "m.relates_to": reference("$p:localhost") }),
    );
    let items = Box::pin(super::sdk::timeline_items_in(false, |b| {
        b.add_timeline_event(
            EventFactory::new()
                .text_msg("one")
                .sender(*BOB)
                .server_ts(100),
        )
        .add_timeline_event(vote)
        .add_timeline_event(
            EventFactory::new()
                .text_msg("two")
                .sender(*BOB)
                .server_ts(120),
        )
    }))
    .await;
    let mut items: Vec<_> = items.into_iter().collect();
    let last = items.pop().expect("the second message");
    let log = super::TimelineLog::new();
    log.apply(vec![VectorDiff::Reset {
        values: items.into(),
    }]);
    let tail = log.len() - 1;
    let hidden = log
        .model()
        .item(tail)
        .and_downcast::<TimelineItemObject>()
        .expect("a row");
    assert_eq!(hidden.kind(), ItemKind::Other, "vote is last");
    log.apply(vec![VectorDiff::PushBack { value: last }]);
    let two = log
        .model()
        .item(log.len() - 1)
        .and_downcast::<TimelineItemObject>()
        .expect("a row");
    assert_eq!(two.body(), "two");
    assert!(two.grouped(), "Bob's run continues past the hidden vote");
}

// Element's unstable vote and end, as `/relations` returns them, count on a stable poll.
#[async_test]
async fn test_fetched_unstable_relations_count() {
    let poll = "$fetched:localhost";
    let poll_id = matrix_sdk::ruma::OwnedEventId::try_from(poll).unwrap();
    let items = Box::pin(super::sdk::timeline_items_in(false, |b| {
        b.add_timeline_event(stable_start(poll, 1))
    }))
    .await;
    let log = super::TimelineLog::new();
    log.apply(vec![matrix_sdk_ui::eyeball_im::VectorDiff::Reset {
        values: items.into(),
    }]);
    assert_eq!(log.take_polls_to_fetch(), [poll]);
    assert!(log.take_polls_to_fetch().is_empty(), "once per open");

    let fetched = |raw, may_redact| crate::matrix::FetchedRelation {
        raw,
        encrypted: false,
        may_redact,
    };
    let vote = EventFactory::new()
        .server_ts(200)
        .poll_response(vec!["yes"], &poll_id)
        .sender(*BOB)
        .into_raw_sync();
    let member_end = EventFactory::new()
        .server_ts(250)
        .poll_end("Ended", &poll_id)
        .sender(*BOB)
        .into_raw_sync();
    log.add_fetched_relations(
        poll,
        &[
            fetched(vote.clone(), false),
            fetched(member_end.clone(), false),
        ],
    );
    let data = poll_of_log(&log);
    assert_eq!(data.answers[0].voters, [BOB.to_string()]);
    assert!(!data.ended, "member can't end");

    log.add_fetched_relations(
        poll,
        &[fetched(vote.clone(), false), fetched(member_end, true)],
    );
    assert!(poll_of_log(&log).ended, "a moderator's end counts");

    let creator_end = EventFactory::new()
        .server_ts(300)
        .poll_end("Ended", &poll_id)
        .sender(*ALICE)
        .into_raw_sync();
    log.add_fetched_relations(poll, &[fetched(vote, false), fetched(creator_end, false)]);
    assert!(poll_of_log(&log).ended, "the creator's end counts");

    // A new end row, like a moderator's stable end, makes the timeline request the poll again.
    let end_row = stable(
        "m.poll.end",
        "$mod-end:localhost",
        BOB.as_str(),
        400,
        &serde_json::json!({ "m.text": [{ "body": "Ended" }], "m.relates_to": reference(poll) }),
    );
    let end_items = Box::pin(super::sdk::timeline_items_in(false, |b| {
        b.add_timeline_event(end_row)
    }))
    .await;
    let end_item = end_items
        .into_iter()
        .find(|item| item.as_event().is_some())
        .expect("the end row");
    log.apply(vec![matrix_sdk_ui::eyeball_im::VectorDiff::PushBack {
        value: end_item,
    }]);
    assert_eq!(log.take_polls_to_fetch(), [poll]);

    log.clear();
    assert!(
        log.take_polls_to_fetch().is_empty(),
        "empty log fetches nothing"
    );
}

fn poll_of_log(log: &super::TimelineLog) -> crate::models::PollData {
    use gtk::prelude::*;
    (0..log.len())
        .filter_map(|i| log.model().item(i).and_downcast::<TimelineItemObject>())
        .find(|o| o.kind() == ItemKind::Poll)
        .and_then(|o| o.poll())
        .expect("a poll")
}
