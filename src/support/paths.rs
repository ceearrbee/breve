//! Private cache paths for decrypted media and notification icons, and the XDG roots the app writes
//! under. Directories are mode 0700 and files 0600. The shared temp directory is world-readable.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

// `$XDG_CACHE_HOME/<app-id>/<subdir>` of this profile, without touching the
// filesystem.
fn cache_subdir(subdir: &str) -> PathBuf {
    profile_dir(&cache_root()).join(subdir)
}

/// The directory of this profile under `root`: `<root>/<app-id>` for the default
/// profile, `<root>/<app-id>/profiles/<name>` for another.
pub(crate) fn profile_dir(root: &Path) -> PathBuf {
    root.join(crate::profile::current().storage_key())
}

/// The directory under `root` that the profiles share. For an isolated profile that is the
/// profile directory itself.
pub(crate) fn shared_dir(root: &Path) -> PathBuf {
    root.join(crate::profile::current().shared_key())
}

pub(crate) fn data_root() -> PathBuf {
    glib::user_data_dir()
}

pub(crate) fn cache_root() -> PathBuf {
    glib::user_cache_dir()
}

pub(crate) fn config_root() -> PathBuf {
    glib::user_config_dir()
}

/// Creates the private cache subdirectory at mode 0700; `None` if that fails.
pub(crate) fn private_cache_dir(subdir: &str) -> Option<PathBuf> {
    let dir = cache_subdir(subdir);
    match create_private_dir(&dir) {
        Ok(()) => Some(dir),
        Err(error) => {
            tracing::debug!(%error, "failed to create a private cache dir");
            None
        }
    }
}

/// Creates `dir` and every missing parent at mode 0700. An existing directory is tightened to
/// 0700 too. A recursive create leaves the mode of one that already exists.
pub(crate) fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    // A Windows test build relies on the default ACL of the profile folder, which other accounts
    // can't read.
    #[cfg(not(unix))]
    std::fs::create_dir_all(dir)?;
    Ok(())
}

/// A `DirBuilder` whose new directories get mode 0700 on Unix.
pub(crate) fn private_dir_builder() -> std::fs::DirBuilder {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
}

/// Opens `path` for writing at mode 0600, emptying any previous content. For a writer that must
/// stay open, such as the log. An existing file is tightened to 0600. `mode` applies only
/// to a new one.
pub(crate) fn create_private(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
}

/// Name prefix of the temporary file that [`write_private`] stages.
pub(crate) const STAGING_PREFIX: &str = ".breve-";
pub(crate) const STAGING_SUFFIX: &str = ".partial";

// A new temporary file in `dir` at mode 0600 (`tempfile` does that). The fixed prefix and
// suffix let a sweep find a crash's leftover in a folder of the user's.
fn staging_file_in(dir: &Path) -> std::io::Result<tempfile::NamedTempFile> {
    tempfile::Builder::new()
        .prefix(STAGING_PREFIX)
        .suffix(STAGING_SUFFIX)
        .tempfile_in(dir)
}

/// Replaces `path` with `bytes`, mode 0600 on the new file. The bytes go to a temporary file
/// in the same directory, which is synced and renamed over `path`. An interruption or a full
/// disk then leaves the old file, not an empty one.
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;

    let dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = staging_file_in(dir)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|error| error.error)?;
    // The rename is durable only once the folder is synced. The file is in place either way.
    // Some file systems (FUSE) refuse a folder sync on every write, which is why this logs at
    // debug level.
    if let Err(error) = std::fs::File::open(dir).and_then(|dir| dir.sync_all()) {
        tracing::debug!(%error, "folder not synced after write");
    }
    Ok(())
}

// Removes every file in the private cache `subdir`. A failure goes to the debug log, and a
// missing directory stays absent.
#[cfg(test)]
fn sweep(subdir: &str) {
    sweep_except(subdir, &BTreeSet::new());
}

// Removes the files of the private cache `subdir`, but keeps each path in `kept` and each
// folder that holds one. A failure goes to the debug log.
fn sweep_except(subdir: &str, kept: &BTreeSet<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(cache_subdir(subdir)) else {
        return;
    };
    for entry in entries.flatten() {
        // The real path serves only to compare. A link is removed, not what it names.
        let path = entry.path();
        let real_path = real(&path);
        if kept.iter().any(|keep| keep.starts_with(&real_path)) {
            continue;
        }
        let gone = if path.is_dir() && !path.is_symlink() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        if let Err(error) = gone {
            tracing::debug!(%error, "failed to sweep private cache file");
        }
    }
}

fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

// Private cache folders that hold decrypted content: media, avatars, an unsent voice recording
// from a closed window, crop and trim outputs, a forwarded image of an encrypted room, and a
// metadata-stripped image that a send didn't delete.
const DECRYPTED: [&str; 6] = ["media", "avatars", "voice", "crops", "trims", "cleaned"];

// Files this run gave to another application, which can still read them after a
// quit.
static HANDED: std::sync::Mutex<BTreeSet<PathBuf>> = std::sync::Mutex::new(BTreeSet::new());

pub(crate) fn mark_handed(path: &Path) {
    crate::support::locks::lock(&HANDED).insert(real(path));
}

/// Forgets `path` as handed, for a file that its owner is deleting.
pub(crate) fn unmark_handed(path: &Path) {
    let mut handed = crate::support::locks::lock(&HANDED);
    handed.remove(&real(path));
    handed.remove(path);
}

#[cfg(test)]
pub(crate) fn is_handed(path: &Path) -> bool {
    let handed = crate::support::locks::lock(&HANDED);
    handed.contains(&real(path)) || handed.contains(path)
}

fn handed_files() -> BTreeSet<PathBuf> {
    crate::support::locks::lock(&HANDED).clone()
}

// Files a view of this run still shows or a dialog still holds, with a count for each
// holder. Two holders of the same bytes share one file.
static HELD: std::sync::Mutex<std::collections::BTreeMap<PathBuf, usize>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Keeps a media cache file from the age sweep while it lives.
#[derive(Debug)]
#[must_use = "the hold ends when this drops"]
pub(crate) struct HeldMedia(PathBuf);

pub(crate) fn hold_media(path: &Path) -> HeldMedia {
    let path = real(path);
    *crate::support::locks::lock(&HELD)
        .entry(path.clone())
        .or_default() += 1;
    HeldMedia(path)
}

impl Drop for HeldMedia {
    fn drop(&mut self) {
        let mut held = crate::support::locks::lock(&HELD);
        if let Some(count) = held.get_mut(&self.0) {
            *count -= 1;
            if *count == 0 {
                held.remove(&self.0);
            }
        }
    }
}

// The handed and the held files, which the age sweep skips.
fn spared_files() -> BTreeSet<PathBuf> {
    let mut spared = handed_files();
    spared.extend(crate::support::locks::lock(&HELD).keys().cloned());
    spared
}

// Forgets the handed files, which a whole sweep takes too.
fn forget_handed() {
    crate::support::locks::lock(&HANDED).clear();
}

// How long a decrypted file stays in the media cache while the app runs. Three days:
// `relatime` and `noatime` mounts update the read time late or never, and a file in use can
// look unread for a day.
const MEDIA_MAX_AGE: std::time::Duration = std::time::Duration::from_hours(72);

// Minimum seconds between two age sweeps of the media cache.
const MEDIA_SWEEP_EVERY: u64 = 3600;

// Removes plain files of the private cache `subdir` that nothing has written or read for
// `max_age` at `now`, except those in `kept`. Folders and links stay. An open reader can't be
// seen, so the last read time (where the file system keeps it) stands in for it.
fn sweep_older_than(
    subdir: &str,
    max_age: std::time::Duration,
    now: std::time::SystemTime,
    kept: &BTreeSet<PathBuf>,
) {
    let Ok(entries) = std::fs::read_dir(cache_subdir(subdir)) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        let touched = [meta.modified().ok(), meta.accessed().ok()]
            .into_iter()
            .flatten()
            .max();
        let stale =
            touched.is_some_and(|at| now.duration_since(at).is_ok_and(|age| age >= max_age));
        if !meta.is_file() || !stale || kept.contains(&real(&path)) {
            continue;
        }
        if let Err(error) = std::fs::remove_file(&path) {
            tracing::debug!(%error, "failed to sweep old media file");
        }
    }
}

// Whether an hourly job that last ran at `last` (seconds, 0 for never) is due at `now`.
fn sweep_due(last: u64, now: u64) -> bool {
    last == 0 || now.saturating_sub(last) >= MEDIA_SWEEP_EVERY
}

/// Removes decrypted media files over three days old, at most once an hour. Media cache writers
/// call it. Without it, a run that stays open for days would pile up decrypted files that only
/// a start, sign-out or quit removes. Handed and held files stay.
pub(crate) fn sweep_old_media() {
    static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    use std::sync::atomic::Ordering::Relaxed;

    let now = std::time::SystemTime::now();
    let seconds = now
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let last = LAST.load(Relaxed);
    // One caller wins the hour. Two writers at once don't both sweep.
    if sweep_due(last, seconds)
        && LAST
            .compare_exchange(last, seconds, Relaxed, Relaxed)
            .is_ok()
    {
        sweep_older_than("media", MEDIA_MAX_AGE, now, &spared_files());
    }
}

/// Removes every decrypted file. It runs at start (for the last run) and at sign-out.
pub(crate) fn sweep_decrypted() {
    sweep_decrypted_sparing(&BTreeSet::new());
}

/// [`sweep_decrypted`] that keeps each file in `spared`, such as a recording that an expiry
/// keeps until the microphone has finished writing it.
pub(crate) fn sweep_decrypted_sparing(spared: &BTreeSet<PathBuf>) {
    forget_handed();
    let spared = spared.iter().map(|path| real(path)).collect();
    for subdir in DECRYPTED {
        sweep_except(subdir, &spared);
    }
}

/// Removes the decrypted files at quit, except those that another application can
/// still read. The next start takes them.
pub(crate) fn sweep_decrypted_at_quit() {
    let kept = handed_files();
    for subdir in DECRYPTED {
        sweep_except(subdir, &kept);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn test_subdir(tag: &str) -> String {
        format!("test-{tag}-{}", std::process::id())
    }

    fn mode_of(path: &Path) -> u32 {
        std::fs::metadata(path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777
    }

    #[test]
    fn private_cache_dir_owner_only() {
        let subdir = test_subdir("dir");
        let dir = private_cache_dir(&subdir).expect("cache dir");

        assert!(dir.starts_with(cache_root()));
        assert!(dir.ends_with(Path::new(crate::config::APP_ID).join(&subdir)));
        assert!(dir.is_dir());
        assert_eq!(mode_of(&dir), 0o700);

        std::fs::remove_dir_all(&dir).ok();
    }

    // A crop keeps each file in a folder of its own.
    #[test]
    fn sweep_takes_subfolders() {
        let subdir = test_subdir("sweep-folders");
        let dir = private_cache_dir(&subdir).expect("cache dir");
        let inner = dir.join("0123");
        create_private_dir(&inner).expect("inner");
        write_private(&inner.join("cat.png"), b"x").expect("write");
        write_private(&dir.join("loose.bin"), b"y").expect("write");
        sweep(&subdir);
        assert_eq!(std::fs::read_dir(&dir).expect("listed").count(), 0);
        assert!(DECRYPTED.contains(&"crops") && DECRYPTED.contains(&"trims"));
        std::fs::remove_dir_all(&dir).expect("the test folder goes");
    }

    #[test]
    fn private_write_owner_only() {
        let subdir = test_subdir("write");
        let dir = private_cache_dir(&subdir).expect("cache dir");
        let path = dir.join("secret.bin");

        write_private(&path, b"payload").expect("write");
        assert_eq!(std::fs::read(&path).expect("read back"), b"payload");
        assert_eq!(mode_of(&path), 0o600);

        // Shorter content must fully replace the old bytes.
        write_private(&path, b"new").expect("rewrite");
        assert_eq!(std::fs::read(&path).expect("read back"), b"new");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn write_private_replaces_file_atomically() {
        let subdir = test_subdir("atomic");
        let dir = private_cache_dir(&subdir).expect("cache dir");
        let path = dir.join("session.json");
        write_private(&path, b"old token").expect("write");
        let old = dir.join("old-inode");
        std::fs::hard_link(&path, &old).expect("link");

        write_private(&path, b"new").expect("rewrite");

        assert_eq!(std::fs::read(&path).expect("read back"), b"new");
        assert_eq!(
            std::fs::read(&old).expect("read the old file"),
            b"old token",
            "old inode untouched"
        );
        let names: Vec<_> = std::fs::read_dir(&dir)
            .expect("read dir")
            .flatten()
            .map(|entry| entry.file_name())
            .collect();
        assert_eq!(names.len(), 2, "a temporary file stayed: {names:?}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn staging_file_partial_private() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let temp = staging_file_in(dir.path()).expect("a temporary file");
        let name = temp
            .path()
            .file_name()
            .and_then(|n| n.to_str())
            .expect("a name");
        assert!(
            name.starts_with(".breve-") && name.ends_with(".partial"),
            "{name}"
        );
        assert_eq!(mode_of(temp.path()), 0o600);
    }

    #[test]
    fn private_write_tightens_existing_file() {
        let subdir = test_subdir("tighten");
        let dir = private_cache_dir(&subdir).expect("cache dir");
        for (name, write) in [
            (
                "a",
                (|path: &Path| write_private(path, b"x")) as fn(&Path) -> std::io::Result<()>,
            ),
            ("b", |path: &Path| create_private(path).map(drop)),
        ] {
            let path = dir.join(name);
            std::fs::write(&path, b"open").expect("write");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).expect("chmod");
            write(&path).expect("private write");
            assert_eq!(mode_of(&path), 0o600, "{name} kept its wide mode");
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn quit_sweep_skips_handed_files() {
        let subdir = test_subdir("sweep-handed");
        let dir = private_cache_dir(&subdir).expect("cache dir");
        let handed = dir.join("handed.pdf");
        let folder = dir.join("0456");
        create_private_dir(&folder).expect("inner");
        let in_folder = folder.join("cut.png");
        for path in [&handed, &in_folder, &dir.join("other.mp4")] {
            write_private(path, b"x").expect("write");
        }
        mark_handed(&handed);
        mark_handed(&in_folder);
        sweep_except(&subdir, &handed_files());
        let mut left: Vec<_> = std::fs::read_dir(&dir)
            .expect("listed")
            .flatten()
            .map(|entry| entry.file_name())
            .collect();
        left.sort();
        assert_eq!(left, ["0456", "handed.pdf"]);
        forget_handed();
        assert!(handed_files().is_empty());
        sweep_except(&subdir, &handed_files());
        assert_eq!(std::fs::read_dir(&dir).expect("listed").count(), 0);
        std::fs::remove_dir_all(&dir).expect("the test folder goes");
    }

    #[test]
    fn deleted_handed_file_leaves_list() {
        let subdir = test_subdir("unmark");
        let dir = private_cache_dir(&subdir).expect("cache dir");
        let kept = dir.join("kept.img");
        let gone = dir.join("gone.img");
        for path in [&kept, &gone] {
            write_private(path, b"x").expect("write");
            mark_handed(path);
        }
        unmark_handed(&gone);
        let left = handed_files();
        assert!(left.contains(&real(&kept)));
        assert!(!left.contains(&real(&gone)));
        // A file already deleted is forgotten by the name it was handed under.
        std::fs::remove_file(&kept).expect("a deletion");
        unmark_handed(&kept);
        assert!(!handed_files().contains(&real(&dir).join("kept.img")));
        unmark_handed(&dir.join("never-handed.img"));
        std::fs::remove_dir_all(&dir).ok();
    }

    fn age_by(path: &Path, modified: std::time::Duration, read: std::time::Duration) {
        let now = std::time::SystemTime::now();
        let times = std::fs::FileTimes::new()
            .set_modified(now - modified)
            .set_accessed(now - read);
        std::fs::File::options()
            .write(true)
            .open(path)
            .and_then(|file| file.set_times(times))
            .expect("times of a file");
    }

    #[test]
    fn age_sweep_takes_untouched_files() {
        let subdir = test_subdir("age");
        let dir = private_cache_dir(&subdir).expect("cache dir");
        let day = std::time::Duration::from_hours(24);
        let week = day * 7;
        let names = ["old.mp4", "fresh.mp4", "read.mp4", "handed.pdf"];
        for name in names {
            write_private(&dir.join(name), b"x").expect("write");
        }
        age_by(&dir.join("old.mp4"), week, week);
        age_by(
            &dir.join("read.mp4"),
            week,
            std::time::Duration::from_secs(60),
        );
        age_by(&dir.join("handed.pdf"), week, week);
        let folder = dir.join("0123");
        create_private_dir(&folder).expect("inner");
        write_private(&folder.join("cut.png"), b"y").expect("write");
        let outside = tempfile::tempdir().expect("a folder outside");
        let target = outside.path().join("keep.txt");
        std::fs::write(&target, b"z").expect("write");
        std::os::unix::fs::symlink(&target, dir.join("link")).expect("a link");
        let handed = BTreeSet::from([real(&dir.join("handed.pdf"))]);

        sweep_older_than(&subdir, day, std::time::SystemTime::now(), &handed);

        assert!(!dir.join("old.mp4").exists(), "an old file stayed");
        for stays in ["fresh.mp4", "read.mp4", "handed.pdf", "0123", "link"] {
            assert!(dir.join(stays).symlink_metadata().is_ok(), "{stays} went");
        }
        assert!(target.exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn held_file_spared_until_released() {
        let dir = tempfile::tempdir().expect("a folder");
        let path = dir.path().join("shown.mp4");
        std::fs::write(&path, b"v").expect("write");
        let first = hold_media(&path);
        let second = hold_media(&path);
        assert!(spared_files().contains(&real(&path)));
        drop(first);
        assert!(spared_files().contains(&real(&path)), "one holder is left");
        drop(second);
        assert!(!spared_files().contains(&real(&path)));
    }

    #[test]
    fn age_sweep_missing_folder_noop() {
        let subdir = test_subdir("age-absent");
        sweep_older_than(
            &subdir,
            std::time::Duration::ZERO,
            std::time::SystemTime::now(),
            &BTreeSet::new(),
        );
        assert!(!cache_root()
            .join(crate::config::APP_ID)
            .join(&subdir)
            .exists());
    }

    #[test]
    fn media_cache_age_is_72_hours() {
        assert_eq!(MEDIA_MAX_AGE, std::time::Duration::from_hours(72));
    }

    #[test]
    fn media_sweep_runs_once_hour() {
        assert!(sweep_due(0, 5), "never ran");
        assert!(!sweep_due(1000, 1000 + MEDIA_SWEEP_EVERY - 1));
        assert!(sweep_due(1000, 1000 + MEDIA_SWEEP_EVERY));
        assert!(!sweep_due(5000, 4000), "clock went back");
    }

    // The cache is a folder of this test and needs a process of its own (nextest).
    // The assert stops it in a shared one.
    #[test]
    fn whole_sweep_takes_handed_files() {
        let cache = tempfile::tempdir().expect("a temporary cache");
        std::env::set_var("XDG_CACHE_HOME", cache.path());
        // Never the cache of the user who runs the test.
        assert!(cache_root().starts_with(cache.path()));
        let dir = private_cache_dir("media").expect("cache dir");
        let handed = dir.join("handed.pdf");
        write_private(&handed, b"x").expect("write");
        write_private(&dir.join("other.mp4"), b"y").expect("write");
        mark_handed(&handed);
        sweep_decrypted_at_quit();
        assert!(handed.exists());
        assert!(!dir.join("other.mp4").exists());
        sweep_decrypted();
        assert!(!handed.exists());
        assert!(handed_files().is_empty());
    }

    // The cache is a folder of this test and needs a process of its own (nextest).
    #[test]
    fn sweep_spares_recording_being_written() {
        let cache = tempfile::tempdir().expect("a temporary cache");
        std::env::set_var("XDG_CACHE_HOME", cache.path());
        assert!(cache_root().starts_with(cache.path()));
        let dir = private_cache_dir("voice").expect("cache dir");
        let live = dir.join("live.ogg");
        write_private(&live, b"x").expect("write");
        write_private(&dir.join("old.ogg"), b"y").expect("write");
        sweep_decrypted_sparing(&BTreeSet::from([live.clone()]));
        assert!(live.exists());
        assert!(!dir.join("old.ogg").exists());
    }

    #[test]
    fn sweep_removes_link_not_target() {
        let outside = tempfile::tempdir().expect("a folder outside");
        let target = outside.path().join("keep.txt");
        std::fs::write(&target, b"z").expect("write");
        let subdir = test_subdir("sweep-link");
        let dir = private_cache_dir(&subdir).expect("cache dir");
        std::os::unix::fs::symlink(&target, dir.join("link")).expect("a link");
        std::os::unix::fs::symlink(outside.path(), dir.join("folder")).expect("a link");
        sweep(&subdir);
        assert!(target.exists());
        assert_eq!(std::fs::read_dir(&dir).expect("listed").count(), 0);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn sweep_clears_leftover_files() {
        let subdir = test_subdir("sweep");
        let dir = private_cache_dir(&subdir).expect("cache dir");
        write_private(&dir.join("stale.mp4"), b"old run").expect("write");

        sweep(&subdir);

        assert_eq!(std::fs::read_dir(&dir).expect("read dir").count(), 0);
        std::fs::remove_dir_all(&dir).ok();
    }

    // The roots stay the XDG directories. A session, log and draft don't move.
    #[test]
    fn roots_match_xdg_dirs() {
        assert_eq!(data_root(), glib::user_data_dir());
        assert_eq!(cache_root(), glib::user_cache_dir());
        assert_eq!(config_root(), glib::user_config_dir());
    }

    #[test]
    fn sweep_missing_subdir_is_noop() {
        // Must not panic or create the directory.
        let subdir = test_subdir("absent");
        sweep(&subdir);
        let would_be = cache_root().join(crate::config::APP_ID).join(&subdir);
        assert!(!would_be.exists());
    }
}
