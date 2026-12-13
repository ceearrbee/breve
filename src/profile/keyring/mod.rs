//! Keyring items of a profile. A named profile adds a `profile` attribute. The default adds none.
//! Searches filter on it, as a keyring search matches an attribute subset.

#[cfg(windows)]
use crate::support::windows_keyring as oo7;
use std::collections::HashMap;

use super::Profile;

pub(crate) const ATTRIBUTE: &str = "profile";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    Own,
    Shared,
}

pub(crate) fn tag_of(profile: &Profile, scope: Scope) -> Option<&str> {
    let name = profile.name()?;
    match scope {
        Scope::Shared if !profile.isolated() => None,
        _ => Some(name.as_str()),
    }
}

pub(crate) fn attributes<'a>(
    mut base: HashMap<&'a str, &'a str>,
    tag: Option<&'a str>,
) -> HashMap<&'a str, &'a str> {
    match tag {
        Some(tag) => {
            base.insert(ATTRIBUTE, tag);
        }
        None => {
            base.remove(ATTRIBUTE);
        }
    }
    base
}

/// True when `attributes` carry the `profile` value `tag`, or none where `tag` is `None`.
pub(crate) fn belongs(tag: Option<&str>, attributes: &HashMap<String, String>) -> bool {
    attributes.get(ATTRIBUTE).map(String::as_str) == tag
}

pub(crate) async fn search(
    keyring: &oo7::Keyring,
    base: HashMap<&str, &str>,
    scope: Scope,
) -> oo7::Result<Vec<oo7::Item>> {
    search_for(keyring, base, tag_of(super::current(), scope)).await
}

pub(crate) async fn delete(
    keyring: &oo7::Keyring,
    base: HashMap<&str, &str>,
    scope: Scope,
) -> oo7::Result<()> {
    delete_for(keyring, base, tag_of(super::current(), scope)).await
}

pub(crate) async fn store(
    keyring: &oo7::Keyring,
    label: &str,
    base: HashMap<&str, &str>,
    secret: impl Into<oo7::Secret>,
    scope: Scope,
) -> oo7::Result<()> {
    store_for(
        keyring,
        label,
        base,
        secret,
        tag_of(super::current(), scope),
    )
    .await
}

// Test keyring file for systems with no Secret Service.
const TEST_FILE: &str = "BREVE_KEYRING_FILE";

// Fixed password, so the file's contents are effectively plain text.
const TEST_SECRET: &str = "breve-test-keyring";

fn file_keyring_path(value: Option<&std::ffi::OsStr>) -> Option<std::path::PathBuf> {
    value.filter(|v| !v.is_empty()).map(Into::into)
}

async fn open_file(path: &std::path::Path) -> oo7::Result<oo7::Keyring> {
    let file = oo7::file::Keyring::load(path, oo7::Secret::text(TEST_SECRET)).await?;
    Ok(oo7::Keyring::File(std::sync::Arc::new(file)))
}

// The file keyring has a fixed password, so it is never allowed in a published build.
fn file_keyring_allowed() -> bool {
    file_keyring_allowed_for(cfg!(debug_assertions), cfg!(feature = "test-keyring"))
}

fn file_keyring_allowed_for(debug: bool, test_keyring: bool) -> bool {
    debug || test_keyring
}

// An oo7 file instance refuses to write once another instance has written the file.
static FILE: tokio::sync::Mutex<Slot> = tokio::sync::Mutex::const_new(Slot {
    held: None,
    handed: Vec::new(),
    writing: false,
});

// `handed` is every live copy `open` gave out, so a stale or failed one is swapped on next use.
// `writing` stays set when a write's future is dropped mid-write, so `open` loads again.
struct Slot {
    held: Option<Held>,
    handed: Vec<std::sync::Weak<oo7::file::Keyring>>,
    writing: bool,
}

impl Slot {
    fn hand(&mut self, file: &std::sync::Arc<oo7::file::Keyring>) {
        self.handed.retain(|weak| weak.strong_count() > 0);
        self.handed.push(std::sync::Arc::downgrade(file));
    }

    fn gave(&mut self, file: &std::sync::Arc<oo7::file::Keyring>) -> bool {
        self.handed.retain(|weak| weak.strong_count() > 0);
        let file = std::sync::Arc::as_ptr(file);
        self.handed
            .iter()
            .any(|weak| std::ptr::eq(weak.as_ptr(), file))
    }
}

// Modified time, length and inode. oo7 writes by rename, so a same-length write in the same
// time tick still changes the inode.
type Stamp = Option<(std::time::SystemTime, u64, u64)>;

// `stamp` is the file's stamp as `file` knows it.
struct Held {
    source: Source,
    file: std::sync::Arc<oo7::file::Keyring>,
    stamp: Stamp,
}

// Where the file keyring loads from: the test file, or what oo7 picks (a file in Flatpak).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Source {
    Test(std::path::PathBuf),
    Default,
}

impl Source {
    fn path(&self) -> Option<std::borrow::Cow<'_, std::path::Path>> {
        match self {
            Self::Test(path) => Some(path.into()),
            #[cfg(not(windows))]
            Self::Default => oo7_default_path().map(Into::into),
            #[cfg(windows)]
            Self::Default => None,
        }
    }

    async fn load(&self) -> oo7::Result<oo7::Keyring> {
        match self {
            Self::Test(path) => open_file(path).await,
            Self::Default => oo7::Keyring::new().await,
        }
    }
}

// oo7's file in a sandbox: `keyrings/default.keyring` in its data directory. oo7 exports the
// path only behind its `unstable` feature.
#[cfg(not(windows))]
fn oo7_default_path() -> Option<std::path::PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let data = set("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| Some(std::path::PathBuf::from(set("HOME")?).join(".local/share")))?;
    Some(data.join("keyrings/default.keyring"))
}

/// The keyring every item goes through. With `BREVE_KEYRING_FILE` set, where allowed, that file.
pub(crate) async fn open() -> oo7::Result<oo7::Keyring> {
    Box::pin(shared_file(&FILE, source())).await
}

fn source() -> Source {
    match file_keyring_path(std::env::var_os(TEST_FILE).as_deref()) {
        Some(path) if file_keyring_allowed() => Source::Test(path),
        _ => Source::Default,
    }
}

// Profile processes of one app share its file keyring. A write holds an OS lock on
// `<file>.lock`, so another process can't write between its read and its rename.
async fn other_processes(keyring: &oo7::Keyring) -> oo7::Result<Option<std::fs::File>> {
    let oo7::Keyring::File(file) = keyring else {
        return Ok(None);
    };
    if !FILE.lock().await.gave(file) {
        return Ok(None);
    }
    let Some(path) = source().path().map(std::borrow::Cow::into_owned) else {
        return Ok(None);
    };
    let mut name = path.into_os_string();
    name.push(".lock");
    let name = std::path::PathBuf::from(name);
    if let Some(dir) = name.parent() {
        std::fs::create_dir_all(dir).map_err(io_error)?;
    }
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&name)
        .map_err(io_error)?;
    // Polled: a blocking wait outlives a timed-out write and holds a runtime thread.
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(Some(lock)),
            Err(std::fs::TryLockError::WouldBlock) => {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            Err(std::fs::TryLockError::Error(error)) => return Err(io_error(error)),
        }
    }
}

#[cfg(not(windows))]
fn io_error(error: std::io::Error) -> oo7::Error {
    oo7::file::Error::from(error).into()
}

#[cfg(windows)]
fn io_error(error: std::io::Error) -> oo7::Error {
    error.into()
}

async fn stamp_of(path: Option<&std::path::Path>) -> Stamp {
    let Ok(meta) = tokio::fs::metadata(path?).await else {
        return None;
    };
    #[cfg(unix)]
    let node = std::os::unix::fs::MetadataExt::ino(&meta);
    #[cfg(not(unix))]
    let node = 0;
    match meta.modified() {
        Ok(modified) => Some((modified, meta.len(), node)),
        Err(_) => None,
    }
}

// oo7 reads only the copy it loaded, so a file another process changed loads again.
async fn shared_file(slot: &tokio::sync::Mutex<Slot>, source: Source) -> oo7::Result<oo7::Keyring> {
    let mut slot = slot.lock().await;
    let path = source.path();
    let mut stamp = stamp_of(path.as_deref()).await;
    if let Some(current) = slot
        .held
        .as_ref()
        .filter(|held| !slot.writing && held.source == source && held.stamp == stamp)
    {
        return Ok(oo7::Keyring::File(std::sync::Arc::clone(&current.file)));
    }
    slot.held = None;
    slot.writing = false;
    // A write between the two stamps leaves the copy's age unknown, so it loads again.
    let mut tries = 0;
    loop {
        let keyring = source.load().await?;
        let oo7::Keyring::File(file) = &keyring else {
            return Ok(keyring);
        };
        slot.hand(file);
        let after = stamp_of(path.as_deref()).await;
        if after == stamp {
            slot.held = Some(Held {
                source,
                file: std::sync::Arc::clone(file),
                stamp,
            });
            return Ok(keyring);
        }
        tries += 1;
        if tries == 3 {
            return Ok(keyring);
        }
        stamp = after;
    }
}

// A copy `open` gave out is swapped for the current one, while another keyring is kept (`None`).
async fn fresh_handle(keyring: &oo7::Keyring) -> oo7::Result<Option<oo7::Keyring>> {
    let oo7::Keyring::File(file) = keyring else {
        return Ok(None);
    };
    if !FILE.lock().await.gave(file) {
        return Ok(None);
    }
    Box::pin(open()).await.map(Some)
}

// Another process wrote the file since this instance loaded it.
#[cfg(not(windows))]
fn is_stale<T>(result: &oo7::Result<T>) -> bool {
    matches!(
        result,
        Err(oo7::Error::File(oo7::file::Error::TargetFileChanged(_)))
    )
}

#[cfg(windows)]
fn is_stale<T>(result: &oo7::Result<T>) -> bool {
    matches!(result, Err(oo7::Error::Changed))
}

// oo7 changes its copy before it writes, so after any failure the copy may differ from the file,
// and the next `open` reloads it. A write through the held copy moves its stamp, so it stays held.
// A keyring `open` didn't give out leaves the slot alone.
async fn write(keyring: &oo7::Keyring, change: &Change<'_>, tag: Option<&str>) -> oo7::Result<()> {
    let shared = match keyring {
        oo7::Keyring::File(file) => {
            let mut slot = FILE.lock().await;
            let gave = slot.gave(file);
            slot.writing |= gave;
            gave
        }
        oo7::Keyring::DBus(_) => false,
    };
    let result = apply(keyring, change, tag).await;
    if !shared {
        return result;
    }
    let mut slot = FILE.lock().await;
    slot.writing = false;
    if result.is_err() {
        slot.held = None;
    } else if let (oo7::Keyring::File(file), Some(current)) = (keyring, slot.held.as_mut()) {
        if std::sync::Arc::ptr_eq(file, &current.file) {
            current.stamp = stamp_of(current.source.path().as_deref()).await;
        }
    }
    result
}

// Each write and delete runs alone, and so does a file read. An overlapping write misses the
// item the other adds, the file backend deletes by a position the other can shift, and a read
// mid-write would load a copy the writer then makes stale.
static WRITES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

enum Change<'a> {
    Store {
        label: &'a str,
        base: HashMap<&'a str, &'a str>,
        secret: oo7::Secret,
    },
    Delete(HashMap<&'a str, &'a str>),
    // Every item of the profile.
    Forget(&'a str),
}

// The handle is checked under both locks, so a write that lands while this waits is seen.
async fn change(keyring: &oo7::Keyring, change: &Change<'_>, tag: Option<&str>) -> oo7::Result<()> {
    let _one_at_a_time = WRITES.lock().await;
    let _other_processes = other_processes(keyring).await?;
    let fresh = fresh_handle(keyring).await?;
    let keyring = fresh.as_ref().unwrap_or(keyring);
    let first = write(keyring, change, tag).await;
    if !is_stale(&first) {
        return first;
    }
    // Only a writer outside Breve, which takes no lock, gets here.
    let again = Box::pin(open()).await?;
    write(&again, change, tag).await
}

async fn apply(keyring: &oo7::Keyring, change: &Change<'_>, tag: Option<&str>) -> oo7::Result<()> {
    match change {
        Change::Store {
            label,
            base,
            secret,
        } => Box::pin(store_in(keyring, label, base, secret.clone(), tag)).await,
        Change::Delete(base) => delete_in(keyring, base, tag).await,
        Change::Forget(name) => forget_in(keyring, name).await,
    }
}

pub(crate) async fn forget_profile(name: &super::ProfileName) -> oo7::Result<()> {
    forget_for(&open().await?, name.as_str()).await
}

async fn forget_for(keyring: &oo7::Keyring, tag: &str) -> oo7::Result<()> {
    change(keyring, &Change::Forget(tag), Some(tag)).await
}

async fn forget_in(keyring: &oo7::Keyring, tag: &str) -> oo7::Result<()> {
    let doomed = |held: &HashMap<String, String>| {
        held.get("application").map(String::as_str) == Some(crate::config::APP_ID)
            && belongs(Some(tag), held)
    };
    match keyring {
        oo7::Keyring::File(file) => {
            let places: Vec<usize> = file
                .items()
                .await?
                .into_iter()
                .enumerate()
                .filter_map(|(place, item)| doomed(&owned_attributes(&item.ok()?)).then_some(place))
                .collect();
            for place in places.into_iter().rev() {
                file.delete_item_index(place).await?;
            }
        }
        oo7::Keyring::DBus(_) => {
            let wanted = HashMap::from([("application", crate::config::APP_ID), (ATTRIBUTE, tag)]);
            for item in keyring.search_items(&wanted).await? {
                if doomed(&item.attributes().await?) {
                    item.delete().await?;
                }
            }
        }
    }
    Ok(())
}

fn owned_attributes(item: &oo7::file::Item) -> HashMap<String, String> {
    item.attributes()
        .iter()
        .map(|(key, value)| (key.clone(), value.to_string()))
        .collect()
}

/// Items of `base` for `tag`, newest first.
// A stop between the write and the delete of a replace leaves two items, so readers take the first.
pub(crate) async fn search_for(
    keyring: &oo7::Keyring,
    base: HashMap<&str, &str>,
    tag: Option<&str>,
) -> oo7::Result<Vec<oo7::Item>> {
    let _no_write = match keyring {
        oo7::Keyring::File(_) => Some(WRITES.lock().await),
        oo7::Keyring::DBus(_) => None,
    };
    let fresh = fresh_handle(keyring).await?;
    search_in(fresh.as_ref().unwrap_or(keyring), base, tag).await
}

async fn search_in(
    keyring: &oo7::Keyring,
    base: HashMap<&str, &str>,
    tag: Option<&str>,
) -> oo7::Result<Vec<oo7::Item>> {
    let mut kept = Vec::new();
    for item in keyring.search_items(&attributes(base, tag)).await? {
        if belongs(tag, &item.attributes().await?) {
            kept.push((age_of(&item).await, item));
        }
    }
    // The file backend adds a new item at the end and counts whole seconds. Among equal ages the
    // later position is the newer one.
    if matches!(keyring, oo7::Keyring::File(_)) {
        kept.reverse();
    }
    Ok(newest_first(kept))
}

// An item's recency: modified time, then created time. An unreadable time is `None` and sorts
// before every time. The D-Bus service lists equal times in no fixed order. The object path breaks
// the tie (shorter first, then text order, as its counter grows).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Age {
    modified: Option<std::time::Duration>,
    created: Option<std::time::Duration>,
    path: (usize, String),
}

async fn age_of(item: &oo7::Item) -> Age {
    let path = match item {
        oo7::Item::DBus(item) => item.path().to_string(),
        oo7::Item::File(..) => String::new(),
    };
    Age {
        modified: item.modified().await.ok(),
        created: item.created().await.ok(),
        path: (path.len(), path),
    }
}

// Items of the same age keep their order.
fn newest_first<T>(mut items: Vec<(Age, T)>) -> Vec<T> {
    items.sort_by(|a, b| b.0.cmp(&a.0));
    items.into_iter().map(|(_, item)| item).collect()
}

async fn file_places(
    file: &oo7::file::Keyring,
    base: &HashMap<&str, &str>,
    tag: Option<&str>,
) -> oo7::Result<Vec<usize>> {
    let wanted = attributes(base.clone(), tag);
    let mut places = Vec::new();
    for (place, item) in file.items().await?.into_iter().enumerate() {
        let Ok(item) = item else {
            continue;
        };
        let held = owned_attributes(&item);
        let all = wanted
            .iter()
            .all(|(key, value)| held.get(*key).map(String::as_str) == Some(*value));
        if all && belongs(tag, &held) {
            places.push(place);
        }
    }
    Ok(places)
}

pub(crate) async fn delete_for(
    keyring: &oo7::Keyring,
    base: HashMap<&str, &str>,
    tag: Option<&str>,
) -> oo7::Result<()> {
    change(keyring, &Change::Delete(base), tag).await
}

// The file backend deletes by a subset match of attributes, which would also delete other
// profiles' items. This deletes by position instead.
async fn delete_in(
    keyring: &oo7::Keyring,
    base: &HashMap<&str, &str>,
    tag: Option<&str>,
) -> oo7::Result<()> {
    match keyring {
        oo7::Keyring::File(file) => {
            for place in file_places(file, base, tag).await?.into_iter().rev() {
                file.delete_item_index(place).await?;
            }
        }
        oo7::Keyring::DBus(_) => {
            for item in search_in(keyring, base.clone(), tag).await? {
                item.delete().await?;
            }
        }
    }
    Ok(())
}

/// Writes the item of `base` for `tag`, then deletes the items it replaces. A stop between the two
/// steps leaves an item and never none. The keyring's own replace would take every item whose
/// attributes contain `base`.
pub(crate) async fn store_for(
    keyring: &oo7::Keyring,
    label: &str,
    base: HashMap<&str, &str>,
    secret: impl Into<oo7::Secret>,
    tag: Option<&str>,
) -> oo7::Result<()> {
    let secret = secret.into();
    Box::pin(change(
        keyring,
        &Change::Store {
            label,
            base,
            secret,
        },
        tag,
    ))
    .await
}

async fn store_in(
    keyring: &oo7::Keyring,
    label: &str,
    base: &HashMap<&str, &str>,
    secret: oo7::Secret,
    tag: Option<&str>,
) -> oo7::Result<()> {
    let full = attributes(base.clone(), tag);
    match keyring {
        oo7::Keyring::File(file) => {
            let old = file_places(file, base, tag).await?;
            // The new item goes to the end and keeps the old positions valid.
            file.create_item(label, &full, secret, false).await?;
            for place in old.into_iter().rev() {
                file.delete_item_index(place).await?;
            }
        }
        oo7::Keyring::DBus(_) => {
            let old = search_in(keyring, base.clone(), tag).await?;
            keyring.create_item(label, &full, secret, false).await?;
            for item in old {
                item.delete().await?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
