//! Voice messages kept across a session expiry, as audio and a manifest in a private folder per
//! account. Sign-out or another account deletes them, and so does age past [`MAX_AGE`].

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use super::recorder::Recording;

const MANIFEST: &str = "index.json";
// An unparsable manifest moves here, which keeps the next write from erasing it. It goes with
// the folder.
const SET_ASIDE: &str = "index.json.bad";

// How long a kept recording waits for its conversation. Plain audio stays on disk until then.
const MAX_AGE: Duration = Duration::from_hours(24 * 7);

#[derive(Serialize, Deserialize)]
struct Manifest {
    user: String,
    entries: BTreeMap<String, Vec<Entry>>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    // A plain file name in the folder.
    file: String,
    length_ms: u64,
    levels: Vec<f32>,
}

#[derive(Debug, PartialEq, Eq)]
enum Missed {
    Gone,
    // The copy or the manifest write failed, but the recording is still kept.
    Failed,
}

struct Store {
    dir: PathBuf,
    user: String,
    // Recordings whose forget failed. This run doesn't offer them again for this account.
    skipped: RefCell<HashSet<String>>,
}

impl Store {
    fn new(dir: PathBuf, user: &str) -> Self {
        Self {
            dir,
            user: user.to_owned(),
            skipped: RefCell::default(),
        }
    }

    fn empty(&self) -> Manifest {
        Manifest {
            user: self.user.clone(),
            entries: BTreeMap::new(),
        }
    }

    // The manifest as written, whichever account wrote it. `None` if missing or unparsable, and an
    // unparsable one moves to [`SET_ASIDE`]. Any other read error is returned.
    fn read_any(&self) -> io::Result<Option<Manifest>> {
        let path = self.dir.join(MANIFEST);
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                if let Ok(manifest) = serde_json::from_str(&text) {
                    Ok(Some(manifest))
                } else {
                    // The parse error quotes the manifest, which names rooms.
                    tracing::warn!("kept voice manifest unparsable; set aside");
                    std::fs::rename(&path, self.dir.join(SET_ASIDE))?;
                    Ok(None)
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    // The manifest of this account. A folder of another account is deleted and reads as empty.
    // With no manifest, or an unparsable one (another version wrote it), the audio stays for
    // the age sweep. Any other read error is returned.
    fn load(&self) -> io::Result<Manifest> {
        match self.read_any()? {
            Some(manifest) if manifest.user == self.user => Ok(manifest),
            Some(_) => Ok(self.reset()),
            None => Ok(self.empty()),
        }
    }

    fn reset(&self) -> Manifest {
        clear_dir(&self.dir);
        self.empty()
    }

    // Writes `manifest`, or removes the folder when it has no entry. The manifest goes first. A
    // failed delete then leaves audio that no manifest names.
    fn save(&self, manifest: &Manifest) -> io::Result<()> {
        #[cfg(test)]
        if FAIL_SAVE.get() {
            return Err(io::Error::from(io::ErrorKind::StorageFull));
        }
        if manifest.entries.is_empty() {
            crate::support::files::remove_if_present(&self.dir.join(MANIFEST))?;
            clear_dir(&self.dir);
            return Ok(());
        }
        let text = serde_json::to_vec(manifest).map_err(io::Error::other)?;
        crate::support::paths::write_private(&self.dir.join(MANIFEST), &text)
    }

    fn keys(&self) -> Vec<String> {
        match self.load() {
            Ok(manifest) => manifest.entries.into_keys().collect(),
            Err(error) => {
                tracing::warn!(%error, "failed to read kept voice messages");
                Vec::new()
            }
        }
    }

    // Copies `recording` into the folder under `key`, after any earlier one. If the copy fails
    // (a full disk) the file is moved in instead, which can take the caller's file.
    fn stash(&self, key: &str, recording: &Recording) -> io::Result<()> {
        let bytes = std::fs::read(&recording.path)?;
        let mut manifest = self.load()?;
        crate::support::paths::create_private_dir(&self.dir)?;
        let file = format!("{:016x}.ogg", rand::random::<u64>());
        let target = self.dir.join(&file);
        let moved = match copy_audio(&target, &bytes) {
            Ok(()) => false,
            Err(error) => {
                std::fs::rename(&recording.path, &target).map_err(|_| error)?;
                // A rename keeps the old time, which the age sweep reads.
                crate::logging::warn_err(
                    "failed to restart age of kept voice message",
                    touch(&target),
                );
                true
            }
        };
        let entry = Entry {
            file: file.clone(),
            length_ms: u64::try_from(recording.length.as_millis()).unwrap_or(u64::MAX),
            levels: recording.levels.clone(),
        };
        manifest
            .entries
            .entry(key.to_owned())
            .or_default()
            .push(entry);
        if let Err(error) = self.save(&manifest) {
            if moved {
                crate::logging::warn_err(
                    "failed to move voice message back",
                    std::fs::rename(&target, &recording.path),
                );
            } else {
                remove_audio(&self.dir, &file);
            }
            return Err(error);
        }
        Ok(())
    }

    // Copies the oldest recording of `key` into `into`, a voice cache folder, under the name
    // [`Self::forget`] takes. The kept copy stays until then: a quit sweeps the voice cache.
    fn take(&self, key: &str, into: &Path) -> Result<(String, Recording), Missed> {
        let mut manifest = self.load().map_err(|error| {
            tracing::warn!(%error, "failed to read kept voice messages");
            Missed::Failed
        })?;
        let (entry, bytes) = loop {
            let entries = manifest.entries.get(key).ok_or(Missed::Gone)?;
            let skipped = self.skipped.borrow();
            let entry = entries
                .iter()
                .find(|entry| !skipped.contains(&entry.file))
                .cloned()
                .ok_or(Missed::Failed)?;
            drop(skipped);
            match plain_file(&self.dir, &entry.file).map(std::fs::read) {
                Some(Ok(bytes)) => break (entry, bytes),
                Some(Err(error)) if error.kind() != io::ErrorKind::NotFound => {
                    tracing::warn!(%error, "failed to read kept voice message");
                    return Err(Missed::Failed);
                }
                // A missing file, or a name that points outside the folder, can't come back.
                _ => {
                    remove_entry(&mut manifest, key, &entry.file);
                    crate::logging::warn_err(
                        "failed to save kept voice messages",
                        self.save(&manifest),
                    );
                }
            }
        };
        // The age limit of every recording of `key` counts from the last restore. A skipped
        // one was sent already and ages out.
        let skipped = self.skipped.borrow();
        let waiting = manifest.entries.get(key).into_iter().flatten();
        for waiting in waiting.filter(|entry| !skipped.contains(&entry.file)) {
            if let Some(Err(error)) = plain_file(&self.dir, &waiting.file).map(|path| touch(&path))
            {
                tracing::warn!(%error, "failed to restart age of kept voice message");
            }
        }
        drop(skipped);
        let target = into.join(format!("kept-{:016x}.ogg", rand::random::<u64>()));
        if let Err(error) = crate::support::paths::write_private(&target, &bytes) {
            tracing::warn!(%error, "failed to copy kept voice message back");
            return Err(Missed::Failed);
        }
        let recording = Recording {
            path: target,
            length: Duration::from_millis(entry.length_ms),
            levels: entry.levels,
        };
        Ok((entry.file, recording))
    }

    // Deletes the recording `file` of `key` once it was sent or deleted. On failure this run
    // skips it, and a restart offers it again.
    fn forget(&self, key: &str, file: &str) -> io::Result<()> {
        let result = self.forget_now(key, file);
        if result.is_err() {
            self.skipped.borrow_mut().insert(file.to_owned());
        }
        result
    }

    // The audio goes first. An entry whose audio is gone is never offered again, which keeps a
    // failed manifest write from bringing back a sent recording.
    fn forget_now(&self, key: &str, file: &str) -> io::Result<()> {
        let mut manifest = self.load()?;
        if !remove_entry(&mut manifest, key, file) {
            return Ok(());
        }
        if let Some(path) = plain_file(&self.dir, file) {
            crate::support::files::remove_if_present(&path)?;
        }
        self.save(&manifest)
    }

    // Deletes each `.ogg` file over `max_age` old at `now` and each half-written file, then the
    // entries whose audio went. Audio that no entry names waits for the same age: a manifest
    // of another version names nothing.
    fn prune(&self, max_age: Duration, now: SystemTime) {
        self.remove_old_files(max_age, now);
        let mut manifest = match self.load() {
            Ok(manifest) => manifest,
            Err(error) => {
                tracing::warn!(%error, "failed to read kept voice messages");
                return;
            }
        };
        let count = |manifest: &Manifest| manifest.entries.values().map(Vec::len).sum::<usize>();
        let before = count(&manifest);
        for entries in manifest.entries.values_mut() {
            entries.retain(|entry| {
                plain_file(&self.dir, &entry.file).is_some_and(|path| path.exists())
            });
        }
        manifest.entries.retain(|_, entries| !entries.is_empty());
        if count(&manifest) != before {
            crate::logging::warn_err("failed to save kept voice messages", self.save(&manifest));
        } else if before == 0 && !self.contains_audio() {
            crate::logging::warn_err(
                "failed to delete set-aside voice manifest",
                crate::support::files::remove_if_present(&self.dir.join(SET_ASIDE)),
            );
        }
    }

    // An unreadable folder counts as holding audio, so nothing is deleted.
    fn contains_audio(&self) -> bool {
        std::fs::read_dir(&self.dir).map_or(true, |entries| {
            entries
                .flatten()
                .any(|entry| entry.file_name().to_str().is_some_and(is_ogg))
        })
    }

    fn remove_old_files(&self, max_age: Duration, now: SystemTime) {
        self.remove_files(|name, path| {
            is_staging(name) || (is_ogg(name) && older(path, max_age, now))
        });
    }

    fn remove_files(&self, doomed: impl Fn(&str, &Path) -> bool) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if entry.file_type().is_ok_and(|kind| kind.is_file())
                && doomed(name, entry.path().as_path())
            {
                remove_audio(&self.dir, name);
            }
        }
    }
}

// Starts the age limit of the file at `path` now.
fn touch(path: &Path) -> io::Result<()> {
    std::fs::File::options()
        .append(true)
        .open(path)
        .and_then(|file| file.set_modified(SystemTime::now()))
}

fn copy_audio(target: &Path, bytes: &[u8]) -> io::Result<()> {
    #[cfg(test)]
    if FAIL_COPY.get() {
        return Err(io::Error::from(io::ErrorKind::StorageFull));
    }
    crate::support::paths::write_private(target, bytes)
}

#[cfg(test)]
thread_local! {
    static FAIL_COPY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FAIL_SAVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// Removes the entry `file` of `key`, and `key` with its last entry. Whether it was there.
fn remove_entry(manifest: &mut Manifest, key: &str, file: &str) -> bool {
    let Some(entries) = manifest.entries.get_mut(key) else {
        return false;
    };
    let before = entries.len();
    entries.retain(|entry| entry.file != file);
    let removed = entries.len() != before;
    if entries.is_empty() {
        manifest.entries.remove(key);
    }
    removed
}

// A half-written file of [`crate::support::paths::write_private`].
fn is_staging(name: &str) -> bool {
    use crate::support::paths::{STAGING_PREFIX, STAGING_SUFFIX};
    name.starts_with(STAGING_PREFIX) && name.ends_with(STAGING_SUFFIX)
}

// Whether `path` was last written more than `max_age` before `now`. An unreadable file is not old.
fn older(path: &Path, max_age: Duration, now: SystemTime) -> bool {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .is_ok_and(|at| now.duration_since(at).is_ok_and(|age| age > max_age))
}

// `dir/name` if `name` is one plain file name. A manifest therefore can't name a path outside.
fn plain_file(dir: &Path, name: &str) -> Option<PathBuf> {
    let plain = Path::new(name)
        .file_name()
        .is_some_and(|leaf| leaf == std::ffi::OsStr::new(name));
    plain.then(|| dir.join(name))
}

fn remove_audio(dir: &Path, name: &str) {
    if let Some(path) = plain_file(dir, name) {
        crate::logging::warn_err(
            "failed to delete kept voice message",
            crate::support::files::remove_if_present(&path),
        );
    }
}

fn is_ogg(name: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("ogg"))
}

fn clear_dir(dir: &Path) {
    crate::logging::warn_err(
        "failed to delete kept voice messages",
        crate::support::files::remove_dir_if_present(dir),
    );
}

thread_local! {
    // `None` before a session starts and after a sign-out.
    static STORE: RefCell<Option<Store>> = const { RefCell::new(None) };
    // The keys in the folder, so opening a conversation reads no file.
    static KEYS: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

fn default_dir() -> PathBuf {
    crate::support::paths::profile_dir(&crate::support::paths::data_root()).join("voice-kept")
}

/// Runs at app start, with no account yet. Deletes audio past [`MAX_AGE`] for any account.
pub(in crate::chat) fn prune_at_start() {
    Store::new(default_dir(), "").remove_old_files(MAX_AGE, SystemTime::now());
}

/// Starts a session for `user` and deletes recordings of another account or past [`MAX_AGE`].
pub(in crate::chat) fn begin_session(user: &str) {
    begin_session_in(default_dir(), user);
}

fn begin_session_in(dir: PathBuf, user: &str) {
    let store = Store::new(dir, user);
    // A sign-in after an expiry: the failed forgets of the same account still stand.
    if let Some(old) = STORE.take().filter(|old| old.user == user) {
        store.skipped.replace(old.skipped.take());
    }
    store.prune(MAX_AGE, SystemTime::now());
    KEYS.replace(store.keys().into_iter().collect());
    STORE.replace(Some(store));
}

pub(in crate::chat) fn has(key: &str) -> bool {
    KEYS.with(|keys| keys.borrow().contains(key))
}

/// Keeps `recording` for `key`. `false` after a sign-out or a failed write.
pub(in crate::chat) fn stash(key: &str, recording: &Recording) -> bool {
    let kept = STORE.with(|store| {
        let store = store.borrow();
        let store = store.as_ref()?;
        store
            .stash(key, recording)
            .map_err(|error| tracing::warn!(%error, "failed to keep voice message"))
            .ok()
    });
    if kept.is_some() {
        KEYS.with(|keys| keys.borrow_mut().insert(key.to_owned()));
    }
    kept.is_some()
}

/// A copy of the oldest recording kept for `key`, in the voice cache, with the name that
/// [`forget`] takes. It stays kept until then.
pub(in crate::chat) fn take(key: &str) -> Option<(String, Recording)> {
    if !has(key) {
        return None;
    }
    let into = crate::support::paths::private_cache_dir("voice")?;
    let taken = STORE.with(|store| Some(store.borrow().as_ref()?.take(key, &into)));
    match taken? {
        Ok(taken) => Some(taken),
        Err(Missed::Gone) => {
            reload_keys();
            None
        }
        // Still kept, and the next open of the conversation tries again.
        Err(Missed::Failed) => None,
    }
}

/// A bar closed on the recording `file`. Its age limit restarts now.
pub(in crate::chat) fn refresh(file: &str) {
    let path = STORE.with(|store| plain_file(&store.borrow().as_ref()?.dir, file));
    if let Some(Err(error)) = path.map(|path| touch(&path)) {
        tracing::warn!(%error, "failed to restart age of kept voice message");
    }
}

/// The recording `file` kept for `key` was sent or deleted. On failure it stays on disk, and
/// only the next app start offers it again.
pub(in crate::chat) fn forget(key: &str, file: &str) {
    let result = STORE.with(|store| store.borrow().as_ref().map(|store| store.forget(key, file)));
    if let Err(error) = result.unwrap_or(Ok(())) {
        tracing::warn!(%error, "failed to delete kept voice message");
        return;
    }
    reload_keys();
}

#[cfg(test)]
pub(in crate::chat) fn age_all(by: Duration) {
    let dir = default_dir();
    for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        std::fs::File::options()
            .append(true)
            .open(entry.path())
            .and_then(|file| file.set_modified(SystemTime::now() - by))
            .expect("a time of change");
    }
}

fn reload_keys() {
    let keys = STORE.with(|store| store.borrow().as_ref().map(Store::keys));
    KEYS.replace(keys.unwrap_or_default().into_iter().collect());
}

/// On sign-out, deletes every kept recording. None is kept until the next session.
pub(in crate::chat) fn clear() {
    clear_dir(&default_dir());
    STORE.replace(None);
    KEYS.with(|keys| keys.borrow_mut().clear());
}

#[cfg(test)]
mod tests;
