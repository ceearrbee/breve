//! Rotating diagnostic log: one file per run in the cache directory, the last [`KEEP`] kept.
//! `RUST_LOG` sets stderr only, and request URLs never reach the file (see [`scrub`]).

mod capped;
pub(crate) mod crash;
pub(crate) mod diagnostics;
mod scrub;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

// Runs whose logs are kept. The next start reads `breve.log` and `breve.1.log` for a panic line.
const KEEP: usize = 2;

// Capacity of the log writer queue, in lines. The writer drops lines past it.
const QUEUE_LINES: usize = 8_192;

type Guard = std::sync::Mutex<Option<tracing_appender::non_blocking::WorkerGuard>>;

// Keeps the non-blocking writer's worker thread alive. `flush` drops it, which writes the queue.
static GUARD: Guard = std::sync::Mutex::new(None);

/// Writes every queued line to the file and stops the file log. For the end of the process.
pub(crate) fn flush() {
    flush_slot(&GUARD);
}

/// Calls [`flush`] when dropped. An early return after [`init`] still writes the queue.
pub(crate) struct FlushAtExit(pub(crate) &'static Guard);

impl FlushAtExit {
    pub(crate) fn new() -> Self {
        Self(&GUARD)
    }
}

impl Drop for FlushAtExit {
    fn drop(&mut self) {
        flush_slot(self.0);
    }
}

// `try_lock` keeps a panic during `init` from waiting on itself.
fn flush_slot(slot: &Guard) {
    if let Ok(mut held) = slot.try_lock() {
        let guard = held.take();
        drop(held);
        drop(guard);
    }
}

pub(crate) fn warn_err<T, E: std::fmt::Display>(context: &'static str, result: Result<T, E>) {
    if let Err(error) = result {
        tracing::warn!(%error, "{context}");
    }
}

/// Starts tracing once, with a privacy-scoped rolling file log plus stderr. A launch that finds
/// the profile's instance lock held by another process logs to stderr only. A rotation would
/// rename the live log of that process. Without a log directory, only stderr.
pub(crate) fn init() {
    use tracing_subscriber::{fmt, prelude::*, EnvFilter};

    let env_filter =
        |s: &str| EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(s));

    let primary = !instance_held_elsewhere(&crate::profile::store::lock_path(
        &crate::profile::store::Roots::live(),
        crate::profile::current().name(),
    ));
    let file_layer = log_dir()
        .and_then(|dir| own_log_file(primary, &dir, KEEP))
        .map(|file| {
            let (writer, guard) = tracing_appender::non_blocking::NonBlockingBuilder::default()
                .buffered_lines_limit(QUEUE_LINES)
                .finish(scrub::Scrubbed(capped::Capped::new(
                    file,
                    capped::RUN_BYTES,
                )));
            // The guard is stored once, so later inits (in tests, for example) are no-ops.
            if let Ok(mut held) = GUARD.lock() {
                if held.is_none() {
                    *held = Some(guard);
                }
            }
            fmt::layer()
                .with_ansi(false)
                .with_writer(writer)
                .with_filter(file_filter())
        });

    // A redirected run is how a session log is shared. It is scrubbed and has no colors,
    // which split a field from its value.
    let stderr_layer = fmt::layer()
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .with_writer(|| scrub::Scrubbed(std::io::stderr()))
        .with_filter(if unsafe_logging_enabled() {
            env_filter("info")
        } else {
            env_filter(&stderr_directives())
        });

    tracing_subscriber::registry()
        .with(stderr_layer)
        .with(file_layer)
        .with(crate::matrix::stale_sync::layer())
        .try_init()
        .ok();
}

// Key for `scoped`. It changes on each run, so tokens from two runs don't match and can't be
// reversed.
static SCOPE_KEY: OnceLock<std::hash::RandomState> = OnceLock::new();

/// A short token for `id`. Room IDs, event IDs and account names must not reach the log.
pub(crate) fn scoped(id: &(impl std::fmt::Display + ?Sized)) -> String {
    use std::hash::BuildHasher;

    let digest = SCOPE_KEY
        .get_or_init(std::hash::RandomState::new)
        .hash_one(id.to_string());
    // Eight characters, half of the digest, keep a log line readable.
    format!("{digest:016x}")[..8].to_owned()
}

/// The log directory (`$XDG_CACHE_HOME/<app>/logs`), owner-only since logs name rooms and media.
pub(crate) fn log_dir() -> Option<PathBuf> {
    crate::support::paths::private_cache_dir("logs")
}

pub(crate) fn log_file_path() -> Option<PathBuf> {
    log_dir().map(|dir| dir.join(log_file_name(0)))
}

/// The previous run's log (`…/logs/breve.1.log`). Each start rotates, which puts the log of a
/// panicked run here.
pub(crate) fn previous_log_file_path() -> Option<PathBuf> {
    log_dir().map(|dir| dir.join(log_file_name(1)))
}

// File name for rotation slot `idx`. Slot 0 is the live `breve.log`, higher is `breve.<idx>.log`.
fn log_file_name(idx: usize) -> String {
    if idx == 0 {
        "breve.log".to_owned()
    } else {
        format!("breve.{idx}.log")
    }
}

// Rotates the logs in `dir`, dropping the `keep`-th, then opens a fresh live log. `keep` ≥ 1.
fn open_log_file(dir: &Path, keep: usize) -> Option<std::fs::File> {
    rotate(dir, keep);
    crate::support::paths::create_private(&dir.join(log_file_name(0))).ok()
}

// True if another process holds the exclusive lock at `path`. A missing or unreadable file
// reads as free. The probe takes the lock and drops it at once. Two launches that probe
// before either claims the lock both rotate. The gap ends at the claim in `run`.
fn instance_held_elsewhere(path: &Path) -> bool {
    let mut options = std::fs::File::options();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut options,
        libc::O_NOFOLLOW | libc::O_CLOEXEC,
    );
    let Ok(file) = options.open(path) else {
        return false;
    };
    matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock))
}

fn own_log_file(primary: bool, dir: &Path, keep: usize) -> Option<std::fs::File> {
    primary.then(|| open_log_file(dir, keep)).flatten()
}

// Shifts `breve.log → breve.1.log → …` and removes the file past `keep`.
// A missing slot is normal. Other IO errors go to stderr, as tracing is not running yet.
fn rotate(dir: &Path, keep: usize) {
    let skip_missing = |result: std::io::Result<()>, what: &str| {
        if let Err(error) = result {
            if error.kind() != std::io::ErrorKind::NotFound {
                eprintln!("log rotation: failed to {what}: {error}");
            }
        }
    };
    let keep = keep.max(1);
    // Drop the oldest, then shift each remaining slot up by one, high to low, so no slot is
    // overwritten before it moves. The slot past `keep` is from a build that kept one more run.
    for oldest in [keep, keep - 1] {
        skip_missing(
            std::fs::remove_file(dir.join(log_file_name(oldest))),
            "drop the oldest log",
        );
    }
    for idx in (0..keep - 1).rev() {
        let from = dir.join(log_file_name(idx));
        let to = dir.join(log_file_name(idx + 1));
        skip_missing(std::fs::rename(from, to), "rotate a log slot");
    }
}

// Targets pinned to `warn` in both layers. Any SDK module can log private data: HTTP bodies,
// media URIs, key material, store contents, account, room and event IDs. `notification_settings`
// logs a failed push rule with its keyword.
const PRIVATE_TARGETS: &str = "matrix_sdk=warn,\
     matrix_sdk::notification_settings=off,\
     matrix_sdk_crypto=warn,\
     matrix_sdk_base=warn,\
     matrix_sdk_ui=warn,\
     matrix_sdk_sqlite=warn,\
     hyper=warn,reqwest=warn";

// File-log filter regardless of `RUST_LOG`: this crate at `debug`, the rest at `info`, and
// [`PRIVATE_TARGETS`] held at `warn`.
fn default_directives() -> String {
    format!("info,breve=debug,{PRIVATE_TARGETS}")
}

// The file-log filter ignores `RUST_LOG`. A directive such as `matrix_sdk::http_client=trace` is
// longer than the floor's `matrix_sdk=warn`, would win, and would write request bodies to disk.
fn file_filter() -> tracing_subscriber::EnvFilter {
    tracing_subscriber::EnvFilter::new(default_directives())
}

// The stderr filter for an unset `RUST_LOG`, with the same privacy floor as the file.
fn stderr_directives() -> String {
    format!("info,{PRIVATE_TARGETS}")
}

// Whether `value` opts out of the stderr privacy floor: anything but unset, empty or `0`.
fn unsafe_logging(value: Option<&str>) -> bool {
    matches!(value, Some(value) if !value.is_empty() && value != "0")
}

/// `BREVE_LOG_UNSAFE=1` restores the raw SDK output on stderr for debugging.
/// The file log does not change. `RUST_LOG` overrides stderr only.
pub(crate) fn unsafe_logging_enabled() -> bool {
    unsafe_logging(std::env::var("BREVE_LOG_UNSAFE").ok().as_deref())
}

#[cfg(test)]
mod tests {

    #[test]
    fn rust_log_keeps_privacy_floor() {
        use tracing_subscriber::layer::SubscriberExt;
        // Nextest runs each test in its own process. The variable stays in this test.
        std::env::set_var("RUST_LOG", "trace,matrix_sdk::http_client=trace");
        let subscriber = tracing_subscriber::registry().with(super::file_filter());
        tracing::subscriber::with_default(subscriber, || {
            assert!(!tracing::enabled!(target: "matrix_sdk::http_client", tracing::Level::DEBUG));
            assert!(tracing::enabled!(target: "breve::chat", tracing::Level::DEBUG));
        });
    }

    #[test]
    fn every_return_flushes() {
        static SLOT: super::Guard = std::sync::Mutex::new(None);
        let dir = tempfile::tempdir().expect("tempdir");
        let file = std::fs::File::create(dir.path().join("x.log")).expect("create");
        let (_writer, guard) = tracing_appender::non_blocking(file);
        *SLOT.lock().expect("lock") = Some(guard);
        {
            let _flush = super::FlushAtExit(&SLOT);
        }
        assert!(SLOT.lock().expect("lock").is_none());
    }

    #[test]
    fn exit_flush_writes_queue() {
        use std::io::Write as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("breve.log");
        let file = std::fs::File::create(&path).expect("create");
        let (mut writer, guard) = tracing_appender::non_blocking::NonBlockingBuilder::default()
            .buffered_lines_limit(super::QUEUE_LINES)
            .finish(file);
        let slot = std::sync::Mutex::new(Some(guard));
        for n in 0..2_000 {
            writeln!(writer, "line {n}").expect("write");
        }
        super::flush_slot(&slot);
        let text = std::fs::read_to_string(&path).expect("read");
        assert_eq!(text.lines().count(), 2_000);
        assert!(slot.lock().expect("lock").is_none());
    }
    use super::*;

    #[test]
    fn token_replaces_identifier() {
        let room = "!secret:example.org";
        let token = scoped(room);

        assert_ne!(token, room);
        assert!(!token.contains("secret"));
        assert!(!token.contains("example.org"));
        assert_eq!(token.len(), 8);
        assert!(token.chars().all(|c| c.is_ascii_hexdigit()));

        assert_eq!(token, scoped(room));
        assert_ne!(token, scoped("!other:example.org"));
    }

    #[test]
    fn file_name_numbers_older_slots() {
        assert_eq!(log_file_name(0), "breve.log");
        assert_eq!(log_file_name(1), "breve.1.log");
        assert_eq!(log_file_name(2), "breve.2.log");
    }

    #[test]
    fn default_directives_silence_private_targets() {
        let directives = default_directives();
        assert!(directives.contains("matrix_sdk=warn"));
        assert!(directives.contains("matrix_sdk_crypto=warn"));
        assert!(directives.contains("breve=debug"));
    }

    fn sdk_lines_through(directives: &str) -> String {
        use std::sync::{Arc, Mutex};
        use tracing_subscriber::{fmt, prelude::*, EnvFilter};

        struct Sink(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Sink {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.lock().expect("sink").extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let buffer = Arc::new(Mutex::new(Vec::new()));
        let writer = Arc::clone(&buffer);
        let subscriber = tracing_subscriber::registry().with(
            fmt::layer()
                .with_ansi(false)
                .with_writer(move || Sink(Arc::clone(&writer)))
                .with_filter(EnvFilter::new(directives)),
        );
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(target: "matrix_sdk::room", "@alice:example.org joined");
            tracing::warn!(target: "matrix_sdk::room", "a warning stays");
            tracing::error!(
                target: "matrix_sdk::notification_settings",
                "Unable to set custom push rule `secret-keyword`"
            );
        });
        let bytes = buffer.lock().expect("sink").clone();
        String::from_utf8(bytes).expect("utf-8")
    }

    #[test]
    fn sdk_info_never_logged() {
        for directives in [default_directives(), stderr_directives()] {
            let logged = sdk_lines_through(&directives);
            assert!(!logged.contains("@alice"), "{directives} leaks: {logged}");
            assert!(logged.contains("a warning stays"), "{directives}: {logged}");
            assert!(!logged.contains("secret-keyword"), "{directives}: {logged}");
        }
    }

    #[test]
    fn stderr_directives_silence_private_targets() {
        let directives = stderr_directives();
        for target in [
            "matrix_sdk=warn",
            "matrix_sdk_crypto=warn",
            "matrix_sdk_base=warn",
            // The timeline layer names the rooms and the events it works on.
            "matrix_sdk_ui=warn",
            "matrix_sdk_sqlite=warn",
            // A failed rule write logs the rule, which holds a room keyword.
            "matrix_sdk::notification_settings=off",
        ] {
            assert!(directives.contains(target), "stderr leaks {target}");
        }
        assert!(!directives.contains("breve=debug"));
    }

    #[test]
    fn unsafe_logging_needs_opt_in() {
        assert!(!unsafe_logging(None));
        assert!(!unsafe_logging(Some("")));
        assert!(!unsafe_logging(Some("0")));
        assert!(unsafe_logging(Some("1")));
        assert!(unsafe_logging(Some("true")));
    }

    #[test]
    fn live_log_owner_only_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("breve-log-mode-{}", std::process::id()));
        crate::support::paths::create_private_dir(&dir).expect("a private temp dir");
        let file = open_log_file(&dir, KEEP).expect("a live log");
        drop(file);

        let mode = |path: &Path| {
            std::fs::metadata(path)
                .expect("metadata")
                .permissions()
                .mode()
                & 0o777
        };
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&dir.join(log_file_name(0))), 0o600);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn secondary_launch_leaves_logs() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let live = dir.path().join(log_file_name(0));
        std::fs::write(&live, "the running process").expect("a live log");

        assert!(own_log_file(false, dir.path(), KEEP).is_none());
        assert_eq!(
            std::fs::read_to_string(&live).expect("still there"),
            "the running process"
        );
        assert!(!dir.path().join(log_file_name(1)).exists());

        let file = own_log_file(true, dir.path(), KEEP).expect("a new live log");
        drop(file);
        assert_eq!(
            std::fs::read_to_string(dir.path().join(log_file_name(1))).expect("rotated"),
            "the running process"
        );
        assert_eq!(std::fs::read_to_string(&live).expect("fresh"), "");
    }

    #[test]
    fn held_instance_lock_is_seen() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let path = dir.path().join("instance.lock");
        assert!(!instance_held_elsewhere(&path), "no file is free");
        let held = crate::support::instance::lock(&path)
            .expect("opens")
            .expect("held");
        assert!(instance_held_elsewhere(&path));
        drop(held);
        assert!(!instance_held_elsewhere(&path), "free again");
        assert!(path.exists(), "file kept");
    }

    #[test]
    fn rotate_keeps_last_two_runs() {
        let dir = std::env::temp_dir().join(format!("breve-log-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let read = |idx: usize| std::fs::read_to_string(dir.join(log_file_name(idx))).ok();

        for run in ["one", "two", "three", "four"] {
            std::fs::write(dir.join(log_file_name(0)), run).expect("write live log");
            rotate(&dir, KEEP);
        }
        assert_eq!(read(0).as_deref(), None);
        assert_eq!(read(1).as_deref(), Some("four"));
        assert_eq!(read(KEEP).as_deref(), None);
        // A slot of a build that kept three runs goes too.
        std::fs::write(dir.join(log_file_name(KEEP)), "old").expect("write an old slot");
        rotate(&dir, KEEP);
        assert_eq!(read(KEEP).as_deref(), None);

        std::fs::remove_dir_all(&dir).ok();
    }
}
