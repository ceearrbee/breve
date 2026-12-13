//! Sweeps stale `.<name>.partial` export folders (with the [`MARK`] file) and `.breve-*.partial`
//! staging files. A live export's folder stays, and a folder from another process counts as fresh.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// Quiet time after which no live export can own a folder. A live export adds a file at least
/// once per download, and the upload limit bounds a download.
pub(super) const STALE_AFTER: Duration = Duration::from_hours(24);

/// Marks a folder as an export's. Folders from other tools lack it, and a sweep leaves them
/// alone.
pub(super) const MARK: &str = ".breve-export-folder";

static LIVE: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

#[derive(Debug)]
pub(super) struct LiveFolder(PathBuf);

impl LiveFolder {
    pub(super) fn hold(dir: &Path) -> Self {
        live().insert(dir.to_path_buf());
        Self(dir.to_path_buf())
    }
}

impl Drop for LiveFolder {
    fn drop(&mut self) {
        live().remove(&self.0);
    }
}

fn live() -> std::sync::MutexGuard<'static, BTreeSet<PathBuf>> {
    LIVE.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(super) fn is_partial_name(name: &str) -> bool {
    name.len() > ".partial".len() + 1 && name.starts_with('.') && name.ends_with(".partial")
}

/// Matches `.breve-<mark>.partial`, the file a write of this app stages beside its target. A user's
/// own file ending in `.partial` stays. Every staging name starts with the mark.
pub(super) fn is_staging_name(name: &str) -> bool {
    use crate::support::paths::{STAGING_PREFIX, STAGING_SUFFIX};
    name.strip_prefix(STAGING_PREFIX)
        .and_then(|rest| rest.strip_suffix(STAGING_SUFFIX))
        .is_some_and(|middle| !middle.is_empty())
}

/// A future time is not stale.
pub(super) fn is_stale(newest: SystemTime, now: SystemTime) -> bool {
    now.duration_since(newest)
        .is_ok_and(|age| age >= STALE_AFTER)
}

/// Removes each plain file in a stale export folder of `parent`, then the folder if it is empty.
/// Symbolic links and anything besides plain files stay. A stale staging file of `parent` goes too.
/// Failures are logged, never returned.
pub(super) fn sweep(parent: &Path, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
        let name = entry.file_name();
        let name = name.to_str();
        if !is_dir && name.is_some_and(is_staging_name) {
            remove_stale_file(&entry.path(), now);
            continue;
        }
        let partial = name.is_some_and(is_partial_name);
        if !is_dir || !partial {
            continue;
        }
        let dir = entry.path();
        let marked = std::fs::symlink_metadata(dir.join(MARK)).is_ok_and(|meta| meta.is_file());
        if !marked || live().contains(&dir) {
            continue;
        }
        if newest_change(&dir).is_some_and(|newest| is_stale(newest, now)) {
            clear(&dir);
        }
    }
}

// A link, a folder and a file that can't be read stay.
fn remove_stale_file(path: &Path, now: SystemTime) {
    let stale = std::fs::symlink_metadata(path)
        .ok()
        .filter(std::fs::Metadata::is_file)
        .and_then(|meta| meta.modified().ok())
        .is_some_and(|changed| is_stale(changed, now));
    if stale {
        crate::logging::warn_err(
            "failed to remove staging file of earlier write",
            crate::support::files::remove_if_present(path),
        );
    }
}

fn newest_change(dir: &Path) -> Option<SystemTime> {
    let mut newest = std::fs::symlink_metadata(dir).ok()?.modified().ok()?;
    for entry in std::fs::read_dir(dir).ok()? {
        let changed = entry.ok()?.metadata().ok()?.modified().ok()?;
        newest = newest.max(changed);
    }
    Some(newest)
}

fn clear(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_file()) {
            crate::logging::warn_err(
                "failed to remove file of earlier export",
                crate::support::files::remove_if_present(&entry.path()),
            );
        }
    }
    super::package::remove_dir(dir);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_hidden_partial_folder_counts() {
        assert!(is_partial_name(".Apple files.partial"));
        assert!(is_partial_name(".a.partial"));
        assert!(!is_partial_name(".partial"));
        assert!(!is_partial_name("Apple files.partial"));
        assert!(!is_partial_name(".Apple files"));
    }

    #[test]
    fn folder_stale_after_quiet_time() {
        let now = SystemTime::now();
        assert!(is_stale(now - STALE_AFTER, now));
        assert!(!is_stale(now - STALE_AFTER + Duration::from_secs(1), now));
        assert!(
            !is_stale(now + Duration::from_secs(60), now),
            "a future time"
        );
    }

    fn age(path: &Path) {
        let then = SystemTime::now() - STALE_AFTER - Duration::from_secs(3600);
        std::fs::File::open(path)
            .and_then(|file| file.set_modified(then))
            .expect("a time of change");
    }

    #[test]
    fn unmarked_folder_is_untouched() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let other = dir.path().join(".other-tool.partial");
        std::fs::create_dir(&other).unwrap();
        std::fs::write(other.join("data.bin"), b"theirs").unwrap();
        age(&other.join("data.bin"));
        age(&other);

        sweep(dir.path(), SystemTime::now());

        assert!(other.join("data.bin").exists(), "foreign file went");
    }

    #[test]
    fn only_app_staging_names_match() {
        assert!(is_staging_name(".breve-a1B2c3.partial"));
        assert!(is_staging_name(".breve-keys.txt.4242-7.partial"));
        assert!(is_staging_name(".breve-my.photo.png.1-0.partial"));
        assert!(!is_staging_name(".breve-.partial"));
        assert!(!is_staging_name(".notes.partial"));
        assert!(!is_staging_name(".report.2024-11.partial"), "a user's file");
        assert!(!is_staging_name(".keys.txt.4242-7.partial"), "no mark");
        assert!(!is_staging_name("breve-a1B2c3.partial"), "not hidden");
        assert!(!is_staging_name(".breve-a1B2c3"), "no suffix");
        assert!(!is_staging_name(".tmpAbC123"));
        assert!(!is_staging_name(".breve-export-folder"));
    }

    #[test]
    fn stale_staging_file_removed_alone() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let root = dir.path();
        let names = [
            ".breve-old123.partial",
            ".breve-keys.txt.4242-7.partial",
            ".notes.partial",
            ".report.2024-11.partial",
            "report.txt",
            ".tmpAbC123",
        ];
        for name in names {
            std::fs::write(root.join(name), b"x").unwrap();
            age(&root.join(name));
        }
        std::fs::write(root.join(".breve-new456.partial"), b"x").unwrap();
        let outside = tempfile::tempdir().expect("a folder outside");
        let target = outside.path().join("keep.txt");
        std::fs::write(&target, b"z").unwrap();
        std::os::unix::fs::symlink(&target, root.join(".breve-link.partial")).unwrap();
        std::fs::create_dir(root.join(".breve-dir.partial")).unwrap();

        sweep(root, SystemTime::now());

        assert!(!root.join(".breve-old123.partial").exists());
        assert!(!root.join(".breve-keys.txt.4242-7.partial").exists());
        for stays in [
            ".notes.partial",
            ".report.2024-11.partial",
            "report.txt",
            ".tmpAbC123",
            ".breve-new456.partial",
        ] {
            assert!(root.join(stays).exists(), "{stays} went");
        }
        assert!(target.exists(), "link target went");
        assert!(root.join(".breve-link.partial").is_symlink());
        assert!(root.join(".breve-dir.partial").is_dir(), "a folder went");
    }

    #[test]
    fn missing_folder_sweep_does_nothing() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        sweep(&dir.path().join("gone"), SystemTime::now());
    }
}
