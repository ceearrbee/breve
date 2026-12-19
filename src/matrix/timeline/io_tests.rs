//! Send queue, failure watch and back-pagination against a mock homeserver.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
use matrix_sdk::ruma::{owned_event_id, room_id};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk::Room;
use matrix_sdk_test::async_test;
use matrix_sdk_ui::timeline::{EventSendState, EventTimelineItem, RoomExt};
use matrix_sdk_ui::Timeline;
use serde_json::{json, Value};
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, ResponseTemplate};

use super::pagination::paginate_to;
use super::send::{discard_send, is_action_item, retry_send};
use super::watch_send_errors;

pub(super) async fn joined(server: &MatrixMockServer) -> Room {
    let client = server.client_builder().build().await;
    server.mock_room_state_encryption().plain().mount().await;
    let room = server
        .sync_joined_room(&client, room_id!("!send:localhost"))
        .await;
    client.send_queue().set_enabled(true).await;
    room
}

async fn echoes(timeline: &Timeline) -> Vec<EventTimelineItem> {
    timeline
        .items()
        .await
        .iter()
        .filter_map(|item| item.as_event().cloned())
        .filter(EventTimelineItem::is_local_echo)
        .collect()
}

pub(super) async fn wait_for(
    timeline: &Timeline,
    done: impl Fn(&EventSendState) -> bool,
) -> Option<EventTimelineItem> {
    for _ in 0..200 {
        let found = echoes(timeline)
            .await
            .into_iter()
            .find(|echo| echo.send_state().is_some_and(&done));
        if found.is_some() {
            return found;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    None
}

fn failed(state: &EventSendState) -> bool {
    matches!(state, EventSendState::SendingFailed { .. })
}

#[async_test]
async fn test_retry_sends_failed_echo() {
    let server = MatrixMockServer::new().await;
    let room = joined(&server).await;
    // The queue retries a 500 three times by itself before it reports it.
    server
        .mock_room_send()
        .error500()
        .up_to_n_times(3)
        .mount()
        .await;
    server
        .mock_room_send()
        .ok(owned_event_id!("$ok"))
        .mount()
        .await;
    let timeline = room.timeline().await.expect("a timeline");

    timeline
        .send(RoomMessageEventContent::text_plain("again").into())
        .await
        .expect("the echo");
    let echo = wait_for(&timeline, failed).await.expect("a failed echo");
    retry_send(&timeline, &echo.identifier())
        .await
        .expect("the retry starts");

    let sent = wait_for(
        &timeline,
        |state| matches!(state, EventSendState::Sent { event_id } if event_id == "$ok"),
    )
    .await;
    assert!(sent.is_some(), "echo never sent");
}

#[async_test]
async fn test_retry_sends_refused_echo() {
    let server = MatrixMockServer::new().await;
    let room = joined(&server).await;
    server
        .mock_room_send()
        .respond_with(
            wiremock::ResponseTemplate::new(400).set_body_json(serde_json::json!({
                "errcode": "M_FORBIDDEN",
                "error": "no",
            })),
        )
        .up_to_n_times(1)
        .mount()
        .await;
    server
        .mock_room_send()
        .ok(owned_event_id!("$ok"))
        .mount()
        .await;
    let timeline = room.timeline().await.expect("a timeline");

    timeline
        .send(RoomMessageEventContent::text_plain("again").into())
        .await
        .expect("the echo");
    let echo = wait_for(&timeline, |state| {
        matches!(
            state,
            EventSendState::SendingFailed {
                is_recoverable: false,
                ..
            }
        )
    })
    .await
    .expect("a refused echo");
    retry_send(&timeline, &echo.identifier())
        .await
        .expect("the retry starts");

    let sent = wait_for(
        &timeline,
        |state| matches!(state, EventSendState::Sent { event_id } if event_id == "$ok"),
    )
    .await;
    assert!(sent.is_some(), "refused echo unsent");
}

#[async_test]
async fn test_discard_aborts_sends_nothing() {
    let server = MatrixMockServer::new().await;
    let room = joined(&server).await;
    server.mock_room_send().error500().mount().await;
    let timeline = room.timeline().await.expect("a timeline");

    timeline
        .send(RoomMessageEventContent::text_plain("never mind").into())
        .await
        .expect("the echo");
    let echo = wait_for(&timeline, failed).await.expect("a failed echo");
    let tries = sends(&server).await;
    discard_send(&timeline, &echo.identifier())
        .await
        .expect("the abort");

    for _ in 0..100 {
        if echoes(&timeline).await.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(echoes(&timeline).await.is_empty(), "the echo stays");
    // The queue is on again. A request for the discarded echo would show here.
    room.send_queue().set_enabled(true);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(sends(&server).await, tries);
}

#[async_test]
async fn test_action_found_among_timeline_items() {
    let server = MatrixMockServer::new().await;
    let room = joined(&server).await;
    server.mock_room_send().error500().mount().await;
    let timeline = room.timeline().await.expect("a timeline");

    timeline
        .send(RoomMessageEventContent::emote_plain("waves").into())
        .await
        .expect("the echo");
    let echo = wait_for(&timeline, failed).await.expect("a failed echo");

    assert!(is_action_item(&timeline, &echo.identifier()).await);
    let unknown = matrix_sdk_ui::timeline::TimelineEventItemId::TransactionId(
        matrix_sdk::ruma::TransactionId::new(),
    );
    assert!(!is_action_item(&timeline, &unknown).await);
}

#[async_test]
async fn test_text_not_action_to_edit() {
    let server = MatrixMockServer::new().await;
    let room = joined(&server).await;
    server.mock_room_send().error500().mount().await;
    let timeline = room.timeline().await.expect("a timeline");

    timeline
        .send(RoomMessageEventContent::text_plain("hello").into())
        .await
        .expect("the echo");
    let echo = wait_for(&timeline, failed).await.expect("a failed echo");

    assert!(!is_action_item(&timeline, &echo.identifier()).await);
}

pub(super) async fn sends(server: &MatrixMockServer) -> usize {
    server
        .server()
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|request| request.url.path().contains("/send/"))
        .count()
}

#[async_test]
async fn test_send_error_reaches_toast_channel() {
    let server = MatrixMockServer::new().await;
    let room = joined(&server).await;
    server.mock_room_send().error500().mount().await;
    let mut errors = watch_send_errors(room.clone()).await;

    room.send_queue()
        .send(RoomMessageEventContent::text_plain("lost").into())
        .await
        .expect("the echo");

    let flag = tokio::time::timeout(Duration::from_secs(4), errors.recv()).await;
    assert_eq!(flag.ok().flatten(), Some(true), "500 retryable");
}

// Mocks `/messages` with `per_page` events per page for `pages` pages and returns the request
// counter.
async fn history(server: &MatrixMockServer, per_page: usize, pages: usize) -> Arc<AtomicUsize> {
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    Mock::given(method("GET"))
        .and(path_regex(r"/rooms/.*/messages$"))
        .respond_with(move |_: &wiremock::Request| {
            let page = count.fetch_add(1, Ordering::SeqCst);
            let chunk: Vec<Value> = (0..per_page)
                .map(|n| {
                    json!({
                        "type": "m.room.message",
                        "event_id": format!("$p{page}m{n}"),
                        "room_id": "!send:localhost",
                        "sender": "@bob:localhost",
                        "origin_server_ts": 1_000_000 - (page * 100 + n),
                        "content": {"msgtype": "m.text", "body": "old"}
                    })
                })
                .collect();
            let mut body = json!({"start": format!("t{page}"), "chunk": chunk});
            if page + 1 < pages {
                body["end"] = json!(format!("t{}", page + 1));
            }
            ResponseTemplate::new(200).set_body_json(body)
        })
        .mount(server.server())
        .await;
    asked
}

#[async_test]
async fn test_pagination_stops_at_budget() {
    let server = MatrixMockServer::new().await;
    let room = joined(&server).await;
    let asked = history(&server, 20, usize::MAX).await;
    let timeline = room.timeline().await.expect("a timeline");

    let run = paginate_to(&timeline, 10_000, 3).await;

    assert_eq!(run.pages, 3);
    assert!(!run.reached_start);
    assert!(!run.failed);
    assert_eq!(asked.load(Ordering::SeqCst), 3);
}

#[async_test]
async fn test_start_is_reported() {
    let server = MatrixMockServer::new().await;
    let room = joined(&server).await;
    history(&server, 5, 1).await;
    let timeline = room.timeline().await.expect("a timeline");

    let run = paginate_to(&timeline, 10_000, 10).await;

    assert!(run.reached_start);
    assert_eq!(run.pages, 1);
}

#[async_test]
async fn test_met_target_asks_nothing() {
    let server = MatrixMockServer::new().await;
    let room = joined(&server).await;
    let asked = history(&server, 20, usize::MAX).await;
    let timeline = room.timeline().await.expect("a timeline");

    let run = paginate_to(&timeline, 0, 10).await;

    assert_eq!(run.pages, 0);
    assert_eq!(asked.load(Ordering::SeqCst), 0);
}

#[async_test]
async fn test_error_stops_without_stale_cache() {
    let server = MatrixMockServer::new().await;
    let room = joined(&server).await;
    Mock::given(method("GET"))
        .and(path_regex(r"/rooms/.*/messages$"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "errcode": "M_UNKNOWN",
            "error": "boom"
        })))
        .mount(server.server())
        .await;
    let timeline = room.timeline().await.expect("a timeline");

    let run = paginate_to(&timeline, 10_000, 10).await;

    assert_eq!(run.pages, 1);
    assert!(!run.reached_start);
    assert!(!run.stalled_on_cache);
    assert!(run.failed);
}

#[async_test]
async fn test_bad_event_id_fails_view() {
    use super::command::{handle_command, FailedAction};
    use super::{TimelineCommand, TimelineStatus};

    let server = MatrixMockServer::new().await;
    let room = joined(&server).await;
    let timeline = room.timeline().await.expect("a timeline");
    let (status_tx, mut status_rx) = tokio::sync::mpsc::unbounded_channel();

    let commands = [
        (
            TimelineCommand::Pin("not an id".to_owned()),
            FailedAction::Pin,
        ),
        (
            TimelineCommand::Report {
                event_id: "not an id".to_owned(),
                reason: None,
            },
            FailedAction::Report,
        ),
    ];
    for (command, expected) in commands {
        handle_command(&timeline, command, &status_tx, &mut false).await;
        match status_rx.try_recv() {
            Ok(TimelineStatus::ActionFailed { action, .. }) => assert_eq!(action, expected),
            other => panic!("no failure reached the view: {other:?}"),
        }
    }
}

#[async_test]
async fn test_refused_report_fails_with_reason() {
    use super::command::{handle_command, FailedAction};
    use super::{TimelineCommand, TimelineStatus};

    let server = MatrixMockServer::new().await;
    let room = joined(&server).await;
    Mock::given(method("POST"))
        .and(path_regex(r"/report/"))
        .respond_with(
            ResponseTemplate::new(403)
                .set_body_json(json!({ "errcode": "M_FORBIDDEN", "error": "no" })),
        )
        .mount(server.server())
        .await;
    let timeline = room.timeline().await.expect("a timeline");
    let (status_tx, mut status_rx) = tokio::sync::mpsc::unbounded_channel();

    let command = TimelineCommand::Report {
        event_id: "$event:localhost".to_owned(),
        reason: None,
    };
    handle_command(&timeline, command, &status_tx, &mut false).await;

    match status_rx.try_recv() {
        Ok(TimelineStatus::ActionFailed {
            action,
            error,
            reason,
            ..
        }) => {
            assert_eq!(action, FailedAction::Report);
            assert!(error.contains("M_FORBIDDEN"), "{error}");
            assert_eq!(
                reason,
                Some(crate::domain::error_text::Reason::Forbidden),
                "typed error reason"
            );
        }
        other => panic!("no failure reached the view: {other:?}"),
    }
}

// The composer is already empty and no echo shows.
#[async_test]
async fn test_missing_voice_file_reports_failure() {
    use super::command::{handle_command, FailedAction};
    use super::{TimelineCommand, TimelineStatus};

    let server = MatrixMockServer::new().await;
    let room = joined(&server).await;
    let timeline = room.timeline().await.expect("a timeline");
    let (status_tx, mut status_rx) = tokio::sync::mpsc::unbounded_channel();
    let missing = tempfile::tempdir()
        .expect("a temp dir")
        .path()
        .join("gone.ogg");

    let command = TimelineCommand::SendVoice {
        path: missing,
        length: std::time::Duration::from_secs(1),
        waveform: Vec::new(),
        in_reply_to: None,
    };
    handle_command(&timeline, command, &status_tx, &mut false).await;

    match status_rx.try_recv() {
        Ok(TimelineStatus::ActionFailed { action, .. }) => {
            assert_eq!(action, FailedAction::Voice);
        }
        other => panic!("no failure reached the view: {other:?}"),
    }
}

// A failed recording is the only copy of what the user said. It stays.
#[test]
fn test_recording_deleted_once_queued() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let path = dir.path().join("voice.ogg");
    std::fs::write(&path, b"ogg").expect("a recording");

    let failed = Err(super::send::Failure::text(
        "the queue refused it".to_owned(),
    ));
    super::send::settle_recording(&path, &failed);
    assert!(path.exists(), "recording deleted");

    super::send::settle_recording(&path, &Ok(()));
    assert!(!path.exists(), "a sent recording stayed");
    // A file that is already gone is no failure.
    super::send::settle_recording(&path, &Ok(()));
}

#[async_test]
async fn test_unreadable_recording_not_deleted() {
    use super::command::{handle_command, FailedAction};
    use super::{TimelineCommand, TimelineStatus};
    use std::os::unix::fs::PermissionsExt;

    let server = MatrixMockServer::new().await;
    let room = joined(&server).await;
    let timeline = room.timeline().await.expect("a timeline");
    let (status_tx, mut status_rx) = tokio::sync::mpsc::unbounded_channel();
    let dir = tempfile::tempdir().expect("a temp dir");
    let path = dir.path().join("voice.ogg");
    std::fs::write(&path, b"ogg").expect("a recording");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000))
        .expect("an unreadable file");
    if std::fs::read(&path).is_ok() {
        // Root reads every file, so there is no failure to test.
        return;
    }
    let command = TimelineCommand::SendVoice {
        path: path.clone(),
        length: std::time::Duration::from_secs(1),
        waveform: Vec::new(),
        in_reply_to: None,
    };
    handle_command(&timeline, command, &status_tx, &mut false).await;
    let status = status_rx.try_recv().expect("the failure is reported");
    assert!(
        matches!(
            status,
            TimelineStatus::ActionFailed {
                action: FailedAction::Voice,
                ..
            }
        ),
        "{status:?}"
    );
    assert!(path.exists(), "recording deleted");
}

#[async_test]
async fn test_send_that_works_reports_nothing() {
    use super::command::handle_command;
    use super::TimelineCommand;

    let server = MatrixMockServer::new().await;
    let room = joined(&server).await;
    let timeline = room.timeline().await.expect("a timeline");
    let (status_tx, mut status_rx) = tokio::sync::mpsc::unbounded_channel();

    let command = TimelineCommand::Send("hello".to_owned());
    handle_command(&timeline, command, &status_tx, &mut false).await;
    assert!(status_rx.try_recv().is_err());
}

#[async_test]
async fn test_local_echo_has_no_revisions() {
    use matrix_sdk::ruma::TransactionId;
    use matrix_sdk_ui::timeline::TimelineEventItemId;

    let server = MatrixMockServer::new().await;
    let room = joined(&server).await;
    let timeline = room.timeline().await.expect("a timeline");
    let echo = TimelineEventItemId::TransactionId(TransactionId::new());
    assert!(super::command::edit_revisions(&timeline, &echo)
        .await
        .is_empty());
}

#[async_test]
async fn test_edited_message_has_two_revisions() {
    use matrix_sdk::ruma::{event_id, user_id};
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::JoinedRoomBuilder;
    use matrix_sdk_ui::timeline::TimelineEventItemId;

    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server.mock_room_state_encryption().plain().mount().await;
    let id = room_id!("!edit:localhost");
    let f = EventFactory::new()
        .room(id)
        .sender(user_id!("@bob:localhost"));
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(id)
                .add_timeline_event(f.text_msg("old").event_id(event_id!("$first")))
                .add_timeline_event(
                    f.text_msg("* new")
                        .edit(
                            event_id!("$first"),
                            RoomMessageEventContent::text_plain("new").into(),
                        )
                        .event_id(event_id!("$second")),
                ),
        )
        .await;
    let timeline = room.timeline().await.expect("a timeline");

    let first = TimelineEventItemId::EventId(event_id!("$first").to_owned());
    let revisions = super::command::edit_revisions(&timeline, &first).await;
    let bodies: Vec<&str> = revisions.iter().map(|r| r.body.as_str()).collect();
    assert_eq!(bodies, ["old", "new"]);
}

#[async_test]
async fn test_action_revisions_read_as_actions() {
    use matrix_sdk::ruma::{event_id, user_id};
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::JoinedRoomBuilder;
    use matrix_sdk_ui::timeline::TimelineEventItemId;

    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server.mock_room_state_encryption().plain().mount().await;
    let id = room_id!("!edit:localhost");
    let f = EventFactory::new()
        .room(id)
        .sender(user_id!("@bob:localhost"));
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(id)
                .add_timeline_event(f.emote("waves").event_id(event_id!("$first")))
                .add_timeline_event(
                    f.emote("* bows")
                        .edit(
                            event_id!("$first"),
                            RoomMessageEventContent::emote_plain("bows").into(),
                        )
                        .event_id(event_id!("$second")),
                ),
        )
        .await;
    let timeline = room.timeline().await.expect("a timeline");

    let first = TimelineEventItemId::EventId(event_id!("$first").to_owned());
    let revisions = super::command::edit_revisions(&timeline, &first).await;
    let bodies: Vec<&str> = revisions.iter().map(|r| r.body.as_str()).collect();
    // The store holds no member. The sender reads as its user ID.
    assert_eq!(
        bodies,
        ["* @bob:localhost waves", "* @bob:localhost bows"],
        "revisions name sender"
    );
}

#[async_test]
async fn test_refused_receipt_reports_unsent() {
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::JoinedRoomBuilder;

    use super::command::handle_command;
    use super::{TimelineCommand, TimelineStatus};

    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let id = room_id!("!read:localhost");
    let f = EventFactory::new().room(id);
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(id).add_timeline_event(
                f.text_msg("hello")
                    .sender(matrix_sdk::ruma::user_id!("@bob:localhost"))
                    .event_id(owned_event_id!("$hello")),
            ),
        )
        .await;
    Mock::given(method("POST"))
        .and(path_regex(r"/receipt/"))
        .respond_with(
            ResponseTemplate::new(403)
                .set_body_json(json!({ "errcode": "M_FORBIDDEN", "error": "no" })),
        )
        .mount(server.server())
        .await;
    let timeline = room.timeline().await.expect("a timeline");
    let (status_tx, mut status_rx) = tokio::sync::mpsc::unbounded_channel();

    let command = TimelineCommand::SendReadReceipt {
        public: true,
        stamp: 7,
    };
    handle_command(&timeline, command, &status_tx, &mut false).await;

    assert_eq!(
        status_rx.try_recv().ok(),
        Some(TimelineStatus::Receipt {
            stamp: 7,
            sent: false
        })
    );
}

// A homeserver whose upload gives `mxc://localhost/same`, a sqlite store that already holds
// that address, and a joined room. The store directory lives as long as the returned guard.
async fn cached_address_room(server: &MatrixMockServer) -> (Room, tempfile::TempDir) {
    use matrix_sdk::media::store::IgnoreMediaRetentionPolicy;
    use matrix_sdk::media::{MediaFormat, MediaRequestParameters};
    use matrix_sdk::ruma::events::room::MediaSource;
    use matrix_sdk::ruma::mxc_uri;

    let dir = tempfile::tempdir().expect("a store directory");
    let client = server
        .client_builder()
        .on_builder(|builder| builder.sqlite_store(dir.path(), None))
        .build()
        .await;
    server.mock_room_state_encryption().plain().mount().await;
    let room = server
        .sync_joined_room(&client, room_id!("!send:localhost"))
        .await;
    client.send_queue().set_enabled(true).await;
    let address = mxc_uri!("mxc://localhost/same");
    let cached = MediaRequestParameters {
        source: MediaSource::Plain(address.to_owned()),
        format: MediaFormat::File,
    };
    client
        .media_store()
        .lock()
        .await
        .expect("the media store")
        .add_media_content(&cached, b"old".to_vec(), IgnoreMediaRetentionPolicy::No)
        .await
        .expect("a cached copy");
    server
        .mock_authenticated_media_config()
        .ok_default()
        .mount()
        .await;
    server.mock_upload().ok(address).mount().await;
    server
        .mock_room_send()
        .ok(owned_event_id!("$picture"))
        .mount()
        .await;
    (room, dir)
}

async fn send_picture(room: &Room) {
    use matrix_sdk::attachment::AttachmentConfig;
    room.send_queue()
        .send_attachment(
            "same.png",
            mime::IMAGE_PNG,
            b"new picture".to_vec(),
            AttachmentConfig::new(),
        )
        .await
        .expect("the echo");
}

pub(super) async fn went(server: &MatrixMockServer, tenths: u32) -> bool {
    for _ in 0..tenths {
        if sends(server).await > 0 {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

// The SDK's post-upload rename hits the media store's `UNIQUE` index for a cached URI. The watch
// clears it.
#[async_test]
async fn test_picture_sends_in_cached_room() {
    let server = MatrixMockServer::new().await;
    let (room, _dir) = cached_address_room(&server).await;
    let _errors = watch_send_errors(room.clone()).await;

    send_picture(&room).await;
    assert!(went(&server, 100).await, "picture sent");
}

// Same stall after a restart (no watch): the store repair that a retry runs sends it.
#[async_test]
async fn test_stopped_image_sends_after_repair() {
    let server = MatrixMockServer::new().await;
    let (room, _dir) = cached_address_room(&server).await;

    send_picture(&room).await;
    assert!(!went(&server, 20).await, "collision blocks send");
    assert_eq!(super::finish_upload::repair_stored(&room).await, 1);
    room.send_queue().set_enabled(true);
    assert!(went(&server, 50).await, "picture sent");
}

#[async_test]
async fn test_retry_of_discarded_echo_ok() {
    use matrix_sdk::ruma::OwnedTransactionId;
    use matrix_sdk_ui::timeline::TimelineEventItemId;
    let server = MatrixMockServer::new().await;
    let room = joined(&server).await;
    let timeline = room.timeline().await.expect("a timeline");
    let gone = TimelineEventItemId::TransactionId(OwnedTransactionId::from("gone"));

    assert!(retry_send(&timeline, &gone).await.is_ok());
}

async fn ask_fully_read(timeline: &Timeline) -> Option<String> {
    use super::command::handle_command;
    use super::TimelineCommand;

    let (status_tx, _status_rx) = tokio::sync::mpsc::unbounded_channel();
    let (reply, answer) = tokio::sync::oneshot::channel();
    let command = TimelineCommand::FullyRead { reply };
    handle_command(timeline, command, &status_tx, &mut false).await;
    answer.await.expect("an answer")
}

#[async_test]
async fn test_reaction_marker_points_to_message() {
    use matrix_sdk::ruma::{event_id, user_id};
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::JoinedRoomBuilder;

    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server.mock_room_state_encryption().plain().mount().await;
    let id = room_id!("!read:localhost");
    let f = EventFactory::new()
        .room(id)
        .sender(user_id!("@bob:localhost"));
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(id)
                .add_timeline_event(f.text_msg("hi").event_id(event_id!("$msg")))
                .add_timeline_event(
                    f.reaction(event_id!("$msg"), "👍")
                        .event_id(event_id!("$re")),
                )
                .add_account_data(f.fully_read(event_id!("$re"))),
        )
        .await;
    let timeline = room.timeline().await.expect("a timeline");

    assert_eq!(ask_fully_read(&timeline).await.as_deref(), Some("$msg"));
}

#[async_test]
async fn test_unread_room_no_read_event() {
    let server = MatrixMockServer::new().await;
    let room = joined(&server).await;
    let timeline = room.timeline().await.expect("a timeline");

    assert_eq!(ask_fully_read(&timeline).await, None);
}

/// Duplicate reaction from another device: the queue drops it, later sends go (SDK #7236, wedged in
/// 0.19).
#[async_test]
async fn test_duplicate_reaction_spares_sends() {
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::JoinedRoomBuilder;

    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server.mock_room_state_encryption().plain().mount().await;
    let id = room_id!("!send:localhost");
    let f = EventFactory::new().room(id);
    let joined = JoinedRoomBuilder::new(id).add_timeline_event(
        f.text_msg("hi")
            .sender(matrix_sdk::ruma::user_id!("@alice:localhost"))
            .event_id(matrix_sdk::ruma::event_id!("$hi")),
    );
    let room = server.sync_room(&client, joined).await;
    client.send_queue().set_enabled(true).await;
    server
        .mock_room_send()
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "errcode": "M_DUPLICATE_ANNOTATION",
            "error": "Can't send same reaction twice",
        })))
        .mock_once()
        .mount()
        .await;
    server
        .mock_room_send()
        .ok(owned_event_id!("$next"))
        .mount()
        .await;
    let timeline = room.timeline().await.expect("a timeline");
    let target = matrix_sdk_ui::timeline::TimelineEventItemId::EventId(owned_event_id!("$hi"));

    timeline
        .toggle_reaction(&target, "👍")
        .await
        .expect("the reaction is queued");
    timeline
        .send(RoomMessageEventContent::text_plain("next").into())
        .await
        .expect("the echo");

    let mut sent = false;
    for _ in 0..200 {
        let items = timeline.items().await;
        sent = items
            .iter()
            .filter_map(|item| item.as_event())
            .any(|event| event.event_id().is_some_and(|id| id == "$next"));
        if sent {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(sent, "message not held back");
}

#[async_test]
async fn test_thread_read_spares_room_marker() {
    use matrix_sdk::ruma::api::client::receipt::create_receipt::v3::ReceiptType;
    use matrix_sdk::ruma::{event_id, user_id};
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::JoinedRoomBuilder;
    use matrix_sdk_ui::timeline::TimelineFocus;

    let server = MatrixMockServer::new().await;
    let client = server
        .client_builder()
        .on_builder(|builder| {
            builder.with_threading_support(matrix_sdk::ThreadingSupport::Enabled {
                with_subscriptions: false,
            })
        })
        .build()
        .await;
    server.mock_room_state_encryption().plain().mount().await;
    let (alice, root_id) = (user_id!("@alice:localhost"), event_id!("$root"));
    let f = EventFactory::new();
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id!("!thread:localhost"))
                .add_timeline_event(f.text_msg("root").sender(alice).event_id(root_id))
                .add_timeline_event(
                    f.text_msg("reply")
                        .sender(alice)
                        .in_thread(root_id, root_id)
                        .event_id(event_id!("$reply")),
                )
                .add_timeline_event(
                    f.text_msg("later")
                        .sender(alice)
                        .event_id(event_id!("$later")),
                )
                .add_account_data(f.fully_read(event_id!("$later"))),
        )
        .await;
    let timeline = room
        .timeline_builder()
        .with_focus(TimelineFocus::Thread {
            thread_id: root_id.to_owned(),
        })
        .build()
        .await
        .expect("a thread timeline");
    let mut loaded = false;
    for _ in 0..200 {
        loaded = timeline
            .items()
            .await
            .iter()
            .any(|item| item.as_event().is_some());
        if loaded {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(loaded, "thread loaded");
    server
        .mock_send_receipt(ReceiptType::Read)
        .ok()
        .expect(1)
        .named("the thread's receipt")
        .mount()
        .await;
    server
        .mock_send_receipt(ReceiptType::FullyRead)
        .ok()
        .expect(0)
        .named("the room's fully-read marker")
        .mount()
        .await;

    super::mark_read(&timeline, true).await.expect("read");
}
