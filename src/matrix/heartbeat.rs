//! Sync heartbeat and a watchdog that restarts sync after it goes quiet while `Running`.
//! Beats come from `subscribe_to_all_room_updates` and the encryption connection's broadcast.

use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use matrix_sdk::sync::RoomUpdates;
use matrix_sdk_ui::sync_service::{State, SyncService};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::broadcast::Receiver;

// Quiet this long while `Running` means a wedged sync (five poll timeouts).
const QUIET_LIMIT: Duration = Duration::from_secs(300);
const CHECK_EVERY: Duration = Duration::from_secs(60);
const RESTART_TRIES: u32 = 3;
const RESTART_GAP: Duration = Duration::from_secs(2);
// Quiet limit when the window returns or the network recovers, where a suspend cut the sync.
// 1.5 polls leaves room for a request in flight.
const RESUME_LIMIT: Duration = Duration::from_secs(90);

// An `Idle` within this window of a `restart` stop is that stop, so the state watcher must not
// restart again.
const OWN_STOP_WINDOW: Duration = Duration::from_secs(30);

static LAST_OWN_STOP: Mutex<Option<std::time::Instant>> = Mutex::new(None);

fn is_own_stop(stopped: Option<std::time::Instant>, now: std::time::Instant) -> bool {
    stopped.is_some_and(|at| now.saturating_duration_since(at) < OWN_STOP_WINDOW)
}

pub(crate) fn stopped_lately() -> bool {
    is_own_stop(
        *crate::support::locks::lock(&LAST_OWN_STOP),
        std::time::Instant::now(),
    )
}

static CURRENT: Mutex<Option<Pulse>> = Mutex::new(None);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    // Answered within the limit, or not running (the flap detector owns that case).
    Wait,
    Restart,
}

fn verdict(running: bool, quiet_for: Duration, limit: Duration) -> Verdict {
    if running && quiet_for >= limit {
        Verdict::Restart
    } else {
        Verdict::Wait
    }
}

// Counts suspend. On macOS `CLOCK_MONOTONIC` does too, while `Instant` there stops.
#[cfg(target_os = "macos")]
const CLOCK: libc::clockid_t = libc::CLOCK_MONOTONIC;
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
const CLOCK: libc::clockid_t = libc::CLOCK_BOOTTIME;

// Time since boot, suspend included. `Instant` stops in suspend, so a poll killed by suspend
// looked fresh.
#[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "macos"))]
fn since_boot() -> Duration {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: clock_gettime writes one timespec through a pointer to a local.
    let ok = unsafe { libc::clock_gettime(CLOCK, &raw mut now) } == 0;
    if !ok {
        return Duration::ZERO;
    }
    Duration::new(
        u64::try_from(now.tv_sec).unwrap_or(0),
        u32::try_from(now.tv_nsec).unwrap_or(0),
    )
}

// Time since the first call. On Windows `Instant` counts sleep.
#[cfg(not(any(target_os = "linux", target_os = "freebsd", target_os = "macos")))]
fn since_boot() -> Duration {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed()
}

#[derive(Clone)]
struct Pulse(Arc<Mutex<Duration>>);

impl Pulse {
    fn new(now: Duration) -> Self {
        Self(Arc::new(Mutex::new(now)))
    }

    fn beat(&self, now: Duration) {
        *crate::support::locks::lock(&self.0) = now;
    }

    fn quiet_for(&self, now: Duration) -> Duration {
        now.saturating_sub(*crate::support::locks::lock(&self.0))
    }
}

/// Starts the listener and the watchdog for the session's life. Neither holds the client or the
/// service, so an ended session frees both.
pub(super) fn start(responses: Receiver<RoomUpdates>, sync_service: &Arc<SyncService>) {
    let pulse = Pulse::new(since_boot());
    *crate::support::locks::lock(&CURRENT) = Some(pulse.clone());
    crate::support::runtime::spawn_detached(listen(responses, pulse.clone()));
    crate::support::runtime::spawn_detached(watch(Arc::downgrade(sync_service), pulse));
}

// Empty poll answers arrive about every 30 s and would flood the log.
fn carried_something(events: usize, left: usize, invited: usize) -> bool {
    events > 0 || left > 0 || invited > 0
}

async fn listen(mut responses: Receiver<RoomUpdates>, pulse: Pulse) {
    loop {
        match responses.recv().await {
            Ok(updates) => {
                crate::support::metrics::reach(crate::support::metrics::Mark::FirstSync);
                pulse.beat(since_boot());
                let events: usize = updates
                    .joined
                    .values()
                    .map(|update| update.timeline.events.len())
                    .sum();
                if carried_something(events, updates.left.len(), updates.invited.len()) {
                    tracing::debug!(
                        joined = updates.joined.len(),
                        events,
                        left = updates.left.len(),
                        invited = updates.invited.len(),
                        "sync response"
                    );
                }
            }
            // Only the count is lost. The event cache empties each room when it lags. Log it.
            Err(RecvError::Lagged(missed)) => {
                pulse.beat(since_boot());
                tracing::warn!(missed, "sync listener fell behind; responses missed");
            }
            Err(RecvError::Closed) => {
                tracing::warn!("sync response feed closed");
                break;
            }
        }
    }
}

async fn watch(sync_service: Weak<SyncService>, pulse: Pulse) {
    loop {
        tokio::time::sleep(CHECK_EVERY).await;
        let (Some(sync_service), true) = (sync_service.upgrade(), crate::matrix::session_active())
        else {
            break;
        };
        let state = sync_service.state().get();
        let quiet_for = pulse.quiet_for(since_boot());
        if verdict(matches!(state, State::Running), quiet_for, QUIET_LIMIT) == Verdict::Restart {
            tracing::warn!(
                quiet_for = quiet_for.as_secs(),
                "sync reports running but got no answer; restarting"
            );
            restart(&*sync_service).await;
            pulse.beat(since_boot());
        }
    }
}

/// Restarts sync after quiet longer than [`RESUME_LIMIT`] and returns whether it started. A
/// suspend cuts the long poll's connection, but the service still says `Running`.
pub(crate) async fn wake(sync_service: &SyncService) -> bool {
    let pulse = crate::support::locks::lock(&CURRENT).clone();
    let Some(pulse) = pulse else {
        return false;
    };
    let quiet_for = pulse.quiet_for(since_boot());
    let running = matches!(sync_service.state().get(), State::Running);
    if verdict(running, quiet_for, RESUME_LIMIT) != Verdict::Restart {
        return false;
    }
    tracing::info!(
        quiet_for = quiet_for.as_secs(),
        "window back after long quiet period; restarting sync"
    );
    let started = restart(sync_service).await;
    pulse.beat(since_boot());
    started
}

pub(crate) trait SyncControl: Sync {
    fn stop(&self) -> impl std::future::Future<Output = ()> + Send;
    fn start(&self) -> impl std::future::Future<Output = ()> + Send;
    fn running(&self) -> bool;
}

impl SyncControl for SyncService {
    fn stop(&self) -> impl std::future::Future<Output = ()> + Send {
        SyncService::stop(self)
    }

    fn start(&self) -> impl std::future::Future<Output = ()> + Send {
        SyncService::start(self)
    }

    fn running(&self) -> bool {
        matches!(self.state().get(), State::Running)
    }
}

// Serializes restarts. The watchdog, state watcher and Reconnect can ask at once.
static RESTARTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Stops then starts the service, checking each call: `stop` returns at once in a terminal state,
/// `start` while running. A call that waited on another restart keeps that sync, and an ended
/// session returns `false` with no start.
pub(crate) async fn restart(sync_service: &impl SyncControl) -> bool {
    let session = crate::matrix::current_session_generation();
    let (_one, waited) = match RESTARTING.try_lock() {
        Ok(guard) => (guard, false),
        Err(_) => (RESTARTING.lock().await, true),
    };
    if waited && sync_service.running() {
        return true;
    }
    for attempt in 1..=RESTART_TRIES {
        if crate::matrix::current_session_generation() != session {
            return false;
        }
        *crate::support::locks::lock(&LAST_OWN_STOP) = Some(std::time::Instant::now());
        sync_service.stop().await;
        // A sign-out during the stop leaves the old service stopped.
        if crate::matrix::current_session_generation() != session {
            return false;
        }
        sync_service.start().await;
        if sync_service.running() {
            tracing::info!(attempt, "sync restarted");
            return true;
        }
        tracing::warn!(attempt, "sync failed to restart");
        tokio::time::sleep(RESTART_GAP).await;
    }
    false
}

/// Retries after `next_pause()` before each round and returns `false` once `alive()` reports the
/// session ended.
pub(crate) async fn restart_until_running(
    sync_service: &impl SyncControl,
    mut next_pause: impl FnMut() -> Duration + Send,
    alive: impl Fn() -> bool + Send,
) -> bool {
    loop {
        if !pause_while(next_pause(), &alive).await {
            return false;
        }
        // Reconnect or the state watcher may have restarted it during the pause.
        if sync_service.running() || restart(sync_service).await {
            return true;
        }
    }
}

const ALIVE_CHECK: Duration = Duration::from_secs(1);

// Sleeps `pause` and returns `false` early once `alive` is false. A 300 s pause must not outlive
// its session.
async fn pause_while(pause: Duration, alive: &impl Fn() -> bool) -> bool {
    let end = tokio::time::Instant::now() + pause;
    loop {
        let left = end.saturating_duration_since(tokio::time::Instant::now());
        tokio::time::sleep(left.min(ALIVE_CHECK)).await;
        if !alive() {
            return false;
        }
        if left <= ALIVE_CHECK {
            return true;
        }
    }
}

pub(super) fn state_name(state: &matrix_sdk_ui::sync_service::State) -> &'static str {
    use matrix_sdk_ui::sync_service::State;
    match state {
        State::Idle => "idle",
        State::Running => "running",
        State::Offline => "offline",
        State::Terminated => "terminated",
        State::Error(_) => "error",
    }
}

#[cfg(test)]
mod tests {
    use super::{
        carried_something, restart, restart_until_running, since_boot, verdict, Pulse, SyncControl,
        Verdict, QUIET_LIMIT, RESTART_TRIES, RESUME_LIMIT,
    };
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::time::Duration;

    #[test]
    fn empty_response_not_logged() {
        assert!(!carried_something(0, 0, 0));
    }

    #[test]
    fn response_with_changes_is_logged() {
        assert!(carried_something(1, 0, 0));
        assert!(carried_something(0, 1, 0));
        assert!(carried_something(0, 0, 1));
    }

    #[test]
    fn idle_after_stop_is_ours() {
        use super::{is_own_stop, OWN_STOP_WINDOW};
        let now = std::time::Instant::now();
        let stop = now.checked_sub(Duration::from_secs(1));
        assert!(is_own_stop(stop, now));
        let old = now.checked_sub(OWN_STOP_WINDOW + Duration::from_secs(1));
        assert!(!is_own_stop(old, now));
        assert!(!is_own_stop(None, now));
    }

    #[cfg(unix)]
    #[test]
    fn pulse_clock_counts_from_boot() {
        let mut monotonic = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: clock_gettime writes one timespec through a pointer to a local.
        assert_eq!(
            unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &raw mut monotonic) },
            0
        );
        let first = since_boot();
        assert!(first.as_secs() >= u64::try_from(monotonic.tv_sec).unwrap());
        assert!(since_boot() >= first);
    }

    #[test]
    fn stopped_service_waits_even_when_quiet() {
        assert_eq!(
            verdict(false, Duration::from_secs(3_600), QUIET_LIMIT),
            Verdict::Wait
        );
    }

    #[test]
    fn recent_response_gets_no_restart() {
        assert_eq!(
            verdict(true, Duration::from_secs(61), QUIET_LIMIT),
            Verdict::Wait
        );
    }

    #[test]
    fn silent_running_service_restarts() {
        assert_eq!(verdict(true, QUIET_LIMIT, QUIET_LIMIT), Verdict::Restart);
        assert_eq!(
            verdict(true, QUIET_LIMIT + Duration::from_secs(1), QUIET_LIMIT),
            Verdict::Restart
        );
    }

    #[test]
    fn beat_clears_quiet() {
        let start = since_boot();
        let pulse = Pulse::new(start);
        let later = start + Duration::from_secs(600);
        assert_eq!(pulse.quiet_for(later), Duration::from_secs(600));
        pulse.beat(later);
        assert_eq!(pulse.quiet_for(later), Duration::ZERO);
    }

    #[test]
    fn clock_going_back_no_quiet() {
        let start = since_boot();
        let pulse = Pulse::new(start + Duration::from_secs(60));
        assert_eq!(pulse.quiet_for(start), Duration::ZERO);
    }

    #[test]
    fn long_quiet_return_restarts() {
        assert!(RESUME_LIMIT < QUIET_LIMIT);
        assert_eq!(
            verdict(true, Duration::from_secs(60), RESUME_LIMIT),
            Verdict::Wait
        );
        assert_eq!(
            verdict(true, Duration::from_secs(600), RESUME_LIMIT),
            Verdict::Restart
        );
    }

    // A sync service that fails its first `failing` starts. Each stop takes a second.
    #[derive(Default)]
    struct FakeSync {
        failing: AtomicU32,
        stops: AtomicU32,
        starts: AtomicU32,
        running: AtomicBool,
    }

    impl FakeSync {
        fn failing(starts: u32) -> Self {
            let fake = Self::default();
            fake.failing.store(starts, Ordering::SeqCst);
            fake
        }
    }

    impl SyncControl for FakeSync {
        async fn stop(&self) {
            self.running.store(false, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_secs(1)).await;
            self.stops.fetch_add(1, Ordering::SeqCst);
        }

        fn start(&self) -> impl std::future::Future<Output = ()> + Send {
            self.starts.fetch_add(1, Ordering::SeqCst);
            let left = self.failing.load(Ordering::SeqCst);
            if left > 0 {
                self.failing.store(left - 1, Ordering::SeqCst);
            } else {
                self.running.store(true, Ordering::SeqCst);
            }
            std::future::ready(())
        }

        fn running(&self) -> bool {
            self.running.load(Ordering::SeqCst)
        }
    }

    #[tokio::test(start_paused = true)]
    async fn restart_after_sign_out_noop() {
        let sync = FakeSync::default();
        let held = super::RESTARTING.lock().await;
        let (restarted, ()) = tokio::join!(restart(&sync), async move {
            tokio::task::yield_now().await;
            crate::matrix::retire_session_generation();
            drop(held);
        });
        assert!(!restarted);
        assert_eq!(sync.starts.load(Ordering::SeqCst), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn concurrent_restarts_stop_once() {
        let sync = FakeSync::default();
        let (first, second) = tokio::join!(restart(&sync), restart(&sync));
        assert!(first && second);
        assert_eq!(sync.stops.load(Ordering::SeqCst), 1, "second waits");
    }

    #[tokio::test(start_paused = true)]
    async fn restart_after_failure_retries() {
        let sync = FakeSync::failing(RESTART_TRIES);
        assert!(!restart(&sync).await);
        assert!(restart(&sync).await);
    }

    #[tokio::test(start_paused = true)]
    async fn failed_restart_retried_until_sync() {
        let sync = FakeSync::failing(RESTART_TRIES + 1);
        let mut pauses = 0;
        let running = restart_until_running(
            &sync,
            || {
                pauses += 1;
                Duration::from_secs(2)
            },
            || true,
        )
        .await;
        assert!(running);
        assert_eq!(pauses, 2);
        assert_eq!(sync.starts.load(Ordering::SeqCst), RESTART_TRIES + 2);
    }

    #[tokio::test(start_paused = true)]
    async fn retries_end_with_session() {
        let sync = FakeSync::failing(u32::MAX);
        let mut rounds = 0;
        let alive = std::sync::atomic::AtomicU32::new(2);
        let running = restart_until_running(
            &sync,
            || {
                rounds += 1;
                Duration::from_millis(500)
            },
            || alive.fetch_sub(1, Ordering::SeqCst) > 0,
        )
        .await;
        assert!(!running);
        assert_eq!(rounds, 3, "2 rounds, then gone");
    }

    #[tokio::test(start_paused = true)]
    async fn failed_round_then_running_skips_restart() {
        let sync = FakeSync::failing(RESTART_TRIES);
        let running = restart_until_running(
            &sync,
            || {
                if sync.stops.load(Ordering::SeqCst) > 0 {
                    sync.running.store(true, Ordering::SeqCst);
                }
                Duration::from_secs(2)
            },
            || true,
        )
        .await;
        assert!(running);
        assert_eq!(sync.stops.load(Ordering::SeqCst), RESTART_TRIES);
    }

    #[tokio::test(start_paused = true)]
    async fn long_pause_ends_with_session() {
        let sync = FakeSync::failing(u32::MAX);
        let start = tokio::time::Instant::now();
        let alive = || start.elapsed() < Duration::from_secs(5);
        let running = restart_until_running(&sync, || Duration::from_secs(300), alive).await;
        assert!(!running);
        assert!(start.elapsed() <= Duration::from_secs(6));
        assert_eq!(sync.starts.load(Ordering::SeqCst), 0, "nothing restarted");
    }
}
