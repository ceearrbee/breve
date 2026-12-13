//! Copies the event cache file beside the stores before the first open with matrix-sdk 0.20, whose
//! migrations delete every cached event. The copy is kept for 30 days.

use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime};

const FILES: [&str; 3] = [
    "matrix-sdk-event-cache.sqlite3",
    "matrix-sdk-event-cache.sqlite3-wal",
    "matrix-sdk-event-cache.sqlite3-shm",
];
const BACKUP: &str = "event-cache-before-sdk-0.20";
const PARTIAL: &str = "event-cache-before-sdk-0.20.partial";
// Written once the copy is made, or when there was nothing to copy.
const DONE: &str = "event-cache-backup-done";
const KEEP: Duration = Duration::from_hours(24 * 30);

/// Copies the event cache into `stores` once and deletes it after [`KEEP`]; `true` if copied now.
pub(super) fn before_open(stores: &Path, cache: &Path, now: SystemTime) -> io::Result<bool> {
    let backup = stores.join(BACKUP);
    if stores.join(DONE).exists() {
        if expired(&backup, now) {
            std::fs::remove_dir_all(&backup)?;
        }
        return Ok(false);
    }
    // A copy stopped by a crash leaves the cache whole: the open never ran.
    let partial = stores.join(PARTIAL);
    crate::support::files::remove_dir_if_present(&partial)?;
    // A new sign-in has nothing to copy: 0.20 makes the stores and the cache.
    crate::support::paths::create_private_dir(stores)?;
    let present: Vec<&str> = FILES
        .into_iter()
        .filter(|name| cache.join(name).is_file())
        .collect();
    if !present.is_empty() {
        crate::support::paths::create_private_dir(&partial)?;
        let copied = present
            .iter()
            .try_for_each(|name| copy_private(&cache.join(name), &partial.join(name)))
            .and_then(|()| std::fs::rename(&partial, &backup));
        // The open migrates next either way. A failed copy only frees its space.
        if let Err(error) = copied {
            crate::support::files::remove_dir_if_present(&partial)?;
            crate::support::paths::write_private(&stores.join(DONE), b"")?;
            return Err(error);
        }
    }
    crate::support::paths::write_private(&stores.join(DONE), b"")?;
    Ok(!present.is_empty())
}

/// A failure is logged and the open goes on, and a full disk fails the migration too.
pub(super) async fn run(stores: &std::path::Path, cache: &std::path::Path) {
    let (stores, cache) = (stores.to_path_buf(), cache.to_path_buf());
    let copied = tokio::task::spawn_blocking(move || {
        before_open(&stores, &cache, std::time::SystemTime::now())
    })
    .await;
    match copied {
        Ok(Ok(true)) => tracing::info!("event cache copied before SDK migration"),
        Ok(Ok(false)) => {}
        Ok(Err(error)) => tracing::warn!(%error, "event cache not copied"),
        Err(error) => {
            let error = crate::support::runtime::join_failure(&error);
            tracing::warn!(%error, "event cache copy stopped");
        }
    }
}

fn expired(backup: &Path, now: SystemTime) -> bool {
    std::fs::metadata(backup)
        .and_then(|meta| meta.modified())
        .is_ok_and(|made| now.duration_since(made).is_ok_and(|age| age > KEEP))
}

fn copy_private(from: &Path, to: &Path) -> io::Result<()> {
    let mut source = std::fs::File::open(from)?;
    let mut target = crate::support::paths::create_private(to)?;
    io::copy(&mut source, &mut target)?;
    target.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
        let work = tempfile::tempdir().expect("a folder");
        let (stores, cache) = (work.path().join("stores"), work.path().join("cache"));
        std::fs::create_dir(&stores).expect("stores");
        std::fs::create_dir(&cache).expect("cache");
        (work, stores, cache)
    }

    #[test]
    fn first_open_copies_cache_once() {
        let (_work, stores, cache) = dirs();
        std::fs::write(cache.join(FILES[0]), b"events").expect("db");
        std::fs::write(cache.join(FILES[1]), b"wal").expect("wal");
        let now = SystemTime::now();

        assert!(before_open(&stores, &cache, now).expect("copied"));
        let backup = stores.join(BACKUP);
        assert_eq!(
            std::fs::read(backup.join(FILES[0])).expect("copy"),
            b"events"
        );
        assert_eq!(std::fs::read(backup.join(FILES[1])).expect("copy"), b"wal");
        assert!(!backup.join(FILES[2]).exists());

        std::fs::write(cache.join(FILES[0]), b"migrated").expect("db");
        assert!(!before_open(&stores, &cache, now).expect("done"));
        assert_eq!(
            std::fs::read(backup.join(FILES[0])).expect("copy"),
            b"events"
        );
    }

    #[test]
    fn new_profile_copies_nothing() {
        let (_work, stores, cache) = dirs();
        assert!(!before_open(&stores, &cache, SystemTime::now()).expect("nothing"));
        assert!(!stores.join(BACKUP).exists());
        assert!(stores.join(DONE).exists());
    }

    #[test]
    fn copy_goes_after_thirty_days() {
        let (_work, stores, cache) = dirs();
        std::fs::write(cache.join(FILES[0]), b"events").expect("db");
        let now = SystemTime::now();
        before_open(&stores, &cache, now).expect("copied");
        before_open(&stores, &cache, now + Duration::from_hours(24 * 29)).expect("kept");
        assert!(stores.join(BACKUP).exists());
        before_open(&stores, &cache, now + Duration::from_hours(24 * 31)).expect("gone");
        assert!(!stores.join(BACKUP).exists());
    }

    #[test]
    fn failed_copy_frees_its_space() {
        let (_work, stores, cache) = dirs();
        std::fs::write(cache.join(FILES[0]), b"events").expect("db");
        std::fs::write(stores.join(BACKUP), b"").expect("blocks the rename");
        assert!(before_open(&stores, &cache, SystemTime::now()).is_err());
        assert!(!stores.join(PARTIAL).exists());
        assert!(stores.join(DONE).exists());
    }

    // 0.20 makes the cache for a new sign-in. Nothing is copied.
    #[test]
    fn new_sign_in_marks_done() {
        let (_work, stores, cache) = dirs();
        std::fs::remove_dir(&stores).expect("no stores yet");
        assert!(!before_open(&stores, &cache, SystemTime::now()).expect("nothing to copy"));
        assert!(stores.join(DONE).exists());
        std::fs::write(cache.join(FILES[0]), b"0.20 cache").expect("db");
        assert!(!before_open(&stores, &cache, SystemTime::now()).expect("done"));
        assert!(!stores.join(BACKUP).exists());
    }

    #[test]
    fn crashed_copy_runs_again() {
        let (_work, stores, cache) = dirs();
        let partial = stores.join(PARTIAL);
        std::fs::create_dir(&partial).expect("partial");
        std::fs::write(partial.join(FILES[0]), b"half").expect("half");
        std::fs::write(partial.join(FILES[1]), b"stale wal").expect("wal");
        std::fs::write(cache.join(FILES[0]), b"events").expect("db");
        assert!(before_open(&stores, &cache, SystemTime::now()).expect("copied"));
        let copy = std::fs::read(stores.join(BACKUP).join(FILES[0])).expect("copy");
        assert_eq!(copy, b"events");
        assert!(!stores.join(BACKUP).join(FILES[1]).exists());
        assert!(!partial.exists());
    }
}
