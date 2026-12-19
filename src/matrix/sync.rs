//! Background sync and the room-list stream over [`SyncService`] (MSC4186) and [`RoomListService`].
//! [`start`] sends room-list [`VectorDiff`] batches to [`crate::models`], and only SDK types cross.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use futures_util::{pin_mut, StreamExt};
use matrix_sdk::deserialized_responses::RawAnySyncOrStrippedTimelineEvent;
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::Client;
use matrix_sdk::Room;
use matrix_sdk_ui::eyeball_im::VectorDiff;
use matrix_sdk_ui::room_list_service::{
    filters, RoomList, RoomListDynamicEntriesController, RoomListItem,
};
use matrix_sdk_ui::sync_service::SyncService;
use matrix_sdk_ui::RoomListService;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use super::notifications::{self, MentionEntry, Notification};
use super::notify_portal::Portal;
use super::own_removal::start_notices as removal_notices;

pub(super) enum NotifCommand {
    Show(Box<Notification>),
    Clear(OwnedRoomId),
    ClearAll,
}

static NOTICE_QUEUE: Mutex<Option<UnboundedSender<NotifCommand>>> = Mutex::new(None);

/// Withdraws all notifications and stops the task that shows them. A press after the session
/// ends could otherwise act on the next account.
pub(crate) fn withdraw_notifications() {
    if let Some(queue) = crate::support::locks::lock(&NOTICE_QUEUE).take() {
        let _ = queue.send(NotifCommand::ClearAll);
    }
}

const PAGE_SIZE: usize = usize::MAX;

pub(crate) type RoomDiffReceiver = mpsc::UnboundedReceiver<Vec<VectorDiff<Room>>>;

pub(crate) type OpenRoomReceiver = mpsc::UnboundedReceiver<super::notify_actions::NotifEvent>;

/// The room lets the open conversation stay silent. GNOME Shell ignores the `sound-name` hint;
/// the app plays the sound itself.
#[derive(Clone, Debug)]
pub(crate) struct SoundPing {
    pub room_id: matrix_sdk::ruma::OwnedRoomId,
    pub kind: notifications::NoticeKind,
}

pub(crate) type SoundReceiver = mpsc::UnboundedReceiver<SoundPing>;

#[derive(Debug, Clone)]
pub(crate) enum MentionNote {
    Mention(MentionEntry),
    Deleted(String),
    Left(String),
}

pub(crate) type MentionReceiver = mpsc::UnboundedReceiver<MentionNote>;

#[derive(Debug, Clone)]
pub(crate) struct TypingNote {
    pub room_id: String,
    pub typists: Vec<String>,
}

pub(crate) type TypingNoteReceiver = mpsc::UnboundedReceiver<TypingNote>;

#[derive(Debug, thiserror::Error)]
pub(crate) enum SyncError {
    #[error("sync service error: {0}")]
    Service(#[from] matrix_sdk_ui::sync_service::Error),
    #[error("room list error: {0}")]
    RoomList(#[from] matrix_sdk_ui::room_list_service::Error),
    #[error("event cache error: {0}")]
    EventCache(#[from] matrix_sdk::event_cache::EventCacheError),
    #[error("the session ended during startup")]
    Ended,
    #[error(transparent)]
    Stopped(#[from] crate::support::runtime::Panicked),
}

/// Returns the service and the room-list feed each buddy list attaches to. The SDK push-engine
/// handler drives notifications, which a D-Bus task shows while `notifications_enabled` is set.
pub(crate) async fn start(
    client: Client,
    presence: String,
    notifications_enabled: Arc<AtomicBool>,
    notification_show_content: Arc<AtomicBool>,
    call_notices: Arc<AtomicBool>,
    generation: u64,
) -> Result<
    (
        Arc<SyncService>,
        super::RoomFeed,
        OpenRoomReceiver,
        SoundReceiver,
        MentionReceiver,
        TypingNoteReceiver,
    ),
    SyncError,
> {
    // Publish before the first sync so the first request carries the user's choice.
    super::presence::publish(&client, &presence).await;
    // `generation` was read before the first await, and a sign-out since then owns the globals.
    if !crate::matrix::session_is(generation) {
        return Err(SyncError::Ended);
    }

    let (notif_tx, notif_rx) = mpsc::unbounded_channel();
    let (open_tx, open_rx) = mpsc::unbounded_channel();
    let (sound_tx, sound_rx) = mpsc::unbounded_channel();
    let (mention_tx, mention_rx) = mpsc::unbounded_channel();
    let (typing_tx, typing_rx) = mpsc::unbounded_channel();

    // The room-list timeline limit stays 1. An open room subscribes at 20, which makes the server
    // send a history `prev_batch`. Offline mode recovers through `/versions`; `watch_sync_state`
    // covers the rest. The subscription goes in before the builder takes the client, which keeps
    // it out of the heartbeat.
    let responses = client.subscribe_to_all_room_updates();
    let sync_service = Arc::new(
        SyncService::builder(client.clone())
            .with_offline_mode()
            .build()
            .await?,
    );
    if !crate::matrix::session_is(generation) {
        return Err(SyncError::Ended);
    }
    // Register after the build (which can fail) and before the start. A retry then adds no second
    // handler. `build_notification` waits for a late key.
    let session_start = SystemTime::now();
    watch_all_typing(&client, typing_tx);
    register_notification_handler(
        &client,
        notif_tx.clone(),
        mention_tx,
        notification_show_content.clone(),
        session_start,
    )
    .await;
    {
        // Check under the lock: a sign-out retires the generation before it takes the queue.
        let mut queue = crate::support::locks::lock(&NOTICE_QUEUE);
        if !crate::matrix::session_is(generation) {
            return Err(SyncError::Ended);
        }
        *queue = Some(notif_tx.clone());
    }
    sync_service.start().await;

    // `generation` is the caller's session, read before the awaits. A sign-out during them must not
    // lend this sync the next session.
    crate::support::runtime::spawn_detached(watch_sync_state(sync_service.clone(), generation));
    // Start the pulse and watchdog for a quiet sync. A stale service must not replace the session's
    // pulse.
    if crate::matrix::session_is(generation) {
        super::heartbeat::start(responses, &sync_service);
    }

    let room_list_service = sync_service.room_list_service();
    let (feed, windows) = super::RoomFeed::new();

    crate::support::runtime::spawn_detached(run_notifications(
        notif_rx,
        open_tx,
        PopupSwitches {
            enabled: notifications_enabled,
            call_notices,
        },
        sound_tx,
    ));

    removal_notices(
        &client,
        notif_tx.clone(),
        notification_show_content,
        session_start,
    );
    // Sends kept from the last run wait until something wakes their room's queue.
    crate::support::runtime::spawn_detached(super::resume_sending(client));
    crate::support::runtime::spawn_detached(async move {
        if let Err(error) = forward_entries(room_list_service, windows, notif_tx).await {
            tracing::warn!(%error, "room-list forwarder stopped");
        }
    });

    Ok((sync_service, feed, open_rx, sound_rx, mention_rx, typing_rx))
}

// Builds each desktop notification off the sync task: a decrypt can wait for a late key.
async fn register_notification_handler(
    client: &Client,
    notif_tx: UnboundedSender<NotifCommand>,
    mention_tx: UnboundedSender<MentionNote>,
    show_content: Arc<AtomicBool>,
    session_start: SystemTime,
) {
    forget_gone_mentions(client, &mention_tx);
    super::ring::watch(client, notif_tx.clone());
    client
        .register_notification_handler(
            move |notification: matrix_sdk::sync::Notification, room: Room, _: Client| {
                let notif_tx = notif_tx.clone();
                let mention_tx = mention_tx.clone();
                let show_content = show_content.clone();
                async move {
                    let RawAnySyncOrStrippedTimelineEvent::Sync(event) = notification.event else {
                        return;
                    };
                    let actions = notification.actions;
                    crate::support::runtime::spawn_detached(async move {
                        let show_content = show_content.load(Ordering::Relaxed);
                        if let Some(built) = notifications::build_notification(
                            &room,
                            &event,
                            &actions,
                            show_content,
                            session_start,
                            notifications::layout::Layout::current(),
                        )
                        .await
                        {
                            if let Some(entry) = built.mention_entry() {
                                let _ = mention_tx.send(MentionNote::Mention(entry));
                            }
                            let _ = notif_tx.send(NotifCommand::Show(Box::new(built)));
                        }
                    });
                }
            },
        )
        .await;
}

// The room list service turns the typing extension on for each list and subscription. One
// handler therefore covers all rooms.
fn watch_all_typing(client: &Client, typing_tx: UnboundedSender<TypingNote>) {
    use matrix_sdk::ruma::events::typing::SyncTypingEvent;
    client.add_event_handler(move |event: SyncTypingEvent, room: Room| {
        let typists = crate::domain::typing::others(
            event.content.user_ids.iter().map(|id| id.as_str()),
            room.own_user_id().as_str(),
        );
        let _ = typing_tx.send(TypingNote {
            room_id: room.room_id().to_string(),
            typists,
        });
        async {}
    });
}

// Drops mentions of deleted messages and left rooms. A handler runs inside the sync and only
// sends.
fn forget_gone_mentions(client: &Client, mention_tx: &UnboundedSender<MentionNote>) {
    use matrix_sdk::ruma::events::room::member::OriginalSyncRoomMemberEvent;
    use matrix_sdk::ruma::events::room::redaction::SyncRoomRedactionEvent;
    let deleted = mention_tx.clone();
    client.add_event_handler(move |event: SyncRoomRedactionEvent, room: Room| {
        let rules = room.version().and_then(|version| version.rules());
        if let Some(event_id) = redacted_id(&event, rules.as_ref().map(|rules| &rules.redaction)) {
            let _ = deleted.send(MentionNote::Deleted(event_id.to_string()));
        }
        async {}
    });
    let left = mention_tx.clone();
    client.add_event_handler(move |event: OriginalSyncRoomMemberEvent, room: Room| {
        if event.state_key == room.own_user_id()
            && crate::domain::membership_line::leaves_room(&event.content.membership)
        {
            let _ = left.send(MentionNote::Left(room.room_id().to_string()));
        }
        async {}
    });
}

// Before room version 11 the top level names the redacted event and the content is free. With
// no `rules` known, the top level wins.
fn redacted_id<'a>(
    event: &'a matrix_sdk::ruma::events::room::redaction::SyncRoomRedactionEvent,
    rules: Option<&matrix_sdk::ruma::room_version_rules::RedactionRules>,
) -> Option<&'a matrix_sdk::ruma::EventId> {
    use matrix_sdk::ruma::events::room::redaction::SyncRoomRedactionEvent as Event;
    match (event, rules) {
        (Event::Original(original), Some(rules)) => (original.redacts.is_some()
            || original.content.redacts.is_some())
        .then(|| original.redacts(rules)),
        (Event::Original(original), None) => original
            .redacts
            .as_deref()
            .or(original.content.redacts.as_deref()),
        (Event::Redacted(redacted), _) => redacted.content.redacts.as_deref(),
    }
}

struct PopupSwitches {
    enabled: Arc<AtomicBool>,
    call_notices: Arc<AtomicBool>,
}

// With the switches off no popup shows, but each notification still sends its cue and the GTK
// side decides by the sound switches. A failed portal connect retries at the next notification,
// at most once per `PORTAL_RETRY_GAP`.
async fn run_notifications(
    mut commands: UnboundedReceiver<NotifCommand>,
    open_tx: UnboundedSender<super::notify_actions::NotifEvent>,
    switches: PopupSwitches,
    sound_tx: UnboundedSender<SoundPing>,
) {
    let wsl = crate::support::wsl::is_wsl();
    let mut portal = connect_portal(&open_tx, wsl).await;
    let mut tried = Instant::now();
    while let Some(command) = commands.recv().await {
        let enabled = switches.enabled.load(Ordering::Relaxed);
        match command {
            // The session ended, though the client's handler sender lives on.
            NotifCommand::ClearAll => {
                if let Some(portal) = portal.as_mut() {
                    portal.clear_all().await;
                }
                break;
            }
            NotifCommand::Show(notification) => {
                let _ = sound_tx.send(super::notify_gate::cue_of(&notification));
                let call_notices = switches.call_notices.load(Ordering::Relaxed);
                if popup_wanted(&notification, enabled, call_notices, commands.len()) {
                    reconnect_if_due(&mut portal, &mut tried, &open_tx, wsl).await;
                    show_notification(portal.as_mut(), wsl, &notification).await;
                }
            }
            NotifCommand::Clear(room_id) if enabled => {
                reconnect_if_due(&mut portal, &mut tried, &open_tx, wsl).await;
                if let Some(portal) = portal.as_mut() {
                    portal.clear(&room_id).await;
                }
            }
            NotifCommand::Clear(_) => {}
        }
    }
}

// `queued` is the number of commands still waiting behind this one.
fn popup_wanted(
    notification: &Notification,
    enabled: bool,
    call_notices: bool,
    queued: usize,
) -> bool {
    !sheds_show(queued, notification.kind)
        && super::notify_gate::popup_allowed(notification, enabled, call_notices)
}

async fn reconnect_if_due(
    portal: &mut Option<Portal>,
    tried: &mut Instant,
    open_tx: &UnboundedSender<super::notify_actions::NotifEvent>,
    wsl: bool,
) {
    if portal_retry_due(wsl, portal.is_some(), tried.elapsed()) {
        *portal = connect_portal(open_tx, wsl).await;
        *tried = Instant::now();
    }
}

const PORTAL_RETRY_GAP: Duration = Duration::from_secs(60);

// Past this many queued commands, popups of plain messages are dropped, while sound, mentions,
// calls, invites and Clear still go.
const NOTICE_BACKLOG: usize = 64;

fn sheds_show(queued: usize, kind: notifications::NoticeKind) -> bool {
    queued > NOTICE_BACKLOG && matches!(kind, notifications::NoticeKind::Message { mention: false })
}

fn portal_retry_due(wsl: bool, connected: bool, since_last: Duration) -> bool {
    !wsl && !connected && since_last >= PORTAL_RETRY_GAP
}

async fn connect_portal(
    open_tx: &UnboundedSender<super::notify_actions::NotifEvent>,
    wsl: bool,
) -> Option<Portal> {
    match Portal::connect(open_tx.clone()).await {
        Ok(portal) => Some(portal),
        Err(error) if wsl => {
            tracing::info!(%error, "no notification server; using Windows toasts instead");
            None
        }
        Err(error) => {
            tracing::warn!(%error, "no notification server; Breve tries again later");
            None
        }
    }
}

async fn show_notification(portal: Option<&mut Portal>, wsl: bool, notification: &Notification) {
    match portal {
        Some(portal) => portal.show(notification).await,
        None if wsl => super::notify_toast::show(
            &notification.title,
            &super::notify_portal::plain_of_markup(&notification.body),
        ),
        None => {}
    }
}

pub(crate) async fn stop(sync_service: &SyncService) {
    sync_service.stop().await;
}

// Offline mode restarts sync at once after `/versions`. A rate-limited sync then flaps about
// every 1.6 s.
const FLAP_THRESHOLD: usize = 3;
const FLAP_WINDOW: Duration = Duration::from_secs(30);
const STABLE_AFTER: Duration = Duration::from_secs(60);
const SPIRAL_BASE_PAUSE: Duration = Duration::from_secs(30);
const TERMINAL_BASE_PAUSE: Duration = Duration::from_secs(2);
const MAX_SYNC_PAUSE: Duration = Duration::from_secs(300);

#[derive(Default)]
struct SyncFlapDetector {
    offline_at: VecDeque<Instant>,
    trips: u32,
    last_failure: Option<Instant>,
    // End of the last pause. Stability counts from here: a stopped sync says nothing about the
    // server.
    hold_until: Option<Instant>,
}

impl SyncFlapDetector {
    // Returns `Some(pause)` at `FLAP_THRESHOLD` entries within `FLAP_WINDOW`.
    fn on_offline(&mut self, now: Instant) -> Option<Duration> {
        self.maybe_reset(now);
        self.last_failure = Some(now);
        self.offline_at.push_back(now);
        while let Some(&front) = self.offline_at.front() {
            if now.saturating_duration_since(front) > FLAP_WINDOW {
                self.offline_at.pop_front();
            } else {
                break;
            }
        }
        if self.offline_at.len() >= FLAP_THRESHOLD {
            self.offline_at.clear();
            self.trips += 1;
            let pause = escalated(SPIRAL_BASE_PAUSE, self.trips);
            self.hold_until = Some(now + pause);
            Some(pause)
        } else {
            None
        }
    }

    fn on_terminal(&mut self, now: Instant) -> Duration {
        self.maybe_reset(now);
        self.last_failure = Some(now);
        self.trips += 1;
        let pause = escalated(TERMINAL_BASE_PAUSE, self.trips);
        self.hold_until = Some(now + pause);
        pause
    }

    fn maybe_reset(&mut self, now: Instant) {
        let reference = match (self.last_failure, self.hold_until) {
            (Some(failure), Some(hold)) => Some(failure.max(hold)),
            (reference, None) | (None, reference) => reference,
        };
        if let Some(reference) = reference {
            if now.saturating_duration_since(reference) > STABLE_AFTER {
                self.trips = 0;
                self.offline_at.clear();
            }
        }
    }
}

fn escalated(base: Duration, trips: u32) -> Duration {
    let factor = 2u32.saturating_pow(trips.saturating_sub(1).min(8));
    base.saturating_mul(factor).min(MAX_SYNC_PAUSE)
}

// The SDK never leaves `Error` or `Terminated` itself, and Offline has no 429 backoff. Fast Offline
// entries stop the service for 30 to 300 s, and a terminal state restarts it. The watcher ends when
// session `generation` ends.
async fn watch_sync_state(sync_service: Arc<SyncService>, generation: u64) {
    let mut watch = StateWatch {
        sync_service: &sync_service,
        generation,
        scope: crate::support::session_scope::generation(),
        detector: SyncFlapDetector::default(),
        expecting_idle: false,
    };
    let mut states = sync_service.state();
    while let Some(state) = states.next().await {
        if !crate::matrix::session_is(generation) || !watch.step(state).await {
            break;
        }
    }
    tracing::debug!("sync state watcher stopped");
}

struct StateWatch<'a> {
    sync_service: &'a SyncService,
    generation: u64,
    // The `session_scope` generation, a separate counter from `generation`.
    scope: u64,
    detector: SyncFlapDetector,
    // Set while an Idle caused by our own `stop()` can still be observed.
    expecting_idle: bool,
}

impl StateWatch<'_> {
    async fn step(&mut self, state: matrix_sdk_ui::sync_service::State) -> bool {
        use matrix_sdk_ui::sync_service::State;

        // Log only the state name: the error of a state can hold a URL.
        tracing::debug!(
            state = super::heartbeat::state_name(&state),
            "sync service state"
        );
        match state {
            State::Offline => {
                // A stale room cache fails every sync, so empty it before counting a flap.
                let room_list = self.sync_service.room_list_service();
                if super::stale_sync::repair(room_list.client(), self.scope).await {
                    return true;
                }
                self.offline().await
            }
            state @ (State::Error(_) | State::Terminated) => {
                self.recover(super::heartbeat::state_name(&state)).await
            }
            State::Idle => {
                let expected = self.expecting_idle || super::heartbeat::stopped_lately();
                match idle_action(crate::matrix::session_active(), expected) {
                    // A `stop()` of ours, as at logout. Drop the clone so the service can be freed.
                    IdleAction::Retire => false,
                    IdleAction::Keep => true,
                    IdleAction::Restart => {
                        self.expecting_idle = true;
                        self.recover("idle nobody asked for").await
                    }
                }
            }
            State::Running => {
                self.expecting_idle = false;
                true
            }
        }
    }

    async fn offline(&mut self) -> bool {
        match self.detector.on_offline(Instant::now()) {
            Some(pause) => {
                self.expecting_idle = true;
                pause_offline_flap(
                    self.sync_service,
                    &mut self.detector,
                    pause,
                    self.generation,
                )
                .await
            }
            None => true,
        }
    }

    async fn recover(&mut self, reason: &'static str) -> bool {
        recover_sync(
            self.sync_service,
            &mut self.detector,
            reason,
            self.generation,
        )
        .await
    }
}

// Retries after each failed restart. Returns false, and starts nothing, if the session of
// `generation` ended during a pause.
async fn recover_sync(
    sync_service: &SyncService,
    detector: &mut SyncFlapDetector,
    reason: &'static str,
    generation: u64,
) -> bool {
    tracing::warn!(reason, "sync stopped; restarting it");
    retry_until_running(sync_service, detector, None, generation).await
}

async fn retry_until_running(
    sync_service: &SyncService,
    detector: &mut SyncFlapDetector,
    mut first: Option<Duration>,
    generation: u64,
) -> bool {
    super::heartbeat::restart_until_running(
        sync_service,
        || {
            first
                .take()
                .unwrap_or_else(|| detector.on_terminal(Instant::now()))
        },
        || crate::matrix::session_is(generation),
    )
    .await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IdleAction {
    Retire,
    Keep,
    Restart,
}

// An `Idle` is either a stop of ours or the SDK supervisor after a termination report in
// offline mode. The watcher must not end on the second, or sync stops for the rest of the
// session.
fn idle_action(session_active: bool, expecting_idle: bool) -> IdleAction {
    if !session_active {
        IdleAction::Retire
    } else if expecting_idle {
        IdleAction::Keep
    } else {
        IdleAction::Restart
    }
}

// Stops the service (which stops the `/versions` loop), waits `pause`, restarts. Returns false
// if the session of `generation` ended during the pause.
async fn pause_offline_flap(
    sync_service: &SyncService,
    detector: &mut SyncFlapDetector,
    pause: Duration,
    generation: u64,
) -> bool {
    tracing::warn!(
        ?pause,
        "sync offline-flap detected (likely rate limit); pausing sync and media"
    );
    // The server limits each account. The media limiter pauses for the same window.
    super::media_limiter::pause_all(pause);
    sync_service.stop().await;
    retry_until_running(sync_service, detector, Some(pause), generation).await
}

static SUBSCRIPTION_TICKET: crate::support::generation::SharedGeneration =
    crate::support::generation::SharedGeneration::new();

static SUBSCRIPTION_SENT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// True while a newer set waits to go out. The caller then sends a new set: a room dropped now
/// could be in it.
pub(crate) fn subscription_pending() -> bool {
    SUBSCRIPTION_SENT.load(std::sync::atomic::Ordering::SeqCst) != SUBSCRIPTION_TICKET.current()
}

fn note_subscription_sent(ticket: u64) {
    SUBSCRIPTION_SENT.fetch_max(ticket, std::sync::atomic::Ordering::SeqCst);
}

// Each request replaces the whole set, and only one runs at a time.
static SUBSCRIBING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Take the ticket on the GTK thread, before the request goes to tokio, to keep tickets in set
/// order.
pub(crate) fn subscription_ticket() -> u64 {
    SUBSCRIPTION_TICKET.bump()
}

/// Subscribes sliding sync to exactly `room_ids`, which gives each open room live events and
/// pagination tokens (the room list alone is a snapshot). An empty slice clears. A set older
/// than the newest is skipped: out-of-order requests could drop a new tab's room.
pub(crate) async fn subscribe_to_rooms(
    room_list: Arc<RoomListService>,
    room_ids: Vec<matrix_sdk::ruma::OwnedRoomId>,
    ticket: u64,
) {
    let _one_at_a_time = SUBSCRIBING.lock().await;
    if !SUBSCRIPTION_TICKET.is_current(ticket) {
        return;
    }
    let refs: Vec<&matrix_sdk::ruma::RoomId> = room_ids.iter().map(AsRef::as_ref).collect();
    tracing::debug!(
        rooms = room_ids.len(),
        "subscribing sliding sync to open rooms"
    );
    // Reset and re-add: `set_room_subscriptions` keeps the old set and history needs the 1 to 20
    // increase. The members are fetched again.
    room_list.reset_and_add_room_subscriptions(&refs).await;
    // Runs after the set lands. A removal during the await waits for it and sends a newer set.
    note_subscription_sent(ticket);
    tracing::debug!("sliding-sync room subscription request sent");
}

// An upgraded room leaves the list once its successor is joined. The controller must live as
// long as the stream.
fn every_room(
    room_list: &RoomList,
) -> (
    impl futures_util::Stream<Item = Vec<VectorDiff<RoomListItem>>> + '_,
    RoomListDynamicEntriesController,
) {
    let (stream, controller) = room_list.entries_with_dynamic_adapters(PAGE_SIZE);
    controller.set_filter(Box::new(filters::new_filter_all(vec![
        Box::new(filters::new_filter_non_left()),
        Box::new(filters::new_filter_deduplicate_versions()),
    ])));
    (stream, controller)
}

// Forwards diff batches until the feed drops at the end of the session. A room whose unread
// count falls to zero (a read elsewhere) has its notification closed.
async fn forward_entries(
    room_list_service: Arc<RoomListService>,
    mut windows: UnboundedReceiver<UnboundedSender<Vec<VectorDiff<Room>>>>,
    notif_tx: UnboundedSender<NotifCommand>,
) -> Result<(), SyncError> {
    let room_list = room_list_service.all_rooms().await?;
    let (stream, controller) = every_room(&room_list);

    // The room list sends a `VectorDiff::Set` on each unread or latest-event change. The event
    // cache takes each sync response before the room list does. Counts can move even while
    // every conversation is stopped. `super::heartbeat` watches it.
    let mut seen: HashMap<OwnedRoomId, u64> = HashMap::new();
    let mut invites = InviteArrivals::default();
    let mut calls = crate::domain::call_notice::CallNotices::default();
    let loading = room_list.loading_state();
    pin_mut!(stream);
    let mut sink = super::room_feed::Sink::default();
    loop {
        let diffs = tokio::select! {
            window = windows.recv() => {
                match window {
                    Some(tx) => sink.attach(tx),
                    None => break,
                }
                continue;
            }
            diffs = stream.next() => match diffs {
                Some(diffs) => diffs,
                None => break,
            },
        };
        let diffs: Vec<VectorDiff<Room>> = diffs
            .into_iter()
            .map(|diff| diff.map(RoomListItem::into_inner))
            .collect();
        let changed = rooms_in_diffs(&diffs);
        sink.push(diffs);
        clear_read_rooms(&changed, &mut seen, &notif_tx);
        let loaded = matches!(
            loading.get(),
            matrix_sdk_ui::room_list_service::RoomListLoadingState::Loaded { .. }
        );
        for room in changed {
            let is_invited = room.state() == matrix_sdk::RoomState::Invited;
            if invites.observe(room.room_id(), is_invited, loaded) {
                spawn_notice(&notif_tx, room, |room| async move {
                    notifications::invite_notification(
                        &room,
                        notifications::layout::Layout::current(),
                    )
                    .await
                });
                continue;
            }
            let now_ms = crate::support::time::now_ms();
            let facts = super::calls::call_facts(&room);
            // A ring of the same call has its own notification, with Decline.
            if calls.observe(room.room_id().as_str(), facts, loaded, now_ms)
                && !super::ring::rang_lately(room.room_id(), now_ms)
            {
                spawn_notice(&notif_tx, room, |room| async move {
                    notifications::call_notification(
                        &room,
                        notifications::layout::Layout::current(),
                    )
                    .await
                });
            }
        }
    }

    drop(controller);
    Ok(())
}

fn spawn_notice<F, Fut>(notif_tx: &UnboundedSender<NotifCommand>, room: Room, build: F)
where
    F: FnOnce(Room) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Option<Notification>> + Send + 'static,
{
    let notif_tx = notif_tx.clone();
    crate::support::runtime::spawn_detached(async move {
        if let Some(built) = build(room).await {
            let _ = notif_tx.send(NotifCommand::Show(Box::new(built)));
        }
    });
}

fn clear_read_rooms(
    changed: &[Room],
    seen: &mut HashMap<OwnedRoomId, u64>,
    notif_tx: &UnboundedSender<NotifCommand>,
) {
    for room in changed {
        let count = room.num_unread_notifications();
        if read_elsewhere(seen, room.room_id(), count) {
            let notif_tx = notif_tx.clone();
            let room = room.clone();
            crate::support::runtime::spawn_detached(async move {
                let id = room.room_id().to_owned();
                clear_if_still_read(id, || room.num_unread_notifications(), &notif_tx).await;
            });
        }
    }
}

// A new message first moves the room with its old count, and the new count follows.
const COUNT_SETTLES: Duration = Duration::from_millis(500);

async fn clear_if_still_read(
    room_id: OwnedRoomId,
    unread: impl Fn() -> u64,
    notif_tx: &UnboundedSender<NotifCommand>,
) {
    tokio::time::sleep(COUNT_SETTLES).await;
    if unread() == 0 {
        let _ = notif_tx.send(NotifCommand::Clear(room_id));
    }
}

fn read_elsewhere(
    seen: &mut HashMap<OwnedRoomId, u64>,
    room: &matrix_sdk::ruma::RoomId,
    count: u64,
) -> bool {
    let previous = seen.insert(room.to_owned(), count).unwrap_or(0);
    count == 0 && previous > 0
}

// Before the room list loads, every invite counts as one that waited at sign-in.
#[derive(Default)]
struct InviteArrivals {
    known: std::collections::HashSet<OwnedRoomId>,
}

impl InviteArrivals {
    fn observe(&mut self, room: &matrix_sdk::ruma::RoomId, invited: bool, loaded: bool) -> bool {
        if !invited {
            self.known.remove(room);
            return false;
        }
        self.known.insert(room.to_owned()) && loaded
    }
}

fn rooms_in_diffs(diffs: &[VectorDiff<Room>]) -> Vec<Room> {
    let mut rooms = Vec::new();
    for diff in diffs {
        match diff {
            VectorDiff::Append { values } | VectorDiff::Reset { values } => {
                rooms.extend(values.iter().cloned());
            }
            VectorDiff::PushFront { value }
            | VectorDiff::PushBack { value }
            | VectorDiff::Insert { value, .. }
            | VectorDiff::Set { value, .. } => rooms.push(value.clone()),
            _ => {}
        }
    }
    rooms
}

#[cfg(test)]
mod popup_tests;

#[cfg(test)]
mod invite_tests;

#[cfg(test)]
mod idle_tests;

#[cfg(test)]
mod flap_tests;

#[cfg(test)]
mod every_room_tests;

#[cfg(test)]
mod subscription_tests;

#[cfg(test)]
mod tests {
    #[test]
    fn set_waits_for_newest() {
        let older = super::subscription_ticket();
        let newer = super::subscription_ticket();
        assert!(super::subscription_pending());
        super::note_subscription_sent(older);
        assert!(super::subscription_pending(), "newer set pending");
        super::note_subscription_sent(newer);
        assert!(!super::subscription_pending());
    }

    use matrix_sdk::ruma::events::room::redaction::SyncRoomRedactionEvent;

    #[test]
    fn backlog_sheds_plain_popups() {
        use super::notifications::NoticeKind;
        let plain = NoticeKind::Message { mention: false };
        let long = super::NOTICE_BACKLOG + 1;
        assert!(!super::sheds_show(0, plain));
        assert!(!super::sheds_show(super::NOTICE_BACKLOG, plain));
        assert!(super::sheds_show(long, plain));
        for kept in [
            NoticeKind::Message { mention: true },
            NoticeKind::Call { ring: true },
            NoticeKind::Invite,
            NoticeKind::Removal,
        ] {
            assert!(!super::sheds_show(long, kept), "{kept:?}");
        }
    }

    #[test]
    fn unread_fall_to_zero_fires() {
        use matrix_sdk::ruma::room_id;
        let room = room_id!("!room:example.org");
        let mut seen = std::collections::HashMap::new();
        assert!(!super::read_elsewhere(&mut seen, room, 0), "never unread");
        assert!(!super::read_elsewhere(&mut seen, room, 3));
        assert!(!super::read_elsewhere(&mut seen, room, 2));
        assert!(super::read_elsewhere(&mut seen, room, 0));
        assert!(!super::read_elsewhere(&mut seen, room, 0), "already read");
    }

    #[tokio::test]
    async fn late_count_keeps_notification() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let room = matrix_sdk::ruma::owned_room_id!("!room:example.org");
        super::clear_if_still_read(room.clone(), || 1, &tx).await;
        assert!(rx.try_recv().is_err(), "a new message arrived");
        super::clear_if_still_read(room, || 0, &tx).await;
        assert!(matches!(rx.try_recv(), Ok(super::NotifCommand::Clear(_))));
    }

    fn redaction(json: serde_json::Value) -> SyncRoomRedactionEvent {
        serde_json::from_value(json).expect("a redaction")
    }

    #[test]
    fn redaction_target_either_place() {
        let base = |extra: serde_json::Value| {
            let mut event = serde_json::json!({
                "type": "m.room.redaction",
                "event_id": "$r:example.org",
                "sender": "@alice:example.org",
                "origin_server_ts": 1,
                "content": {},
            });
            for (key, value) in extra.as_object().expect("an object") {
                if key == "content" {
                    event["content"] = value.clone();
                } else {
                    event[key] = value.clone();
                }
            }
            redaction(event)
        };
        let (v10, v11) = (
            matrix_sdk::ruma::room_version_rules::RoomVersionRules::V10.redaction,
            matrix_sdk::ruma::room_version_rules::RoomVersionRules::V11.redaction,
        );
        let id = |event: &SyncRoomRedactionEvent, rules| {
            super::redacted_id(event, rules).map(|id| id.as_str().to_owned())
        };
        let new = base(serde_json::json!({ "content": { "redacts": "$new:example.org" } }));
        assert_eq!(id(&new, Some(&v11)).as_deref(), Some("$new:example.org"));
        assert_eq!(id(&new, None).as_deref(), Some("$new:example.org"));
        let old = base(serde_json::json!({ "redacts": "$old:example.org" }));
        assert_eq!(id(&old, Some(&v10)).as_deref(), Some("$old:example.org"));
        // Before version 11 the content is free: the top level wins.
        let forged = base(serde_json::json!({
            "redacts": "$own:example.org",
            "content": { "redacts": "$victim:example.org" },
        }));
        assert_eq!(id(&forged, Some(&v10)).as_deref(), Some("$own:example.org"));
        assert_eq!(id(&forged, None).as_deref(), Some("$own:example.org"));
    }
}
