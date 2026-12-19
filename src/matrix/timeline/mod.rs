//! Timeline stream of a room over `matrix-sdk-ui`'s `Timeline`. [`open`] spawns the task that
//! owns it and sends [`VectorDiff`] batches over a channel, and only SDK types leave the module.

use std::sync::Arc;

use matrix_sdk::ruma::OwnedEventId;
use matrix_sdk::Room;
use matrix_sdk_ui::eyeball_im::VectorDiff;
use matrix_sdk_ui::timeline::{RoomExt, TimelineFocus, TimelineItem};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

mod attachment_info;
mod command;
mod filter;
mod finish_upload;
mod forward_image;
mod forwarding;
#[cfg(test)]
mod io_tests;
mod member_fetch;
mod pagination;
mod poll_relations;
#[cfg(test)]
mod profile_tests;
mod pump;
#[cfg(test)]
mod queue_tests;
mod send;
mod video_info;
mod watch;

pub(crate) use command::{mark_read, EditRevision, FailedAction, ReplyBody, TimelineCommand};
pub(crate) use filter::timeline_event_filter;
pub(crate) use forward_image::{fetch_forward_image, forward_cropped};
pub(crate) use forwarding::forward_message;
pub(super) use pagination::{paginate_to, Paginated};
pub(crate) use poll_relations::FetchedRelation;
pub(crate) use send::{markdown_with_mentions, sticker_relation};
#[cfg(test)]
pub(crate) use send::{poll_end_content, poll_response_content};
pub(crate) use watch::{
    resume_sending, send_text_tracked, watch_send_errors, watch_typing, Delivery, SendErrorReceiver,
};

const PAGE_SIZE: u16 = 20;
const INITIAL_TARGET: usize = 50;
// Pages per back-pagination run. Scrolling fetches more as needed. See `paginate_to`.
const PAGE_BUDGET: u16 = 3;
// Total pages for the first fill across retries. This bounds rooms that never reach
// `INITIAL_TARGET` items.
const INITIAL_FILL_PAGE_BUDGET: u16 = 9;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Typist {
    pub user_id: String,
    pub name: String,
}

pub(crate) type TypingReceiver = UnboundedReceiver<Vec<Typist>>;

pub(crate) type TimelineDiffReceiver = UnboundedReceiver<Vec<VectorDiff<Arc<TimelineItem>>>>;
pub(crate) type CommandSender = UnboundedSender<TimelineCommand>;
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TimelineStatus {
    Loading,
    LoadingNewer,
    ReachedEnd,
    Idle,
    /// History failed to load and the timeline is empty. The view shows a retry button.
    Failed,
    /// A repair emptied the room's event cache. The SDK forgets the room, so this timeline listens
    /// to a dead cache and must be rebuilt. See [`super::cache_repair`].
    Restarted,
    /// Outcome of the receipt with this `stamp`. If it wasn't sent, the view restores its unread
    /// counts.
    Receipt {
        stamp: u64,
        sent: bool,
    },
    ActionFailed {
        action: command::FailedAction,
        error: String,
        reason: Option<crate::domain::error_text::Reason>,
        unsent: Option<String>,
    },
}

pub(crate) type TimelineStatusReceiver = UnboundedReceiver<TimelineStatus>;

#[derive(Debug, thiserror::Error)]
pub(crate) enum TimelineError {
    #[error("timeline error: {0}")]
    Timeline(#[from] matrix_sdk_ui::timeline::Error),
    #[error(transparent)]
    Stopped(#[from] crate::support::runtime::Panicked),
}

/// Thread replies are hidden (see [`open_thread`]).
pub(crate) async fn open(
    room: Room,
) -> Result<(TimelineDiffReceiver, CommandSender, TimelineStatusReceiver), TimelineError> {
    open_with_focus(
        room,
        TimelineFocus::Live {
            hide_threaded_events: true,
        },
    )
    .await
}

pub(crate) async fn open_thread(
    room: Room,
    root_event_id: OwnedEventId,
) -> Result<(TimelineDiffReceiver, CommandSender, TimelineStatusReceiver), TimelineError> {
    open_with_focus(
        room,
        TimelineFocus::Thread {
            thread_id: root_event_id,
        },
    )
    .await
}

const FOCUS_CONTEXT_EVENTS: u16 = 20;

/// Opens a timeline focused on `target`, loaded from the homeserver. Thread replies stay hidden.
pub(crate) async fn open_at_event(
    room: Room,
    target: OwnedEventId,
) -> Result<(TimelineDiffReceiver, CommandSender, TimelineStatusReceiver), TimelineError> {
    open_with_focus(
        room,
        TimelineFocus::Event {
            target,
            num_context_events: FOCUS_CONTEXT_EVENTS,
            thread_mode: matrix_sdk_ui::timeline::TimelineEventFocusThreadMode::Automatic {
                hide_threaded_events: true,
            },
        },
    )
    .await
}

// The first diff batch is a `Reset`. Dropping either returned channel end stops the task.
async fn open_with_focus(
    room: Room,
    focus: TimelineFocus,
) -> Result<(TimelineDiffReceiver, CommandSender, TimelineStatusReceiver), TimelineError> {
    let timeline = room
        .timeline_builder()
        .with_focus(focus)
        .event_filter(timeline_event_filter)
        .build()
        .await?;
    let (initial, stream) = timeline.subscribe().await;
    tracing::debug!(
        room = crate::logging::scoped(room.room_id()),
        initial_items = initial.len(),
        "opened timeline"
    );

    let (diff_tx, diff_rx) = mpsc::unbounded_channel();
    let (command_tx, command_rx) = mpsc::unbounded_channel();
    let (status_tx, status_rx) = mpsc::unbounded_channel();

    let _ = diff_tx.send(vec![VectorDiff::Reset { values: initial }]);
    crate::support::runtime::spawn_detached(pump::forward(
        timeline, stream, diff_tx, command_rx, status_tx,
    ));

    Ok((diff_rx, command_tx, status_rx))
}

fn parse_event_id(
    id: String,
    context: &'static str,
) -> Result<matrix_sdk::ruma::OwnedEventId, send::Failure> {
    matrix_sdk::ruma::OwnedEventId::try_from(id).map_err(|error| {
        tracing::warn!(%error, context, "malformed event id");
        send::Failure::text(format!("{context}: malformed event id"))
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use crate::support::test_users::ALICE;
    use matrix_sdk::ruma::room_id;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::JoinedRoomBuilder;

    use super::parse_event_id;

    // Runs on the app runtime. An SDK future built on one runtime hangs on another.
    #[test]
    fn sync_batch_reaches_channel() {
        let context = glib::MainContext::new();
        context.block_on(crate::test_support::on_runtime(async {
            let room_id = room_id!("!live:localhost");
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            server.mock_room_state_encryption().plain().mount().await;
            let room = server.sync_joined_room(&client, room_id).await;

            let (mut diffs, _command, _status) =
                super::open(room).await.expect("the timeline opens");
            let _ = diffs.recv().await.expect("the initial reset");

            server
                .sync_room(
                    &client,
                    JoinedRoomBuilder::new(room_id).add_timeline_event(
                        EventFactory::new()
                            .text_msg("a live message")
                            .sender(*ALICE),
                    ),
                )
                .await;

            let batch = tokio::time::timeout(Duration::from_secs(10), diffs.recv())
                .await
                .expect("a batch of the sync must reach the conversation")
                .expect("the channel of the timeline must stay open");
            assert!(!batch.is_empty(), "batch has message");
        }));
    }

    #[test]
    fn send_not_blocked_by_history() {
        use matrix_sdk::ruma::event_id;
        use wiremock::matchers::{method, path_regex};
        use wiremock::{Mock, ResponseTemplate};

        let context = glib::MainContext::new();
        // A panic in the task leaves `spawn_tokio` waiting. The task returns the answer and the
        // assert runs here.
        let sent_in_time = context.block_on(crate::test_support::on_runtime(async {
            let room_id = room_id!("!slow:localhost");
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            server.mock_room_state_encryption().plain().mount().await;
            Mock::given(method("GET"))
                .and(path_regex(r"/messages$"))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_delay(Duration::from_secs(20))
                        .set_body_json(serde_json::json!({"chunk": [], "start": "t1"})),
                )
                .mount(server.server())
                .await;
            server
                .mock_room_send()
                .ok(event_id!("$sent:localhost"))
                .mount()
                .await;
            let room = server
                .sync_room(
                    &client,
                    JoinedRoomBuilder::new(room_id)
                        .set_timeline_limited()
                        .set_timeline_prev_batch("t1"),
                )
                .await;

            let (_diffs, commands, _status) = super::open(room).await.expect("the timeline opens");
            commands
                .send(super::TimelineCommand::Send("hello".to_owned()))
                .expect("the pump listens");

            let sent = async {
                loop {
                    let requests = server
                        .server()
                        .received_requests()
                        .await
                        .unwrap_or_default();
                    if requests.iter().any(|r| r.url.path().contains("/send/")) {
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            };
            tokio::time::timeout(Duration::from_secs(5), sent)
                .await
                .is_ok()
        }));
        assert!(sent_in_time, "sent during load");
    }

    #[test]
    fn focused_view_opens_with_message() {
        use matrix_sdk::ruma::event_id;
        use matrix_sdk::test_utils::mocks::RoomContextResponseTemplate;

        let context = glib::MainContext::new();
        let found = context.block_on(crate::test_support::on_runtime(async {
            let room_id = room_id!("!old:localhost");
            let server = MatrixMockServer::new().await;
            let room = crate::test_support::mock_plain_room(&server, room_id).await;
            let target = event_id!("$old:localhost");
            let event = EventFactory::new()
                .text_msg("an old message")
                .sender(*ALICE)
                .room(room_id)
                .event_id(target)
                .into_event();
            server
                .mock_room_event_context()
                .ok(RoomContextResponseTemplate::new(event)
                    .start("before")
                    .end("after"))
                .mount()
                .await;
            let (mut diffs, _command, _status) = super::open_at_event(room, target.to_owned())
                .await
                .expect("the view opens");
            let first = diffs.recv().await.expect("the initial reset");
            first.iter().any(|diff| match diff {
                matrix_sdk_ui::eyeball_im::VectorDiff::Reset { values } => {
                    values.iter().any(|item| {
                        item.as_event()
                            .and_then(|event| event.event_id())
                            .is_some_and(|id| id == target)
                    })
                }
                _ => false,
            })
        }));
        assert!(found, "message in first rows");
    }

    #[test]
    fn view_at_message_loads_newer() {
        use matrix_sdk::ruma::event_id;
        use matrix_sdk::test_utils::mocks::{
            RoomContextResponseTemplate, RoomMessagesResponseTemplate,
        };

        let context = glib::MainContext::new();
        let (newer, ended) = context.block_on(crate::test_support::on_runtime(async {
            let room_id = room_id!("!fwd:localhost");
            let server = MatrixMockServer::new().await;
            let room = crate::test_support::mock_plain_room(&server, room_id).await;
            let factory = EventFactory::new().room(room_id).sender(*ALICE);
            let target = event_id!("$at:localhost");
            let next = event_id!("$next:localhost");
            server
                .mock_room_event_context()
                .ok(RoomContextResponseTemplate::new(
                    factory
                        .text_msg("the found message")
                        .event_id(target)
                        .into_event(),
                )
                .start("before")
                .end("after"))
                .mount()
                .await;
            server
                .mock_room_messages()
                .match_from("after")
                .ok(RoomMessagesResponseTemplate::default()
                    .events(vec![factory.text_msg("a newer message").event_id(next)]))
                .mount()
                .await;
            let (mut diffs, command, mut status) = super::open_at_event(room, target.to_owned())
                .await
                .expect("the view opens");
            let _ = diffs.recv().await.expect("the initial reset");
            command
                .send(super::TimelineCommand::PaginateForward)
                .expect("the task listens");
            let newer = tokio::time::timeout(Duration::from_secs(5), async {
                while let Some(batch) = diffs.recv().await {
                    let text = format!("{batch:?}");
                    if text.contains("$next:localhost") {
                        return true;
                    }
                }
                false
            })
            .await
            .unwrap_or(false);
            let ended = tokio::time::timeout(Duration::from_secs(5), async {
                while let Some(state) = status.recv().await {
                    if state == super::TimelineStatus::ReachedEnd {
                        return true;
                    }
                }
                false
            })
            .await
            .unwrap_or(false);
            (newer, ended)
        }));
        assert!(newer, "the newer message comes");
        assert!(ended, "no end token");
    }

    #[test]
    fn missing_message_fails_not_found() {
        use matrix_sdk::ruma::event_id;
        use wiremock::matchers::{method, path_regex};
        use wiremock::{Mock, ResponseTemplate};

        let context = glib::MainContext::new();
        let reason = context.block_on(crate::test_support::on_runtime(async {
            let room_id = room_id!("!gone:localhost");
            let server = MatrixMockServer::new().await;
            let room = crate::test_support::mock_plain_room(&server, room_id).await;
            Mock::given(method("GET"))
                .and(path_regex(r"/context/"))
                .respond_with(ResponseTemplate::new(404).set_body_json(serde_json::json!({
                    "errcode": "M_NOT_FOUND",
                    "error": "Event not found."
                })))
                .mount(server.server())
                .await;
            match super::open_at_event(room, event_id!("$gone:localhost").to_owned()).await {
                Ok(_) => None,
                Err(error) => crate::domain::error_text::of_error(&error),
            }
        }));
        assert_eq!(reason, Some(crate::domain::error_text::Reason::NotFound));
    }

    #[test]
    fn parse_event_id_cases() {
        assert!(parse_event_id("$abc123:example.org".into(), "test").is_ok());
        assert!(parse_event_id("not an event id".into(), "test").is_err());
        assert!(parse_event_id(String::new(), "test").is_err());
    }
}
