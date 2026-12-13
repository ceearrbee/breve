//! Thread list of a room over [`ThreadListService`]. [`open_thread_list`] sends [`VectorDiff`]
//! batches of [`ThreadInfo`] to GTK. [`content_preview`] also serves the timeline model.

use futures_util::StreamExt;
use matrix_sdk::ruma::events::room::message::MessageType;
use matrix_sdk::ruma::OwnedEventId;
use matrix_sdk::{Client, Room};
use matrix_sdk_ui::eyeball_im::{Vector, VectorDiff};
use matrix_sdk_ui::timeline::thread_list_service::{
    ThreadListItem, ThreadListItemEvent, ThreadListServiceError,
};
use matrix_sdk_ui::timeline::{MsgLikeKind, ThreadListService, TimelineItemContent};
use tokio::sync::mpsc;

use crate::support::session_scope::LocalScopedKey;

use super::thread_counts::{RootsSender, ThreadCountReceiver};

pub(crate) type ThreadInfoReceiver = mpsc::UnboundedReceiver<Vec<VectorDiff<ThreadInfo>>>;

#[derive(Debug, Clone)]
pub(crate) struct ThreadInfo {
    pub root_event_id: String,
    pub root_preview: String,
    pub latest_preview: String,
    pub updated: String,
    pub reply_count: u32,
}

#[derive(Debug, Clone)]
pub(crate) struct AllThreadInfo {
    pub room_id: String,
    pub room_name: String,
    pub root_event_id: String,
    pub root_preview: String,
    pub latest_preview: String,
    /// `HH:MM` of the latest reply (empty for no reply).
    pub updated: String,
    /// Latest-reply time in ms since the epoch (0 for none). Sorting then needn't parse `updated`.
    pub latest_ts: u64,
    pub reply_count: u32,
}

// Each `Room::list_threads` call is a request. The bound keeps the account under its rate limit.
const ALL_THREADS_CONCURRENCY: usize = 6;

/// One page per room. A rate limit waits and retries. A failed room gives the roots it holds.
pub(crate) async fn all_threads(client: &Client) -> Vec<AllThreadInfo> {
    // A few rooms at a time: one at a time holds the bridge too long, and all at once
    // sends every request together.
    let gate = tokio::sync::Semaphore::new(ALL_THREADS_CONCURRENCY);
    let gate = &gate;
    let per_room = client.joined_rooms().into_iter().map(|room| async move {
        let _permit = gate.acquire().await;
        let room_id = room.room_id().to_string();
        let room_name = crate::matrix::room_label(&room);
        let service = ThreadListService::new(room);
        super::bulk::each_paced(vec![()], super::bulk::PACING, |()| {
            let (service, room_id) = (&service, &room_id);
            async move {
                service.paginate().await.map_err(|error| {
                    tracing::warn!(%error, room = crate::logging::scoped(room_id), "all-threads: pagination failed");
                    let ThreadListServiceError::Sdk(error) = error;
                    super::bulk::Retry::of(&error)
                })
            }
        })
        .await;
        service
            .items()
            .iter()
            .map(|item| {
                let info = to_info(item);
                let latest_ts = item
                    .latest_event
                    .as_ref()
                    .map_or(0, |event| u64::from(event.timestamp.0));
                AllThreadInfo {
                    room_id: room_id.clone(),
                    room_name: room_name.clone(),
                    root_event_id: info.root_event_id,
                    root_preview: info.root_preview,
                    latest_preview: info.latest_preview,
                    updated: info.updated,
                    latest_ts,
                    reply_count: info.reply_count,
                }
            })
            .collect::<Vec<_>>()
    });
    futures_util::future::join_all(per_room)
        .await
        .into_iter()
        .flatten()
        .collect()
}

pub(crate) const THREAD_POLL_FLOOR: std::time::Duration = std::time::Duration::from_secs(30);

#[derive(Clone, Copy)]
struct PollSchedule {
    last: std::time::Instant,
    floor: std::time::Duration,
}

std::thread_local! {
    static THREAD_POLL: crate::support::session_scope::LocalScoped<
        std::collections::HashMap<matrix_sdk::ruma::OwnedRoomId, PollSchedule>,
    > = const { crate::support::session_scope::LocalScoped::new(std::collections::HashMap::new) };
}

/// Records the attempt, so a room never gets parallel paginations.
pub(crate) fn thread_poll_due(room_id: &matrix_sdk::ruma::RoomId) -> bool {
    THREAD_POLL.with_borrow_mut(|schedules| {
        let now = std::time::Instant::now();
        if let Some(schedule) = schedules.get_mut(room_id) {
            if now.duration_since(schedule.last) < schedule.floor {
                return false;
            }
            schedule.last = now;
            return true;
        }
        schedules.insert(
            room_id.to_owned(),
            PollSchedule {
                last: now,
                floor: THREAD_POLL_FLOOR,
            },
        );
        true
    })
}

pub(crate) async fn room_threads(room: Room) -> Vec<ThreadInfo> {
    let room_id = room.room_id().to_owned();
    let service = ThreadListService::new(room);
    if let Err(error) = service.paginate().await {
        tracing::warn!(%error, "room-threads: pagination failed");
    }
    let infos: Vec<ThreadInfo> = service.items().iter().map(to_info).collect();
    // Separates "server returned no thread roots" from a fetch failure or items dropped in mapping.
    tracing::info!(
        room = crate::logging::scoped(&room_id),
        count = infos.len(),
        "room-threads page loaded"
    );
    infos
}

/// The shape comes from a request and the unread counts from the local caches (see
/// [`crate::matrix::thread_counts`]).
#[derive(Debug)]
pub(crate) struct ThreadListHandles {
    pub diffs: ThreadInfoReceiver,
    pub counts: ThreadCountReceiver,
    pub first_page_failed: bool,
}

pub(crate) async fn open_thread_list(room: Room) -> ThreadListHandles {
    let client = room.client();
    let room_id = room.room_id().to_owned();
    let service = ThreadListService::new(room);
    // Load the first page before subscribing so the first `Reset` holds the roots. Subscribing
    // first gives an empty list.
    let first_page = service.paginate().await;
    if let Err(error) = &first_page {
        tracing::warn!(%error, "failed to load first page of threads");
    }
    let (initial, stream) = service.subscribe_to_items_updates();
    let (tx, rx) = mpsc::unbounded_channel();
    let (counts_tx, counts_rx) = mpsc::unbounded_channel();
    let (roots_tx, roots_rx) = mpsc::unbounded_channel();

    let roots: Vec<OwnedEventId> = initial
        .iter()
        .map(|item| item.root_event.event_id.clone())
        .collect();
    let initial: Vector<ThreadInfo> = initial.iter().map(to_info).collect();
    tracing::info!(threads = initial.len(), "opened thread list");
    let _ = tx.send(vec![VectorDiff::Reset { values: initial }]);
    let _ = roots_tx.send(roots);

    // Each task waits on the SDK. It ends with its receiver rather than at the next update.
    crate::support::runtime::spawn_detached(unless_closed(
        counts_tx.clone(),
        crate::matrix::thread_counts::watch_counts(client, room_id, roots_rx, counts_tx),
    ));
    crate::support::runtime::spawn_detached(unless_closed(
        tx.clone(),
        forward_threads(service, stream, tx, roots_tx),
    ));

    ThreadListHandles {
        diffs: rx,
        counts: counts_rx,
        first_page_failed: first_page.is_err(),
    }
}

async fn unless_closed<T>(
    tx: mpsc::UnboundedSender<T>,
    work: impl std::future::Future<Output = ()>,
) {
    tokio::select! {
        () = work => {}
        () = tx.closed() => {}
    }
}

async fn forward_threads(
    service: ThreadListService,
    stream: impl futures_util::Stream<Item = Vec<VectorDiff<ThreadListItem>>> + Send + 'static,
    tx: mpsc::UnboundedSender<Vec<VectorDiff<ThreadInfo>>>,
    roots_tx: RootsSender,
) {
    futures_util::pin_mut!(stream);
    while let Some(diffs) = stream.next().await {
        let diffs = diffs
            .into_iter()
            .map(|diff| diff.map(|item| to_info(&item)))
            .collect();
        if tx.send(diffs).is_err() {
            break;
        }
        // The current roots. The watcher ignores roots it already watches, so each batch sends
        // them.
        let roots: Vec<OwnedEventId> = service
            .items()
            .iter()
            .map(|item| item.root_event.event_id.clone())
            .collect();
        if roots_tx.send(roots).is_err() {
            break;
        }
    }

    drop(service);
}

fn to_info(item: &ThreadListItem) -> ThreadInfo {
    let root_preview = event_preview(&item.root_event);
    let (latest_preview, updated) = match &item.latest_event {
        Some(event) => (
            event_preview(event),
            crate::support::time::format_ms(
                u64::from(event.timestamp.0),
                crate::support::time::hour_minute(),
            ),
        ),
        None => (String::new(), String::new()),
    };

    ThreadInfo {
        root_event_id: item.root_event.event_id.to_string(),
        root_preview,
        latest_preview,
        updated,
        reply_count: item.num_replies,
    }
}

fn event_preview(event: &ThreadListItemEvent) -> String {
    event
        .content
        .as_ref()
        .map(|content| {
            sender_preview(
                content,
                &super::names::profile_sender_name(&event.sender_profile, &event.sender),
            )
        })
        .unwrap_or_default()
}

pub(crate) fn is_action(content: &TimelineItemContent) -> bool {
    content
        .as_message()
        .is_some_and(|message| matches!(message.msgtype(), MessageType::Emote(_)))
}

/// An action reads "* sender action", as in the timeline. Other content uses [`content_preview`].
pub(crate) fn sender_preview(content: &TimelineItemContent, sender: &str) -> String {
    let preview = content_preview(content);
    if is_action(content) {
        crate::domain::action::action_text(sender, &preview)
    } else {
        preview
    }
}

/// Plain-text preview for the thread list, reply line and buddy list. Other content gets a name
/// instead: an empty preview reads as "not loaded".
pub(crate) fn content_preview(content: &TimelineItemContent) -> String {
    if let Some(message) = content.as_message() {
        return markdown_to_plain(message.body());
    }
    let TimelineItemContent::MsgLike(msglike) = content else {
        return String::new();
    };
    match &msglike.kind {
        MsgLikeKind::UnableToDecrypt(_) => {
            gettextrs::gettext("This device can't read this message yet")
        }
        MsgLikeKind::Redacted => gettextrs::gettext("Message deleted"),
        MsgLikeKind::Sticker(sticker) => {
            let body = sticker.content().body.trim().to_owned();
            if body.is_empty() {
                gettextrs::gettext("Sticker")
            } else {
                body
            }
        }
        MsgLikeKind::Poll(poll) => {
            let question = markdown_to_plain(poll.results().question.trim());
            if question.is_empty() {
                gettextrs::gettext("Poll")
            } else {
                question
            }
        }
        // A stable poll, which the SDK does not read.
        MsgLikeKind::Other(other)
            if *other.event_type() == matrix_sdk::ruma::events::MessageLikeEventType::PollStart =>
        {
            gettextrs::gettext("Poll")
        }
        _ => String::new(),
    }
}

/// `[label](url)` becomes `label`, common markers go and whitespace collapses. This is a heuristic
/// and doesn't render Markdown.
pub(crate) fn markdown_to_plain(text: &str) -> String {
    let unlinked = strip_links(text);
    let mut flat = unlinked.replace(['\n', '\r'], " ");
    for marker in ["**", "__", "~~", "```", "`"] {
        flat = flat.replace(marker, "");
    }
    let flat = flat.trim_start_matches(['>', '#', '-', '*', ' ']);
    flat.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn strip_links(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        // With no `](`, or no `)` after it, no later `[` starts a link either, so stop here. A
        // search from each `[` is quadratic.
        let Some(mid) = after.find("](") else {
            break;
        };
        let url_part = &after[mid + 2..];
        let Some(close) = url_part.find(')') else {
            break;
        };
        out.push_str(&rest[..open]);
        out.push_str(&after[..mid]);
        rest = &url_part[close + 1..];
    }
    out.push_str(rest);
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ThreadSort {
    Recent,
    Replies,
    Room,
}

impl ThreadSort {
    pub(crate) fn from_index(index: u32) -> Self {
        match index {
            1 => Self::Replies,
            2 => Self::Room,
            _ => Self::Recent,
        }
    }
}

/// `query` matches case-insensitively against room name and both previews.
pub(crate) fn filter_sort_threads(
    threads: &[AllThreadInfo],
    query: &str,
    sort: ThreadSort,
) -> Vec<AllThreadInfo> {
    let needle = crate::support::casefold::key(query);
    let mut filtered: Vec<AllThreadInfo> = threads
        .iter()
        .filter(|thread| {
            crate::support::casefold::any_contains(
                [
                    thread.room_name.as_str(),
                    thread.root_preview.as_str(),
                    thread.latest_preview.as_str(),
                ],
                &needle,
            )
        })
        .cloned()
        .collect();
    match sort {
        ThreadSort::Recent => filtered.sort_by_key(|t| std::cmp::Reverse(t.latest_ts)),
        ThreadSort::Replies => filtered.sort_by_key(|t| std::cmp::Reverse(t.reply_count)),
        ThreadSort::Room => filtered.sort_by_cached_key(|t| t.room_name.to_lowercase()),
    }
    filtered
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::sync::mpsc;

    use super::{filter_sort_threads, markdown_to_plain, unless_closed, AllThreadInfo, ThreadSort};

    #[tokio::test]
    async fn work_stops_with_receiver() {
        let (tx, rx) = mpsc::unbounded_channel::<()>();
        let waiting = tokio::spawn(unless_closed(tx, std::future::pending()));
        drop(rx);
        tokio::time::timeout(Duration::from_secs(2), waiting)
            .await
            .expect("the wait ends with the receiver")
            .expect("the task did not panic");
    }

    #[tokio::test]
    async fn finished_work_ends_wait() {
        let (tx, _rx) = mpsc::unbounded_channel::<()>();
        tokio::time::timeout(Duration::from_secs(2), unless_closed(tx, async {}))
            .await
            .expect("the work ended");
    }

    #[test]
    fn snapshot_floor_shared_per_room() {
        use super::{thread_poll_due, THREAD_POLL_FLOOR};
        use matrix_sdk::ruma::RoomId;

        assert!(THREAD_POLL_FLOOR > std::time::Duration::ZERO);
        let room = RoomId::parse("!floor-test:localhost").expect("room id");
        let room = &*room;
        assert!(thread_poll_due(room), "new room due");
        assert!(!thread_poll_due(room), "not due twice");
        let other = RoomId::parse("!other-floor:localhost").expect("room id");
        assert!(thread_poll_due(&other), "floor per room");
    }

    #[test]
    fn stray_brackets_cost_linear_time() {
        let brackets = "[".repeat(64 * 1024);
        let started = std::time::Instant::now();
        assert_eq!(super::strip_links(&brackets), brackets);
        let no_close = format!("{}](x", "[".repeat(64 * 1024));
        assert_eq!(super::strip_links(&no_close), no_close);
        // A scan that backtracks over the brackets takes minutes here, while a linear one takes a
        // millisecond. Two seconds tolerates a loaded machine and still tells them apart.
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        assert_eq!(super::strip_links("x [c](u) [d"), "x c [d");
    }

    #[test]
    fn markdown_to_plain_flattens_previews() {
        assert_eq!(markdown_to_plain("**bold** text"), "bold text");
        assert_eq!(
            markdown_to_plain("[Bob](https://matrix.to/#/@bob:example.org) hi"),
            "Bob hi"
        );
        assert_eq!(markdown_to_plain("> quote\nnext"), "quote next");
        assert_eq!(markdown_to_plain("`code` ok"), "code ok");
        assert_eq!(markdown_to_plain("a [ b"), "a [ b");
    }

    fn thread(room: &str, preview: &str, ts: u64, replies: u32) -> AllThreadInfo {
        AllThreadInfo {
            room_id: format!("!{room}:localhost"),
            room_name: room.to_owned(),
            root_event_id: format!("$root-{room}-{ts}"),
            root_preview: preview.to_owned(),
            latest_preview: String::new(),
            updated: String::new(),
            latest_ts: ts,
            reply_count: replies,
        }
    }

    #[test]
    fn from_index_maps_dropdown() {
        assert_eq!(ThreadSort::from_index(0), ThreadSort::Recent);
        assert_eq!(ThreadSort::from_index(1), ThreadSort::Replies);
        assert_eq!(ThreadSort::from_index(2), ThreadSort::Room);
        assert_eq!(ThreadSort::from_index(99), ThreadSort::Recent);
    }

    #[test]
    fn filter_matches_ignoring_case() {
        let threads = [
            thread("Gaming", "let's play", 10, 1),
            thread("Work", "deadline talk", 20, 5),
        ];
        let hits = filter_sort_threads(&threads, "gaming", ThreadSort::Recent);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].room_name, "Gaming");

        let by_body = filter_sort_threads(&threads, "deadline", ThreadSort::Recent);
        assert_eq!(by_body.len(), 1);
        assert_eq!(by_body[0].room_name, "Work");

        assert_eq!(
            filter_sort_threads(&threads, "  ", ThreadSort::Recent).len(),
            2
        );
    }

    #[test]
    fn sort_recency_replies_or_room() {
        let threads = [
            thread("Beta", "b", 10, 2),
            thread("Alpha", "a", 30, 1),
            thread("Gamma", "g", 20, 9),
        ];
        let recent = filter_sort_threads(&threads, "", ThreadSort::Recent);
        assert_eq!(recent[0].room_name, "Alpha"); // ts 30
        let replies = filter_sort_threads(&threads, "", ThreadSort::Replies);
        assert_eq!(replies[0].room_name, "Gamma"); // 9 replies
        let by_room = filter_sort_threads(&threads, "", ThreadSort::Room);
        assert_eq!(by_room[0].room_name, "Alpha");
        assert_eq!(by_room[2].room_name, "Gamma");
    }
}

#[cfg(test)]
mod sdk_tests {
    use matrix_sdk::ruma::{event_id, room_id, user_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;
    use matrix_sdk_test::event_factory::EventFactory;

    use super::to_info;

    #[async_test]
    async fn test_list_item_maps_to_info() {
        use matrix_sdk_ui::timeline::ThreadListService;

        let the_room_id = room_id!("!room:localhost");
        let root_event = event_id!("$root:localhost");
        let reply_event = event_id!("$reply:localhost");
        let sender = user_id!("@alice:localhost");

        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;

        let f = EventFactory::new().room(the_room_id).sender(sender);
        let reply = f
            .text_msg("the latest reply")
            .event_id(reply_event)
            .server_ts(1_700_000_000_000_u64)
            .into_raw_sync()
            .cast_unchecked();
        let root = f
            .text_msg("the thread root")
            .event_id(root_event)
            .server_ts(1_700_000_000_000_u64)
            .with_bundled_thread_summary(reply, 3, false)
            .into_raw();
        server
            .mock_room_threads()
            .ok(vec![root], None)
            .mock_once()
            .mount()
            .await;

        let joined = server.sync_joined_room(&client, the_room_id).await;
        let service = ThreadListService::new(joined);
        service.paginate().await.expect("paginate failed");

        let items = service.items();
        assert_eq!(items.len(), 1);
        let info = to_info(&items[0]);

        assert_eq!(info.root_event_id, root_event.to_string());
        assert_eq!(info.root_preview, "the thread root");
        assert_eq!(info.latest_preview, "the latest reply");
        assert_eq!(info.reply_count, 3);
        assert!(!info.updated.is_empty(), "latest event time");
    }

    #[async_test]
    async fn test_list_emote_reads_as_action() {
        use matrix_sdk_ui::timeline::ThreadListService;

        let the_room_id = room_id!("!room:localhost");
        let sender = user_id!("@alice:localhost");

        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;

        let f = EventFactory::new().room(the_room_id).sender(sender);
        let reply = f
            .text_msg("a plain reply")
            .event_id(event_id!("$reply:localhost"))
            .server_ts(1_700_000_000_000_u64)
            .into_raw_sync()
            .cast_unchecked();
        let root = f
            .emote("waves")
            .event_id(event_id!("$root:localhost"))
            .server_ts(1_700_000_000_000_u64)
            .with_bundled_thread_summary(reply, 1, false)
            .into_raw();
        server
            .mock_room_threads()
            .ok(vec![root], None)
            .mock_once()
            .mount()
            .await;

        let joined = server.sync_joined_room(&client, the_room_id).await;
        let service = ThreadListService::new(joined);
        service.paginate().await.expect("paginate failed");
        let info = to_info(&service.items()[0]);

        // The store holds no member. The author reads as its user ID.
        assert_eq!(info.root_preview, "* @alice:localhost waves");
        assert_eq!(info.latest_preview, "a plain reply");
    }

    #[async_test]
    async fn test_thread_list_names_action_authors() {
        use matrix_sdk_ui::timeline::ThreadListService;

        let the_room_id = room_id!("!room:localhost");

        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;

        let f = EventFactory::new().room(the_room_id);
        let reply = f
            .emote("bows")
            .sender(user_id!("@bob:localhost"))
            .event_id(event_id!("$reply:localhost"))
            .server_ts(1_700_000_000_000_u64)
            .into_raw_sync()
            .cast_unchecked();
        let root = f
            .emote("waves")
            .sender(user_id!("@alice:localhost"))
            .event_id(event_id!("$root:localhost"))
            .server_ts(1_700_000_000_000_u64)
            .with_bundled_thread_summary(reply, 1, false)
            .into_raw();
        server
            .mock_room_threads()
            .ok(vec![root], None)
            .mock_once()
            .mount()
            .await;

        let joined = server.sync_joined_room(&client, the_room_id).await;
        let service = ThreadListService::new(joined);
        service.paginate().await.expect("paginate failed");
        let info = to_info(&service.items()[0]);

        assert_eq!(info.root_preview, "* @alice:localhost waves");
        assert_eq!(info.latest_preview, "* @bob:localhost bows");
    }

    #[tokio::test]
    async fn sweep_asks_after_rate_limit() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use serde_json::json;
        use wiremock::matchers::{method, path_regex};
        use wiremock::{Mock, ResponseTemplate};

        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .sync_joined_room(&client, matrix_sdk::ruma::room_id!("!sweep:localhost"))
            .await;
        Mock::given(method("GET"))
            .and(path_regex(r"/threads$"))
            .respond_with(ResponseTemplate::new(429).set_body_json(json!({
                "errcode": "M_LIMIT_EXCEEDED", "error": "slow", "retry_after_ms": 1
            })))
            .up_to_n_times(1)
            .with_priority(1)
            .expect(1)
            .mount(server.server())
            .await;
        Mock::given(method("GET"))
            .and(path_regex(r"/threads$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "chunk": [] })))
            .expect(1)
            .mount(server.server())
            .await;

        assert!(super::all_threads(&client).await.is_empty());
        server.server().verify().await;
    }
}
