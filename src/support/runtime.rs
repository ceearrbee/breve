//! The tokio runtime and its bridge to the glib main loop. [`spawn_tokio`] runs SDK work on
//! the runtime and returns the result to the GTK thread.

use std::future::Future;
use std::sync::OnceLock;

use tokio::runtime::Runtime;
use tokio::sync::Semaphore;

// Each decode holds a full-size buffer, and one core stays free for the GTK thread.
fn decode_permits(cpus: usize) -> usize {
    cpus.saturating_sub(1).clamp(1, 3)
}

fn cpus() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from)
}

fn decodes() -> &'static Semaphore {
    static DECODES: OnceLock<Semaphore> = OnceLock::new();
    DECODES.get_or_init(|| Semaphore::new(decode_permits(cpus())))
}

// Nice value of the tokio threads. It lets the GTK thread win a busy core.
#[cfg(target_os = "linux")]
const WORKER_NICE: libc::c_int = 5;

// On Linux a nice value is per thread, so this lowers only the calling thread.
fn lower_thread_priority() {
    #[cfg(target_os = "linux")]
    // SAFETY: setpriority takes no pointer, and who 0 is the calling thread on Linux.
    if unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, WORKER_NICE) } != 0 {
        let error = std::io::Error::last_os_error();
        tracing::debug!(%error, "failed to lower worker thread priority");
    }
}

/// Room for the deepest HTML tree one event can hold. Only touched pages take memory.
pub(crate) const WORKER_STACK: usize = 16 * 1024 * 1024;

// Sync and network work waits on I/O; 2 to 4 workers are enough.
fn worker_count(cpus: usize) -> usize {
    cpus.clamp(2, 4)
}

#[cfg(test)]
pub(crate) fn block_on_worker<T: Send + 'static>(
    fut: impl Future<Output = T> + Send + 'static,
) -> T {
    runtime().block_on(async move { runtime().spawn(fut).await.expect("the task ends") })
}

// Separate runtime for the glycin loaders. glycin spawns its processes on blocking threads,
// and a caller that waits on it may hold the last one of [`runtime`].
fn loader_runtime() -> Option<&'static Runtime> {
    static LOADERS: OnceLock<Option<Runtime>> = OnceLock::new();
    LOADERS
        .get_or_init(|| {
            let built = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .worker_threads(1)
                .max_blocking_threads(4)
                .thread_name("loader")
                .on_thread_start(lower_thread_priority)
                .build();
            match built {
                Ok(runtime) => Some(runtime),
                Err(error) => {
                    tracing::error!(%error, "no runtime for picture loaders");
                    None
                }
            }
        })
        .as_ref()
}

/// Waits for `fut` on the loader runtime. Call from a blocking thread (a decode worker or a
/// gio blocking task). It panics on a runtime worker.
pub(crate) fn block_on_loader<T>(fut: impl Future<Output = Option<T>>) -> Option<T> {
    loader_runtime()?.handle().block_on(fut)
}

/// Runs `fut` on the loader runtime. `None` if it panicked.
pub(crate) async fn spawn_loader<F, T>(fut: F) -> Option<T>
where
    F: Future<Output = Option<T>> + Send + 'static,
    T: Send + 'static,
{
    match loader_runtime()?.spawn(fut).await {
        Ok(value) => value,
        Err(error) => {
            let error = join_failure(&error);
            tracing::error!(%error, "picture loader task failed");
            None
        }
    }
}

/// Waits at most `limit` for `fut` on the runtime, from the GTK thread after the main loop
/// has stopped at quit. `None` on timeout.
pub(crate) fn wait_at_quit<T: Send + 'static>(
    fut: impl Future<Output = Result<T, tokio::sync::oneshot::error::RecvError>> + Send + 'static,
    limit: std::time::Duration,
) -> Option<T> {
    // `timeout` takes the current runtime's timer when it is built, so build it inside
    // `block_on`. The GTK thread has no runtime context.
    runtime()
        .block_on(async move { tokio::time::timeout(limit, fut).await })
        .ok()
        .and_then(Result::ok)
}

/// Gives the calling thread the context of the runtime while the guard lives. The GTK thread holds
/// it for the whole run. A tokio timer, or the drop of a store that frees its connections on the
/// blocking pool, then finds the runtime there. `block_on` still works: this enters no
/// runtime.
pub(crate) fn enter_main() -> tokio::runtime::EnterGuard<'static> {
    runtime().enter()
}

#[expect(clippy::expect_used, reason = "build invariant")]
fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(worker_count(cpus()))
            .on_thread_start(lower_thread_priority)
            // ruma-html and the SDK's sanitizer walk and drop a tree recursively. One event of
            // 64 KB nests up to 16 000 levels.
            .thread_stack_size(WORKER_STACK)
            // glibc keeps an arena per thread. Decodes queue on DECODES.
            .max_blocking_threads(8)
            .build()
            .expect("failed to create the tokio runtime")
    })
}

/// A task that panicked or was stopped. The user has already been told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a background task panicked")]
pub(crate) struct Panicked;

/// Runs `fut` on the tokio runtime and awaits it from the glib main loop. `Err` if the task
/// panicked, so the caller can clear its state. Dropping the caller stops the task.
pub(crate) async fn spawn_tokio<F, T>(fut: F) -> Result<T, Panicked>
where
    F: Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    let task = tokio_util::task::AbortOnDropHandle::new(runtime().spawn(fut));
    task.await.map_err(|error| stopped(&error))
}

/// [`spawn_tokio`] for work that must finish once started, such as a keyring write and the
/// stores it names. Dropping the caller leaves the task running.
pub(crate) async fn spawn_tokio_to_end<F, T>(fut: F) -> Result<T, Panicked>
where
    F: Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    runtime().spawn(fut).await.map_err(|error| stopped(&error))
}

/// [`spawn_tokio`] for work that returns a `Result`. A panic becomes the error and runs the
/// caller's error path to clear its state.
pub(crate) fn spawn_tokio_try<F, T, E>(fut: F) -> impl Future<Output = Result<T, E>>
where
    F: Future<Output = Result<T, E>> + Send + 'static,
    T: Send + 'static,
    E: From<Panicked> + Send + 'static,
{
    use futures_util::FutureExt;
    // Stores the work once, in `spawn_tokio`'s future. An async fn would store it twice.
    spawn_tokio(fut).map(|ended| ended.map_err(E::from).flatten())
}

impl From<Panicked> for matrix_sdk::Error {
    fn from(panicked: Panicked) -> Self {
        Self::UnknownError(Box::new(panicked))
    }
}

from_panicked!(String, |panicked| panicked.to_string());

/// Turns a failed task into an error without the panic payload, which can hold message
/// text. The panic hook logs it redacted.
pub(crate) fn join_failure(error: &tokio::task::JoinError) -> std::io::Error {
    std::io::Error::other(if error.is_panic() {
        "the task panicked"
    } else {
        "the task was stopped"
    })
}

// Logs a failed task and tells the user. A panic must not unwind into a glib
// callback, where it aborts the process.
fn stopped(error: &tokio::task::JoinError) -> Panicked {
    let error = join_failure(error);
    tracing::error!(%error, "background task failed");
    toast_stopped();
    Panicked
}

fn toast_stopped() {
    use gtk::prelude::*;

    if !glib::MainContext::default().is_owner() {
        return;
    }
    thread_local! {
        static LAST: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
    }
    let now = std::time::Instant::now();
    let window = gtk::gio::Application::default()
        .and_downcast::<gtk::Application>()
        .and_then(|app| app.active_window());
    if let Some(window) = window.filter(|_| LAST.with(|last| toast_due(last.get(), now))) {
        LAST.with(|last| last.set(Some(now)));
        crate::support::widgets::toast_near(
            &window,
            &gettextrs::gettext("Action stopped due to an error. See the log for details."),
        );
    }
}

// Failing tasks in a loop (one per avatar, say) show one toast. A manual retry comes
// later than this interval and toasts again.
const TOAST_INTERVAL: std::time::Duration = std::time::Duration::from_secs(2);

fn toast_due(last: Option<std::time::Instant>, now: std::time::Instant) -> bool {
    last.is_none_or(|last| now.duration_since(last) >= TOAST_INTERVAL)
}

/// Runs CPU-bound work (image decode, say) on the blocking pool, keeping the GTK thread free.
/// `Err` if `f` panicked. Work that has started runs to its end.
pub(crate) async fn spawn_blocking_tokio<F, T>(f: F) -> Result<T, Panicked>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    runtime()
        .spawn_blocking(f)
        .await
        .map_err(|error| stopped(&error))
}

/// [`spawn_blocking_tokio`] for an image decode, at most [`decode_permits`] at once. The
/// closure holds the permit, so a dropped caller never frees it early.
pub(crate) async fn spawn_decode<F, T>(f: F) -> Result<T, Panicked>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    // DECODES is never closed, so the permit is always there.
    let permit = decodes().acquire().await.ok();
    spawn_blocking_tokio(move || {
        let _permit = permit;
        f()
    })
    .await
}

pub(crate) fn spawn_detached<F>(fut: F)
where
    F: Future<Output = ()> + Send + 'static,
{
    runtime().spawn(fut);
}

pub(crate) fn spawn_abortable<F>(fut: F) -> tokio::task::AbortHandle
where
    F: Future<Output = ()> + Send + 'static,
{
    runtime().spawn(fut).abort_handle()
}

/// Awaits `next`, or returns `None` once the receiver of `tx` is gone. A watch loop then ends
/// with its view instead of at the next event, which can come hours later or never.
pub(crate) async fn unless_closed<T, U>(
    tx: &tokio::sync::mpsc::UnboundedSender<U>,
    next: impl Future<Output = T>,
) -> Option<T> {
    tokio::select! {
        () = tx.closed() => None,
        value = next => Some(value),
    }
}

/// Merges `first` and every batch waiting in `receiver` behind it, in order, into one batch.
/// A burst of diffs then costs one apply on the GTK thread.
pub(crate) fn with_waiting<T>(
    mut first: Vec<T>,
    receiver: &mut tokio::sync::mpsc::UnboundedReceiver<Vec<T>>,
) -> Vec<T> {
    while let Ok(next) = receiver.try_recv() {
        first.extend(next);
    }
    first
}

/// Upgrades `owner` per value, doesn't hold it while waiting, and ends when either side drops.
pub(crate) fn drive<W, T, F>(
    owner: &W,
    opener: F,
    mut apply: impl FnMut(&W, T) + 'static,
) -> glib::JoinHandle<()>
where
    W: glib::object::ObjectType,
    T: Send + 'static,
    F: Future<Output = tokio::sync::mpsc::UnboundedReceiver<T>> + Send + 'static,
{
    use glib::prelude::ObjectExt;
    let weak = owner.downgrade();
    glib::spawn_future_local(async move {
        let Ok(mut receiver) = spawn_tokio(opener).await else {
            return;
        };
        while let Some(value) = receiver.recv().await {
            let Some(owner) = weak.upgrade() else {
                break;
            };
            apply(&owner, value);
        }
    })
}

// Longest [`yield_to_main`] waits, for a slow renderer whose frames leave no idle time.
const YIELD_AT_MOST: std::time::Duration = std::time::Duration::from_millis(50);

/// Waits until the GTK main loop is idle, or [`YIELD_AT_MOST`]. A tokio receive outside tokio
/// has no budget. A receive loop on the GTK thread awaits this after each apply to let input
/// and drawing run.
pub(crate) async fn yield_to_main() {
    let idle =
        glib::timeout_future_with_priority(glib::Priority::DEFAULT_IDLE, std::time::Duration::ZERO);
    let bound = glib::timeout_future(YIELD_AT_MOST);
    futures_util::future::select(idle, bound).await;
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::{
        block_on_worker, cpus, decode_permits, enter_main, join_failure, runtime,
        spawn_blocking_tokio, spawn_decode, spawn_detached, spawn_tokio, toast_due, wait_at_quit,
        worker_count, Panicked, TOAST_INTERVAL,
    };

    #[test]
    fn worker_count_follows_cores() {
        for (cpus, workers) in [(1, 2), (2, 2), (3, 3), (4, 4), (24, 4)] {
            assert_eq!(worker_count(cpus), workers, "{cpus} cores");
        }
    }

    #[test]
    fn decode_permits_leave_one_core() {
        for (cpus, permits) in [(0, 1), (1, 1), (2, 1), (3, 2), (4, 3), (24, 3)] {
            assert_eq!(decode_permits(cpus), permits, "{cpus} cores");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn worker_runs_at_lower_priority() {
        let ctx = glib::MainContext::new();
        let nice = ctx
            .block_on(spawn_blocking_tokio(|| {
                // SAFETY: getpriority reads the nice value of this thread only.
                unsafe {
                    let tid = libc::id_t::try_from(libc::gettid()).unwrap_or(0);
                    libc::getpriority(libc::PRIO_PROCESS, tid)
                }
            }))
            .expect("the work ends");
        assert!(nice >= super::WORKER_NICE, "nice {nice}");
    }

    #[test]
    fn runtime_starts_bounded_worker_count() {
        let cpus = std::thread::available_parallelism().map_or(1, usize::from);
        assert_eq!(runtime().metrics().num_workers(), worker_count(cpus));
    }

    #[test]
    fn decodes_capped_at_permit_count() {
        static RUNNING: AtomicUsize = AtomicUsize::new(0);
        static PEAK: AtomicUsize = AtomicUsize::new(0);
        let ctx = glib::MainContext::new();
        let permits = decode_permits(cpus());
        let runs = (0..permits * 3).map(|_| {
            spawn_decode(|| {
                let now = RUNNING.fetch_add(1, Ordering::SeqCst) + 1;
                PEAK.fetch_max(now, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(30));
                RUNNING.fetch_sub(1, Ordering::SeqCst);
            })
        });
        ctx.block_on(futures_util::future::join_all(runs));
        assert_eq!(PEAK.load(Ordering::SeqCst), permits);
    }

    // The `Display` of a `JoinError` carries the panic payload, which can hold message text.
    #[test]
    fn failed_task_hides_panic_text() {
        let failed = runtime().block_on(async {
            runtime()
                .spawn(async { std::panic::panic_any(String::from("secret body")) })
                .await
                .expect_err("the task panics")
        });
        let words = join_failure(&failed).to_string();
        assert!(!words.contains("secret"), "{words}");
        assert!(words.contains("panicked"), "{words}");
    }

    #[test]
    fn bridge_round_trips_value() {
        let ctx = glib::MainContext::new();
        let result = ctx.block_on(spawn_tokio(async { 19 + 23 }));
        assert_eq!(result, Ok(42));
    }

    #[test]
    fn blocking_work_leaves_caller_thread() {
        let caller = std::thread::current().id();
        let ctx = glib::MainContext::new();
        let (value, worker) = ctx
            .block_on(spawn_blocking_tokio(move || {
                (19 + 23, std::thread::current().id())
            }))
            .expect("the work ends");
        assert_eq!(value, 42);
        assert_ne!(worker, caller, "runs off the caller");
    }

    // A panic in SDK code on remote data must not abort the process or leave a caller waiting.
    #[test]
    fn panicked_task_returns_error() {
        let ctx = glib::MainContext::new();
        let limit = Duration::from_secs(5);
        let ended = ctx.block_on(glib::future_with_timeout(
            limit,
            spawn_tokio(async { panic!("remote data broke a task") }),
        ));
        assert_eq!(ended, Ok(Err::<(), _>(Panicked)));
        let ended = ctx.block_on(glib::future_with_timeout(
            limit,
            spawn_blocking_tokio(|| panic!("a decode broke")),
        ));
        assert_eq!(ended, Ok(Err::<(), _>(Panicked)));
        let ended = ctx.block_on(glib::future_with_timeout(
            limit,
            spawn_decode(|| panic!("a decode broke")),
        ));
        assert_eq!(ended, Ok(Err::<(), _>(Panicked)));
    }

    #[test]
    fn panic_reaches_result_error() {
        let ctx = glib::MainContext::new();
        let ended: Result<u8, String> =
            ctx.block_on(super::spawn_tokio_try(async { panic!("a test panic") }));
        assert_eq!(ended, Err(Panicked.to_string()));
        let ended: Result<u8, String> =
            ctx.block_on(super::spawn_tokio_try(async { Err("refused".to_owned()) }));
        assert_eq!(ended, Err("refused".to_owned()));
        let ended: Result<u8, String> = ctx.block_on(super::spawn_tokio_try(async { Ok(3) }));
        assert_eq!(ended, Ok(3));
    }

    #[test]
    fn dropped_caller_stops_task() {
        static FINISHED: AtomicUsize = AtomicUsize::new(0);
        let ctx = glib::MainContext::new();
        let waited = ctx.block_on(glib::future_with_timeout(
            Duration::from_millis(20),
            spawn_tokio(async {
                tokio::time::sleep(Duration::from_millis(200)).await;
                FINISHED.fetch_add(1, Ordering::SeqCst);
            }),
        ));
        assert!(waited.is_err(), "timeout drops caller");
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(FINISHED.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn stopped_tasks_toast_once() {
        let start = std::time::Instant::now();
        assert!(toast_due(None, start));
        assert!(!toast_due(Some(start), start + Duration::from_millis(500)));
        assert!(toast_due(Some(start), start + TOAST_INTERVAL));
    }

    #[test]
    fn spawn_detached_completes() {
        let (tx, rx) = mpsc::channel();
        spawn_detached(async move {
            tx.send(42).expect("receiver alive");
        });
        let got = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("detached task ran");
        assert_eq!(got, 42);
    }

    #[test]
    fn yield_runs_waiting_sources() {
        let context = glib::MainContext::new();
        let order = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        context
            .with_thread_default(|| {
                let (first, second) = (order.clone(), order.clone());
                // Stands in for drawing, which runs between default and idle priority.
                glib::idle_source_new(None, glib::Priority::HIGH_IDLE, move || {
                    first.lock().expect("the order").push("idle");
                    glib::ControlFlow::Break
                })
                .attach(Some(&context));
                context.block_on(async move {
                    super::yield_to_main().await;
                    second.lock().expect("the order").push("after the yield");
                });
            })
            .expect("the context");
        assert_eq!(
            *order.lock().expect("the order"),
            ["idle", "after the yield"]
        );
    }

    #[test]
    fn batches_join_in_order() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        tx.send(vec![3, 4]).expect("send");
        tx.send(vec![5]).expect("send");
        assert_eq!(
            super::with_waiting(vec![1, 2], &mut rx),
            vec![1, 2, 3, 4, 5]
        );
        assert!(rx.try_recv().is_err());
        assert_eq!(super::with_waiting(vec![9], &mut rx), vec![9]);
    }

    #[test]
    fn watch_loop_ends_on_drop() {
        let (source, mut updates) = tokio::sync::broadcast::channel::<u8>(4);
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<u8>();
        let (ended, ended_rx) = mpsc::channel();
        spawn_detached(async move {
            while let Some(Ok(update)) = super::unless_closed(&tx, updates.recv()).await {
                if tx.send(update).is_err() {
                    break;
                }
            }
            ended.send(()).ok();
        });
        drop(rx);
        ended_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("the loop outlived its receiver");
        drop(source);
    }

    #[test]
    fn wait_at_quit_outside_runtime() {
        let (tx, rx) = tokio::sync::oneshot::channel();
        tx.send(7).ok();
        assert_eq!(wait_at_quit(rx, Duration::from_secs(1)), Some(7));
    }

    #[test]
    fn main_store_drop_no_panic() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = dir.path().to_owned();
        let store = block_on_worker(async move {
            matrix_sdk::SqliteStateStore::open(path, None)
                .await
                .expect("the store opens")
        });
        // The pool frees each connection on the blocking pool of the current runtime.
        let dropped = std::thread::spawn(move || {
            let _main = enter_main();
            drop(store);
        })
        .join();
        assert!(dropped.is_ok(), "drop must not panic");
    }

    #[test]
    fn wait_at_quit_main_context() {
        std::thread::spawn(|| {
            let _main = enter_main();
            let (tx, rx) = tokio::sync::oneshot::channel();
            tx.send(3).ok();
            assert_eq!(wait_at_quit(rx, Duration::from_secs(1)), Some(3));
        })
        .join()
        .expect("wait_at_quit works with the guard held");
    }

    #[test]
    fn wait_at_quit_slow_none() {
        let (tx, rx) = tokio::sync::oneshot::channel::<u8>();
        assert_eq!(wait_at_quit(rx, Duration::from_millis(20)), None);
        drop(tx);
    }
}
