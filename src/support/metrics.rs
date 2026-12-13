//! Memory and responsiveness measurements for the diagnostic log. A memory line goes out every
//! [`LOG_EVERY`], and a watchdog logs a main-loop tick that is late by [`STALL_FLOOR`] or more.

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const LOG_EVERY: Duration = Duration::from_mins(15);
// Watchdog tick. A tick sees only a stall that covers its due time, and a coarser tick misses
// most short stalls. The cost is two wakes a second.
const TICK: Duration = Duration::from_millis(500);
const STALL_FLOOR: Duration = Duration::from_millis(200);
// Main-loop work at or over this gets a log line. One frame is 16 ms.
const REPORT_FLOOR: Duration = Duration::from_millis(20);

static TIMELINE_ITEMS: AtomicI64 = AtomicI64::new(0);
// Each animated paintable holds a whole decoded animation.
static ANIMATIONS: AtomicI64 = AtomicI64::new(0);
// Textures decoded since start. Only counts up. Drops aren't observed.
static TEXTURE_DECODES: AtomicU64 = AtomicU64::new(0);

pub(crate) fn track_timeline_item(delta: i64) {
    TIMELINE_ITEMS.fetch_add(delta, Ordering::Relaxed);
}

pub(crate) fn track_animation(delta: i64) {
    ANIMATIONS.fetch_add(delta, Ordering::Relaxed);
}

pub(crate) fn note_texture_decode() {
    TEXTURE_DECODES.fetch_add(1, Ordering::Relaxed);
}

/// A start point, timed from the first line of `run`. Each is recorded once. Process exec and
/// library loading come earlier and aren't counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    AppStart,
    SessionRestored,
    FirstSync,
    /// First frame after the roster model got its first rows.
    RosterPainted,
    /// The first room the app opens, from a click or the replay of the last run.
    RoomOpened,
    /// The first frame after a timeline got its first rows.
    TimelinePainted,
}

impl Mark {
    const ALL: [Self; 6] = [
        Self::AppStart,
        Self::SessionRestored,
        Self::FirstSync,
        Self::RosterPainted,
        Self::RoomOpened,
        Self::TimelinePainted,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::AppStart => "app start",
            Self::SessionRestored => "session restored",
            Self::FirstSync => "first sync",
            Self::RosterPainted => "buddy list painted",
            Self::RoomOpened => "room opened",
            Self::TimelinePainted => "timeline painted",
        }
    }
}

/// Times of the [`Mark`]s. A slot holds nanoseconds plus one, and 0 means not recorded. That
/// needs no lock, and the first record wins.
pub(crate) struct Marks {
    at: [AtomicU64; Mark::ALL.len()],
}

impl Marks {
    pub(crate) const fn new() -> Self {
        Self {
            at: [const { AtomicU64::new(0) }; Mark::ALL.len()],
        }
    }

    // Stores `at` for `mark` unless it has a time. Returns whether this call stored it.
    fn record(&self, mark: Mark, at: Duration) -> bool {
        let nanos = u64::try_from(at.as_nanos())
            .unwrap_or(u64::MAX)
            .min(u64::MAX - 1)
            + 1;
        self.at[mark as usize]
            .compare_exchange(0, nanos, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
    }

    fn at(&self, mark: Mark) -> Option<Duration> {
        match self.at[mark as usize].load(Ordering::Relaxed) {
            0 => None,
            nanos => Some(Duration::from_nanos(nanos - 1)),
        }
    }

    // The time from `from` to `to`, or `None` if either is missing or `to` came first.
    fn between(&self, from: Mark, to: Mark) -> Option<Duration> {
        self.at(to)?.checked_sub(self.at(from)?)
    }

    fn recorded(&self) -> impl Iterator<Item = (Mark, Duration)> + '_ {
        Mark::ALL
            .into_iter()
            .filter_map(|mark| Some((mark, self.at(mark)?)))
    }

    // One line: each recorded mark in ms since the app started, then the wait from the first
    // room open to its first timeline frame.
    fn line(&self) -> String {
        let mut parts: Vec<String> = self
            .recorded()
            .map(|(mark, at)| format!("{}={} ms", mark.label(), at.as_millis()))
            .collect();
        if let Some(wait) = self.between(Mark::RoomOpened, Mark::TimelinePainted) {
            parts.push(format!("room open to timeline={} ms", wait.as_millis()));
        }
        parts.join(", ")
    }
}

static STARTUP: Marks = Marks::new();
// The first call fixes the origin, which makes [`Mark::AppStart`] read 0.
static ORIGIN: OnceLock<Instant> = OnceLock::new();
static STARTUP_LOGGED: AtomicBool = AtomicBool::new(false);
// The line goes out this long after start even if no room opened.
const STARTUP_LOG_AFTER: Duration = Duration::from_secs(60);

/// Records `mark` once, on the first call. The last mark logs the line.
pub(crate) fn reach(mark: Mark) {
    let origin = *ORIGIN.get_or_init(Instant::now);
    if STARTUP.record(mark, origin.elapsed()) && mark == Mark::TimelinePainted {
        log_startup_once();
    }
}

pub(crate) fn reached(mark: Mark) -> bool {
    STARTUP.at(mark).is_some()
}

// One bit per [`Mark`] that waits for a paint. A burst of batches adds one wait.
static ARMED: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

// Whether this call starts the wait for `mark`. False while a wait runs or once reached.
fn arm(mark: Mark) -> bool {
    let bit = 1u8 << (mark as u8);
    !reached(mark) && ARMED.fetch_or(bit, Ordering::Relaxed) & bit == 0
}

fn disarm(mark: Mark) {
    ARMED.fetch_and(!(1u8 << (mark as u8)), Ordering::Relaxed);
}

/// Records `mark` after the next frame of `widget` paints, which includes the layout that
/// builds list rows. An unmapped widget has no frame clock. A later call tries again.
pub(crate) fn reach_after_paint(widget: &impl gtk::prelude::IsA<gtk::Widget>, mark: Mark) {
    use gtk::prelude::*;
    if !arm(mark) {
        return;
    }
    let Some(clock) = widget.frame_clock() else {
        disarm(mark);
        return;
    };
    let handler = std::rc::Rc::new(std::cell::Cell::new(None));
    let held = handler.clone();
    let id = clock.connect_after_paint(move |clock| {
        reach(mark);
        disarm(mark);
        if let Some(id) = held.take() {
            clock.disconnect(id);
        }
    });
    handler.set(Some(id));
    widget.queue_draw();
}

/// The start times, for the Diagnostics text.
pub(crate) fn startup_line() -> String {
    let line = STARTUP.line();
    if line.is_empty() {
        "no times yet".to_owned()
    } else {
        line
    }
}

// Debug line of times only, with no message content or IDs. Logged once.
fn log_startup_once() {
    if tracing::enabled!(tracing::Level::DEBUG) && !STARTUP_LOGGED.swap(true, Ordering::Relaxed) {
        tracing::debug!(startup = %STARTUP.line(), "start times");
    }
}

/// Starts the two timers on the GTK main context: the memory line every
/// [`LOG_EVERY`] and at start, and the stall watchdog every [`TICK`]. The watchdog
/// writes only a debug line and doesn't run when the log drops debug lines.
pub(crate) fn start() {
    // The stack of the GTK thread bounds how deep a parse there can go.
    if let Some(bytes) = stack_bytes() {
        tracing::info!(kib = bytes / 1024, "stack of GTK thread");
    } else {
        tracing::info!("stack of GTK thread unknown");
    }
    log_memory_off_main();
    glib::timeout_add_local(LOG_EVERY, || {
        log_memory_off_main();
        glib::ControlFlow::Continue
    });
    if !tracing::enabled!(tracing::Level::DEBUG) {
        return;
    }
    glib::timeout_add_local_once(STARTUP_LOG_AFTER, log_startup_once);
    let last = std::cell::Cell::new(std::time::Instant::now());
    glib::timeout_add_local(TICK, move || {
        let now = std::time::Instant::now();
        if let Some(late) = stall(TICK, now - last.get()) {
            // A system sleep also takes this path, but the length tells the two apart.
            let ms = u64::try_from(late.as_millis()).unwrap_or(u64::MAX);
            tracing::debug!(ms, "main loop stalled");
        }
        last.set(now);
        glib::ControlFlow::Continue
    });
}

#[cfg(target_os = "linux")]
fn stack_bytes() -> Option<usize> {
    let mut attr = std::mem::MaybeUninit::<libc::pthread_attr_t>::uninit();
    let mut addr = std::ptr::null_mut();
    let mut size = 0;
    // SAFETY: `pthread_getattr_np` fills `attr` for this thread on a return of
    // 0, and `pthread_attr_destroy` frees it once.
    unsafe {
        if libc::pthread_getattr_np(libc::pthread_self(), attr.as_mut_ptr()) != 0 {
            return None;
        }
        let read = libc::pthread_attr_getstack(
            attr.as_ptr(),
            std::ptr::from_mut(&mut addr),
            std::ptr::from_mut(&mut size),
        );
        libc::pthread_attr_destroy(attr.as_mut_ptr());
        (read == 0 && size > 0).then_some(size)
    }
}

#[cfg(not(target_os = "linux"))]
fn stack_bytes() -> Option<usize> {
    None
}

/// The memory line, for the Help page's diagnostics blurb.
pub(crate) fn diagnostics_line() -> String {
    line(&sample())
}

struct Sample {
    rss_kib: u64,
    anon_kib: u64,
    file_kib: u64,
    shmem_kib: u64,
    swap_kib: u64,
    vsz_kib: u64,
    threads: u64,
    items: i64,
    animations: i64,
    decodes: u64,
}

fn sample() -> Sample {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    Sample {
        rss_kib: kib_field(&status, "VmRSS").unwrap_or(0),
        anon_kib: kib_field(&status, "RssAnon").unwrap_or(0),
        file_kib: kib_field(&status, "RssFile").unwrap_or(0),
        shmem_kib: kib_field(&status, "RssShmem").unwrap_or(0),
        swap_kib: kib_field(&status, "VmSwap").unwrap_or(0),
        vsz_kib: kib_field(&status, "VmSize").unwrap_or(0),
        threads: count_field(&status, "Threads").unwrap_or(0),
        items: TIMELINE_ITEMS.load(Ordering::Relaxed),
        animations: ANIMATIONS.load(Ordering::Relaxed),
        decodes: TEXTURE_DECODES.load(Ordering::Relaxed),
    }
}

/// Hands pages the allocator holds but doesn't use back to the system.
pub(crate) fn hand_back_memory() {
    // SAFETY: `malloc_trim` only walks the allocator's own bookkeeping.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        libc::malloc_trim(0);
    }
    // SAFETY: `mallopt(M_PURGE)` only walks the allocator's own bookkeeping,
    // as `malloc_trim` does, and reads no argument.
}

fn log_memory_off_main() {
    crate::support::runtime::spawn_detached(async {
        crate::support::runtime::spawn_blocking_tokio(log_memory)
            .await
            .unwrap_or_default();
    });
}

fn log_memory() {
    // Hand back the free pages first. The line then reports what the process needs.
    hand_back_memory();
    if !tracing::enabled!(tracing::Level::DEBUG) {
        return;
    }
    let sample = sample();
    tracing::debug!(
        rss_mib = mib(sample.rss_kib),
        anon_mib = mib(sample.anon_kib),
        file_mib = mib(sample.file_kib),
        shmem_mib = mib(sample.shmem_kib),
        swap_mib = mib(sample.swap_kib),
        vsz_mib = mib(sample.vsz_kib),
        threads = sample.threads,
        items = sample.items,
        animations = sample.animations,
        decodes = sample.decodes,
        "memory"
    );
}

fn line(sample: &Sample) -> String {
    format!(
        "rss={} MiB (anon={}, file={}, shmem={}), swap={} MiB, vsz={} MiB, threads={}, \
         timeline items={}, animations={}, texture decodes={}",
        mib(sample.rss_kib),
        mib(sample.anon_kib),
        mib(sample.file_kib),
        mib(sample.shmem_kib),
        mib(sample.swap_kib),
        mib(sample.vsz_kib),
        sample.threads,
        sample.items,
        sample.animations,
        sample.decodes,
    )
}

// A `kB` field of `/proc/self/status`, such as `VmRSS:  1234 kB`.
fn kib_field(status: &str, field: &str) -> Option<u64> {
    status.lines().find_map(|line| {
        let value = line.strip_prefix(field)?.strip_prefix(':')?;
        value.trim().strip_suffix(" kB")?.trim().parse().ok()
    })
}

// A count field of `/proc/self/status`, such as `Threads:  84`.
fn count_field(status: &str, field: &str) -> Option<u64> {
    status.lines().find_map(|line| {
        line.strip_prefix(field)?
            .strip_prefix(':')?
            .trim()
            .parse()
            .ok()
    })
}

// KiB as whole MiB, to compare against `free`.
fn mib(kib: u64) -> u64 {
    kib / 1024
}

// How late a tick of period `expected` was, or `None` below [`STALL_FLOOR`].
fn stall(expected: Duration, elapsed: Duration) -> Option<Duration> {
    let late = elapsed.checked_sub(expected)?;
    (late >= STALL_FLOOR).then_some(late)
}

fn worth_a_line(elapsed: Duration) -> bool {
    elapsed >= REPORT_FLOOR
}

/// Runs `work` and logs its time if at or over [`REPORT_FLOOR`]. `what` must be a label or
/// settings key, never message content or a credential.
pub(crate) fn timed<T>(what: &str, work: impl FnOnce() -> T) -> T {
    let started = std::time::Instant::now();
    let out = work();
    let elapsed = started.elapsed();
    if worth_a_line(elapsed) {
        let ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
        tracing::debug!(what, ms, "slow work on the main loop");
    }
    out
}

#[cfg(test)]
mod tests {

    #[test]
    fn one_paint_wait_per_mark() {
        assert!(arm(Mark::FirstSync));
        assert!(!arm(Mark::FirstSync), "no second wait");
        assert!(arm(Mark::SessionRestored), "own wait per mark");
        disarm(Mark::FirstSync);
        assert!(arm(Mark::FirstSync), "restart after cancel");
        disarm(Mark::FirstSync);
        disarm(Mark::SessionRestored);
    }
    #[test]
    fn thread_reads_its_own_stack() {
        let size = std::thread::Builder::new()
            .stack_size(4 * 1024 * 1024)
            .spawn(super::stack_bytes)
            .expect("a thread")
            .join()
            .expect("no panic");
        if cfg!(target_os = "linux") {
            assert!(size.is_some_and(|size| size >= 4 * 1024 * 1024), "{size:?}");
        }
    }
    use super::*;

    const STATUS: &str = "Name:\tbreve\n\
        VmSize:\t 1234567 kB\n\
        VmRSS:\t  843212 kB\n\
        RssAnon:\t  700416 kB\n\
        RssFile:\t  122880 kB\n\
        RssShmem:\t   19916 kB\n\
        VmSwap:\t       0 kB\n\
        Threads:\t84\n";

    #[test]
    fn status_field_reads_kib_value() {
        assert_eq!(kib_field(STATUS, "VmRSS"), Some(843_212));
        assert_eq!(kib_field(STATUS, "VmSize"), Some(1_234_567));
        assert_eq!(kib_field(STATUS, "VmSwap"), Some(0));
        // A missing field is `None`, while zero is a real reading.
        assert_eq!(kib_field(STATUS, "VmLck"), None);
        assert_eq!(kib_field(STATUS, "RssAnon"), Some(700_416));
        assert_eq!(kib_field(STATUS, "RssShmem"), Some(19_916));
        // A prefix must not answer for a longer field name.
        assert_eq!(kib_field("VmRSSX:\t 5 kB\n", "VmRSS"), None);
        assert_eq!(kib_field(STATUS, "Threads"), None);
    }

    #[test]
    fn status_count_reads_number() {
        assert_eq!(count_field(STATUS, "Threads"), Some(84));
        assert_eq!(count_field(STATUS, "Cpus_allowed"), None);
        assert_eq!(count_field(STATUS, "VmRSS"), None);
        assert_eq!(count_field("ThreadsX:\t9\n", "Threads"), None);
    }

    #[test]
    fn kib_shows_as_whole_mib() {
        assert_eq!(mib(0), 0);
        assert_eq!(mib(1023), 0);
        assert_eq!(mib(1024), 1);
        assert_eq!(mib(843_212), 823);
    }

    #[test]
    fn late_tick_counts_as_stall() {
        let tick = Duration::from_millis(500);
        assert_eq!(stall(tick, Duration::from_millis(500)), None);
        assert_eq!(stall(tick, Duration::from_millis(699)), None);
        assert_eq!(
            stall(tick, Duration::from_millis(700)),
            Some(Duration::from_millis(200))
        );
        assert_eq!(
            stall(tick, Duration::from_millis(3_500)),
            Some(Duration::from_secs(3))
        );
        assert_eq!(stall(tick, Duration::from_millis(400)), None);
    }

    #[test]
    fn slow_work_gets_line() {
        assert!(!worth_a_line(Duration::ZERO));
        assert!(!worth_a_line(Duration::from_millis(16)));
        assert!(!worth_a_line(Duration::from_millis(19)));
        assert!(worth_a_line(Duration::from_millis(20)));
        assert!(worth_a_line(Duration::from_secs(3)));
    }

    #[test]
    fn timed_returns_work_result() {
        assert_eq!(timed("a test", || 7), 7);
        assert_eq!(timed("a test", || String::from("ok")), "ok");
    }

    #[test]
    fn diagnostics_line_names_every_number() {
        let sample = Sample {
            rss_kib: 843_212,
            anon_kib: 700_416,
            file_kib: 122_880,
            shmem_kib: 19_916,
            swap_kib: 2048,
            vsz_kib: 1_234_567,
            threads: 84,
            items: 120,
            animations: 3,
            decodes: 456,
        };
        let line = line(&sample);
        assert_eq!(
            line,
            "rss=823 MiB (anon=684, file=120, shmem=19), swap=2 MiB, vsz=1205 MiB, \
             threads=84, timeline items=120, animations=3, texture decodes=456"
        );
    }

    #[test]
    fn counters_move_by_their_delta() {
        let before = TIMELINE_ITEMS.load(Ordering::Relaxed);
        track_timeline_item(1);
        track_timeline_item(1);
        track_timeline_item(-1);
        assert_eq!(TIMELINE_ITEMS.load(Ordering::Relaxed), before + 1);
        let decodes = TEXTURE_DECODES.load(Ordering::Relaxed);
        note_texture_decode();
        assert_eq!(TEXTURE_DECODES.load(Ordering::Relaxed), decodes + 1);
    }

    #[test]
    fn second_record_is_ignored() {
        let marks = Marks::new();
        assert!(marks.record(Mark::FirstSync, Duration::from_millis(900)));
        assert!(!marks.record(Mark::FirstSync, Duration::from_millis(1200)));
        assert_eq!(marks.at(Mark::FirstSync), Some(Duration::from_millis(900)));
        assert_eq!(marks.at(Mark::RoomOpened), None);
    }

    #[test]
    fn zero_mark_counts_recorded() {
        let marks = Marks::new();
        assert!(marks.record(Mark::AppStart, Duration::ZERO));
        assert_eq!(marks.at(Mark::AppStart), Some(Duration::ZERO));
        assert!(!marks.record(Mark::AppStart, Duration::from_secs(1)));
    }

    #[test]
    fn marks_list_by_start_order() {
        let marks = Marks::new();
        marks.record(Mark::RosterPainted, Duration::from_millis(1100));
        marks.record(Mark::AppStart, Duration::ZERO);
        marks.record(Mark::FirstSync, Duration::from_millis(900));
        let order: Vec<Mark> = marks.recorded().map(|(mark, _)| mark).collect();
        assert_eq!(
            order,
            [Mark::AppStart, Mark::FirstSync, Mark::RosterPainted]
        );
    }

    #[test]
    fn mark_gap_needs_both_marks() {
        let marks = Marks::new();
        marks.record(Mark::RoomOpened, Duration::from_millis(5000));
        assert_eq!(marks.between(Mark::RoomOpened, Mark::TimelinePainted), None);
        marks.record(Mark::TimelinePainted, Duration::from_millis(5120));
        assert_eq!(
            marks.between(Mark::RoomOpened, Mark::TimelinePainted),
            Some(Duration::from_millis(120))
        );
        assert_eq!(marks.between(Mark::TimelinePainted, Mark::RoomOpened), None);
    }

    #[test]
    fn start_line_names_marks() {
        let marks = Marks::new();
        assert_eq!(marks.line(), "");
        marks.record(Mark::AppStart, Duration::ZERO);
        marks.record(Mark::SessionRestored, Duration::from_millis(412));
        assert_eq!(marks.line(), "app start=0 ms, session restored=412 ms");
        marks.record(Mark::RoomOpened, Duration::from_millis(5000));
        marks.record(Mark::TimelinePainted, Duration::from_millis(5120));
        assert_eq!(
            marks.line(),
            "app start=0 ms, session restored=412 ms, room opened=5000 ms, \
             timeline painted=5120 ms, room open to timeline=120 ms"
        );
    }

    #[test]
    fn time_past_slots_records() {
        let marks = Marks::new();
        assert!(marks.record(Mark::FirstSync, Duration::MAX));
        assert!(marks.at(Mark::FirstSync).is_some());
    }
}
