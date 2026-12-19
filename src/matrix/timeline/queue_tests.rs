//! Sends kept across a restart, refused edits, and a queue paused after its view closed.

use std::time::Duration;

use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
use matrix_sdk::ruma::{owned_event_id, room_id};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::async_test;
use matrix_sdk_ui::timeline::{EventSendState, RoomExt, TimelineEventItemId};
use matrix_sdk_ui::Timeline;
use serde_json::json;
use wiremock::ResponseTemplate;

use super::io_tests::{joined, sends, wait_for, went};
use super::send::{discard_send, retry_send};
use super::watch_send_errors;

#[async_test]
async fn test_queued_send_resumes_after_restart() {
    let server = MatrixMockServer::new().await;
    let dir = tempfile::tempdir().expect("a store directory");
    let store = |builder: matrix_sdk::ClientBuilder| builder.sqlite_store(dir.path(), None);
    let client = server.client_builder().on_builder(store).build().await;
    server.mock_room_state_encryption().plain().mount().await;
    let room = server
        .sync_joined_room(&client, room_id!("!send:localhost"))
        .await;
    room.send_queue().set_enabled(false);
    room.send_queue()
        .send(RoomMessageEventContent::text_plain("queued").into())
        .await
        .expect("the echo");
    drop(room);
    drop(client);
    server
        .mock_room_send()
        .ok(owned_event_id!("$queued"))
        .mount()
        .await;

    let client = server.client_builder().on_builder(store).build().await;
    assert!(!went(&server, 10).await);
    super::resume_sending(client.clone()).await;

    assert!(went(&server, 50).await);
}

async fn refused_edit(server: &MatrixMockServer, timeline: &Timeline) -> TimelineEventItemId {
    use matrix_sdk::room::edit::EditedContent;
    use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation;
    server
        .mock_room_send()
        .ok(owned_event_id!("$first"))
        .up_to_n_times(1)
        .mount()
        .await;
    server
        .mock_room_send()
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "errcode": "M_FORBIDDEN",
            "error": "no",
        })))
        .up_to_n_times(1)
        .mount()
        .await;
    timeline
        .send(RoomMessageEventContent::text_plain("first").into())
        .await
        .expect("the echo");
    let echo = wait_for(timeline, |state| {
        matches!(state, EventSendState::Sent { .. })
    })
    .await
    .expect("a sent echo");
    let id = echo.identifier();
    let own = timeline.room().own_user_id().to_owned();
    let first = matrix_sdk_test::event_factory::EventFactory::new()
        .room(timeline.room().room_id())
        .text_msg("first")
        .sender(&own)
        .event_id(matrix_sdk::ruma::event_id!("$first"));
    server.mock_room_event().ok(first.into()).mount().await;
    timeline
        .edit(
            &id,
            EditedContent::RoomMessage(RoomMessageEventContentWithoutRelation::text_plain(
                "second",
            )),
        )
        .await
        .expect("the edit");
    for _ in 0..100 {
        if sends(server).await >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    id
}

#[async_test]
async fn test_retry_sends_refused_edit() {
    let server = MatrixMockServer::new().await;
    let room = joined(&server).await;
    let timeline = room.timeline().await.expect("a timeline");
    let id = refused_edit(&server, &timeline).await;
    server
        .mock_room_send()
        .ok(owned_event_id!("$second"))
        .mount()
        .await;

    retry_send(&timeline, &id).await.expect("the retry");

    for _ in 0..100 {
        if sends(&server).await >= 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(sends(&server).await, 3);
}

#[async_test]
async fn test_discarded_edit_keeps_message() {
    let server = MatrixMockServer::new().await;
    let room = joined(&server).await;
    let timeline = room.timeline().await.expect("a timeline");
    let id = refused_edit(&server, &timeline).await;

    discard_send(&timeline, &id).await.expect("the discard");
    discard_send(&timeline, &id).await.expect("a second click");

    tokio::time::sleep(Duration::from_millis(300)).await;
    let redactions = server
        .server()
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|request| request.url.path().contains("/redact/"))
        .count();
    assert_eq!(redactions, 0);
}

#[async_test]
async fn test_failed_reply_gives_text_back() {
    use super::command::{handle_command, ReplyBody};
    use super::{TimelineCommand, TimelineStatus};

    let server = MatrixMockServer::new().await;
    let room = joined(&server).await;
    let timeline = room.timeline().await.expect("a timeline");
    let (status_tx, mut status_rx) = tokio::sync::mpsc::unbounded_channel();
    let command = TimelineCommand::Reply(
        owned_event_id!("$gone:localhost"),
        ReplyBody::Markdown("hello".to_owned()),
        false,
    );

    handle_command(&timeline, command, &status_tx, &mut false).await;

    match status_rx.try_recv() {
        Ok(TimelineStatus::ActionFailed { unsent, .. }) => {
            assert_eq!(unsent.as_deref(), Some("hello"));
        }
        other => panic!("{other:?}"),
    }
}

#[async_test]
async fn test_paused_queue_resumes_after_close() {
    let server = MatrixMockServer::new().await;
    let room = joined(&server).await;
    server
        .mock_room_send()
        .error500()
        .up_to_n_times(4)
        .mount()
        .await;
    server
        .mock_room_send()
        .ok(owned_event_id!("$late"))
        .mount()
        .await;
    let mut errors = watch_send_errors(room.clone()).await;
    room.send_queue()
        .send(RoomMessageEventContent::text_plain("late").into())
        .await
        .expect("the echo");
    let flag = tokio::time::timeout(Duration::from_secs(4), errors.recv()).await;
    assert_eq!(flag.ok().flatten(), Some(true));

    drop(errors);

    for _ in 0..60 {
        if sends(&server).await > 4 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(sends(&server).await, 5);
}
