//! Issue #3: your own message arrives twice with one event ID. One row must show. The first copy
//! has `unsigned.transaction_id`. The second has no `unsigned` and another `origin_server_ts`.

use std::time::Duration;

use futures_util::StreamExt;
use gtk::prelude::*;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
use matrix_sdk::ruma::{event_id, room_id, user_id, EventId};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_test::{async_test, JoinedRoomBuilder};
use matrix_sdk_ui::timeline::RoomExt;

use super::{TimelineItemObject, TimelineLog};

pub(super) const OWN: &str = "@example:localhost";

// Counts the rows with `id` in the SDK timeline and in `log`.
async fn copies(
    timeline: &matrix_sdk_ui::Timeline,
    log: &TimelineLog,
    id: &EventId,
) -> (usize, usize) {
    let sdk = timeline
        .items()
        .await
        .iter()
        .filter(|item| item.as_event().and_then(|e| e.event_id()) == Some(id))
        .count();
    let ours = (0..log.len())
        .filter_map(|i| log.model().item(i).and_downcast::<TimelineItemObject>())
        .filter(|obj| obj.event_id() == id.as_str())
        .count();
    (sdk, ours)
}

async fn drain(
    stream: &mut (impl futures_util::Stream<
        Item = Vec<
            matrix_sdk_ui::eyeball_im::VectorDiff<
                std::sync::Arc<matrix_sdk_ui::timeline::TimelineItem>,
            >,
        >,
    > + Unpin),
    log: &TimelineLog,
    ms: u64,
) {
    let until = tokio::time::Instant::now() + Duration::from_millis(ms);
    while let Ok(Some(batch)) = tokio::time::timeout_at(until, stream.next()).await {
        log.apply(batch);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Second {
    Later,
    // Before the send response.
    Race,
    // In a later sync marked `limited`, as after a resync.
    Limited,
    // In a later sync, together with a new message from another user.
    WithOther,
}

fn second_sync(second: Second, room_id: &matrix_sdk::ruma::RoomId) -> JoinedRoomBuilder {
    let room = JoinedRoomBuilder::new(room_id);
    match second {
        Second::Limited => room.set_timeline_limited().set_timeline_prev_batch("gap"),
        Second::WithOther => room.add_timeline_event(
            EventFactory::new()
                .room(room_id)
                .text_msg("hello")
                .sender(user_id!("@other:localhost"))
                .event_id(event_id!("$other")),
        ),
        Second::Later | Second::Race => room,
    }
}

async fn run(second: Second) -> (usize, usize) {
    let race = second == Second::Race;
    let room_id = room_id!("!dup:localhost");
    let id = event_id!("$dup");
    let own = user_id!("@example:localhost");
    assert_eq!(own.as_str(), OWN);
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server.mock_room_state_encryption().plain().mount().await;
    let delay = if race { 1500 } else { 0 };
    server
        .mock_room_send()
        .respond_with(
            wiremock::ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({ "event_id": id }))
                .set_delay(Duration::from_millis(delay)),
        )
        .mount()
        .await;
    let room = server.sync_joined_room(&client, room_id).await;
    client.send_queue().set_enabled(true).await;
    let timeline = room.timeline_builder().build().await.unwrap();
    let (initial, stream) = timeline.subscribe().await;
    futures_util::pin_mut!(stream);
    let log = TimelineLog::new();
    log.apply(vec![matrix_sdk_ui::eyeball_im::VectorDiff::Reset {
        values: initial,
    }]);

    timeline
        .send(RoomMessageEventContent::text_plain("party on dude").into())
        .await
        .unwrap();
    drain(&mut stream, &log, 300).await;
    let txn = timeline
        .items()
        .await
        .iter()
        .find_map(|item| {
            item.as_event()
                .and_then(|e| e.transaction_id().map(ToOwned::to_owned))
        })
        .expect("the local echo");

    let f = EventFactory::new().room(room_id).sender(own);
    let plain = f.text_msg("party on dude").event_id(id).server_ts(205_u64);
    let with_txn = f
        .text_msg("party on dude")
        .event_id(id)
        .server_ts(130_u64)
        .unsigned_transaction_id(&txn);
    if race {
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(room_id).add_timeline_event(plain),
            )
            .await;
        drain(&mut stream, &log, 2500).await;
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(room_id).add_timeline_event(with_txn),
            )
            .await;
    } else {
        drain(&mut stream, &log, 300).await;
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(room_id).add_timeline_event(with_txn),
            )
            .await;
        drain(&mut stream, &log, 300).await;
        server
            .sync_room(
                &client,
                second_sync(second, room_id).add_timeline_event(plain),
            )
            .await;
    }
    drain(&mut stream, &log, 500).await;
    copies(&timeline, &log, id).await
}

#[async_test]
async fn test_later_copy_keeps_one_row() {
    assert_eq!(
        Box::pin(run(Second::Later)).await,
        (1, 1),
        "(SDK rows, log rows)"
    );
}

#[async_test]
async fn test_copy_before_response_merges() {
    assert_eq!(
        Box::pin(run(Second::Race)).await,
        (1, 1),
        "(SDK rows, log rows)"
    );
}

#[async_test]
async fn test_limited_sync_drops_copy() {
    assert_eq!(
        Box::pin(run(Second::Limited)).await,
        (1, 1),
        "(SDK rows, log rows)"
    );
}

#[async_test]
async fn test_copy_beside_other_event_dropped() {
    assert_eq!(
        Box::pin(run(Second::WithOther)).await,
        (1, 1),
        "(SDK rows, log rows)"
    );
}

#[async_test]
async fn test_send_appends_without_dropping_history() {
    let room_id = room_id!("!t2:localhost");
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server.mock_room_state_encryption().plain().mount().await;
    server
        .mock_room_send()
        .ok(event_id!("$sent:localhost"))
        .mount()
        .await;
    let room = server.sync_joined_room(&client, room_id).await;
    let timeline = room.timeline_builder().build().await.unwrap();

    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_timeline_event(
                    EventFactory::new()
                        .text_msg("old one")
                        .sender(*crate::support::test_users::ALICE)
                        .event_id(event_id!("$o1:localhost")),
                )
                .add_timeline_event(
                    EventFactory::new()
                        .text_msg("old two")
                        .sender(*crate::support::test_users::ALICE)
                        .event_id(event_id!("$o2:localhost")),
                ),
        )
        .await;

    let (initial, stream) = timeline.subscribe().await;
    futures_util::pin_mut!(stream);

    // Mirror the app with a fresh log from the initial items and live diffs via the real reducer.
    let log = TimelineLog::new();
    log.apply(vec![matrix_sdk_ui::eyeball_im::VectorDiff::Reset {
        values: initial,
    }]);
    let before = log.len();

    timeline
        .send(RoomMessageEventContent::text_plain("new message").into())
        .await
        .unwrap();

    let first = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("a diff arrives for the send")
        .expect("the stream is open");
    let mut variants: Vec<&str> = first.iter().map(super::sdk::variant).collect();
    log.apply(first);
    while let Ok(Some(batch)) =
        tokio::time::timeout(Duration::from_millis(500), stream.next()).await
    {
        variants.extend(batch.iter().map(super::sdk::variant));
        log.apply(batch);
    }

    let after = log.len();
    assert!(
        after > before,
        "history grows: {before} -> {after}, diffs {variants:?}"
    );
    assert!(
        variants
            .iter()
            .any(|v| matches!(*v, "PushBack" | "Append" | "Insert")),
        "send adds item: {variants:?}"
    );
    assert!(log.row_of("$o1:localhost").is_some() && log.row_of("$o2:localhost").is_some());
}
