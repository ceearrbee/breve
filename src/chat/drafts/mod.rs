//! Per-conversation drafts, kept across restarts in the SDK's encrypted state store
//! (`Room::save_composer_draft`). Device-only, wiped at sign-out, never logged.

mod store;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use matrix_sdk::Client;

const SAVE_DELAY_MS: u64 = 900;

// Keys typed after the first wait this long before other views hear of them.
const SHARE_DELAY_MS: u64 = 300;

// Separates room ID and thread root in a key. No room ID contains it.
const THREAD_MARK: char = '|';

const QUIT_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

thread_local! {
    static DRAFTS: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
    static DIRTY: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    static FAILS: RefCell<HashMap<String, u8>> = RefCell::new(HashMap::new());
    // `None` before [`load`], and keys typed earlier wait in [`DIRTY`].
    static CLIENT: RefCell<Option<Client>> = const { RefCell::new(None) };
    // Each logout starts a new epoch, so a late read from the last session is dropped.
    static EPOCH: crate::support::generation::Generation = const { crate::support::generation::Generation::new() };
    static SCHEDULE_WRITE: Box<dyn Fn()> =
        Box::new(crate::support::debounce::coalesce(SAVE_DELAY_MS, write_now));
    // Set between a sign-out and the next [`load`], and changes are dropped meanwhile.
    static SIGNED_OUT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static SCHEDULED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static SCHEDULE_SHARE: Box<dyn Fn()> = Box::new(crate::support::debounce::coalesce(
        SHARE_DELAY_MS,
        || crate::application::emit(crate::application::Signal::DraftChanged),
    ));
}

fn schedule_write() {
    SCHEDULED.with(|count| count.set(count.get() + 1));
    SCHEDULE_WRITE.with(|schedule| schedule());
}

pub(crate) fn key(room_id: &str, thread_root: Option<&str>) -> String {
    match thread_root {
        Some(root) => format!("{room_id}{THREAD_MARK}{root}"),
        None => room_id.to_owned(),
    }
}

fn split(key: &str) -> (&str, Option<&str>) {
    match key.split_once(THREAD_MARK) {
        Some((room_id, root)) => (room_id, Some(root)),
        None => (key, None),
    }
}

pub(crate) fn get(key: &str) -> String {
    DRAFTS.with(|drafts| drafts.borrow().get(key).cloned().unwrap_or_default())
}

/// True if the room, or one of its threads, has a draft.
pub(crate) fn has_draft(room_id: &str) -> bool {
    DRAFTS.with(|drafts| drafts.borrow().keys().any(|key| split(key).0 == room_id))
}

/// Blank text is no draft. Returns `false` when the store refuses it, after a sign-out.
pub(crate) fn set(key: &str, text: &str) -> bool {
    if SIGNED_OUT.with(std::cell::Cell::get) {
        return false;
    }
    DRAFTS.with(|drafts| {
        let mut drafts = drafts.borrow_mut();
        if text.trim().is_empty() {
            drafts.remove(key);
        } else {
            drafts.insert(key.to_owned(), text.to_owned());
        }
    });
    DIRTY.with(|dirty| dirty.borrow_mut().insert(key.to_owned()));
    FAILS.with(|fails| fails.borrow_mut().remove(key));
    schedule_write();
    true
}

/// [`set`], then `Signal::DraftChanged` to show the new draft in every other view of the room.
pub(crate) fn set_and_share(key: &str, text: &str) -> bool {
    let kept = set(key, text);
    if kept {
        crate::application::emit(crate::application::Signal::DraftChanged);
    }
    kept
}

#[derive(Debug, PartialEq, Eq)]
enum Share {
    // Draft appears or goes, and the roster mark follows at once.
    Now,
    // The draft's text changes, and the views hear at most every [`SHARE_DELAY_MS`].
    Later,
    // No draft before or after.
    Never,
}

fn share(held: bool, text: &str) -> Share {
    match (held, text.trim().is_empty()) {
        (true, true) | (false, false) => Share::Now,
        (true, false) => Share::Later,
        (false, true) => Share::Never,
    }
}

pub(crate) fn set_while_typing(key: &str, text: &str) -> bool {
    let held = DRAFTS.with(|drafts| drafts.borrow().contains_key(key));
    let kept = set(key, text);
    if kept {
        match share(held, text) {
            Share::Now => crate::application::emit(crate::application::Signal::DraftChanged),
            Share::Later => SCHEDULE_SHARE.with(|schedule| schedule()),
            Share::Never => {}
        }
    }
    kept
}

/// Reads the main composers' drafts for `known_rooms` from `client`'s store. Call once, when the
/// session has its rooms. On completion (`Signal::Drafts`) an open, still-empty composer takes its draft.
pub(crate) fn load(client: Client, known_rooms: HashSet<String>) {
    // New accounts (after an expiry, say) start without the last account's drafts.
    let other = CLIENT.with(|held| {
        held.borrow()
            .as_ref()
            .is_some_and(|held| held.user_id() != client.user_id())
    });
    if other {
        forget();
    }
    SIGNED_OUT.with(|signed_out| signed_out.set(false));
    CLIENT.with(|held| held.replace(Some(client.clone())));
    let session = epoch();
    glib::spawn_future_local(async move {
        let rooms: Vec<String> = known_rooms.iter().cloned().collect();
        let reader = client.clone();
        let Ok(stored) = crate::support::runtime::spawn_tokio(async move {
            store::read_rooms(&reader, &rooms).await
        })
        .await
        else {
            return;
        };
        if adopt(session, stored, &known_rooms) {
            crate::application::emit(crate::application::Signal::Drafts);
        }
        if session == epoch() {
            write_now();
        }
    });
}

/// Reads the draft of the thread at `root` in `room_id` unless one is in memory. On arrival an
/// open, still-empty composer of that thread takes it.
pub(crate) fn load_thread(room_id: &str, root: &str) {
    let key = key(room_id, Some(root));
    if DRAFTS.with(|drafts| drafts.borrow().contains_key(&key)) || pending(&key) {
        return;
    }
    let Some(client) = CLIENT.with(|held| held.borrow().clone()) else {
        return;
    };
    let session = epoch();
    let (room_id, root) = (room_id.to_owned(), root.to_owned());
    glib::spawn_future_local(async move {
        let text = crate::support::runtime::spawn_tokio(async move {
            store::read_thread(&client, &room_id, &root).await
        })
        .await
        .unwrap_or_default();
        let Some(text) = text.filter(|text| !text.is_empty()) else {
            return;
        };
        if session != epoch() || pending(&key) {
            return;
        }
        let added = DRAFTS.with(|drafts| match drafts.borrow_mut().entry(key) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(text);
                true
            }
            std::collections::hash_map::Entry::Occupied(_) => false,
        });
        if added {
            crate::application::emit(crate::application::Signal::Drafts);
        }
    });
}

// Text typed since session start wins over the store. Returns whether a draft was added.
fn adopt(session: u64, stored: HashMap<String, String>, known_rooms: &HashSet<String>) -> bool {
    if session != epoch() {
        return false;
    }
    DRAFTS.with(|drafts| {
        let mut drafts = drafts.borrow_mut();
        let mut added = false;
        for (key, text) in prune(stored, known_rooms) {
            if pending(&key) {
                continue;
            }
            if let std::collections::hash_map::Entry::Vacant(entry) = drafts.entry(key) {
                entry.insert(text);
                added = true;
            }
        }
        added
    })
}

fn pending(key: &str) -> bool {
    DIRTY.with(|dirty| dirty.borrow().contains(key))
}

fn epoch() -> u64 {
    EPOCH.with(crate::support::generation::Generation::current)
}

fn forget() {
    DRAFTS.with(|drafts| drafts.borrow_mut().clear());
    DIRTY.with(|dirty| dirty.borrow_mut().clear());
    FAILS.with(|fails| fails.borrow_mut().clear());
    CLIENT.with(|held| held.replace(None));
    EPOCH.with(crate::support::generation::Generation::bump);
}

// [`forget`] at sign-out, after which a composer closing saves nothing until the next [`load`].
fn forget_for_sign_out() {
    forget();
    SIGNED_OUT.with(|signed_out| signed_out.set(true));
}

/// Accepts changes again before the rooms load. Another account's leftover drafts go first.
pub(crate) fn begin_session(client: &Client) {
    let other = CLIENT.with(|held| {
        held.borrow()
            .as_ref()
            .is_some_and(|held| held.user_id() != client.user_id())
    });
    if other {
        forget();
    }
    CLIENT.with(|held| held.replace(Some(client.clone())));
    SIGNED_OUT.with(|signed_out| signed_out.set(false));
    // A voice message kept across an expiry belongs to its account, like a draft.
    if let Some(user) = client.user_id() {
        super::voice::kept::begin_session(user.as_str());
    }
}

/// Moves the room draft of `old` to `new` when the user follows an upgrade. Returns whether it
/// moved. A draft already in the new room stays, and the old one with it.
pub(crate) fn move_room_draft(old: &str, new: &str) -> bool {
    let (from, to) = (key(old, None), key(new, None));
    let text = get(&from);
    if from == to || text.is_empty() || !get(&to).is_empty() {
        return false;
    }
    set(&to, &text);
    set(&from, "");
    crate::application::emit(crate::application::Signal::Drafts);
    true
}

/// Forgets every draft on logout so one account's text never shows under the next. The sign-out
/// wipes the store, and this also removes a kept voice message.
pub(crate) fn clear() {
    forget_for_sign_out();
    super::voice::kept::clear();
    super::voice::forget_unsettled_sends();
}

fn take_dirty() -> Option<(Client, Vec<(String, String)>)> {
    let client = CLIENT.with(|held| held.borrow().clone())?;
    let keys: Vec<String> = DIRTY.with(|dirty| dirty.borrow_mut().drain().collect());
    let entries = keys.into_iter().map(|key| {
        let text = get(&key);
        (key, text)
    });
    Some((client, entries.collect()))
}

// Writes off the GTK thread. A key whose write failed is marked changed again.
fn write_now() {
    let Some((client, entries)) = take_dirty() else {
        return;
    };
    if entries.is_empty() {
        return;
    }
    let answer = store::send(client, entries);
    let session = epoch();
    glib::spawn_future_local(async move {
        if let Ok(failed) = answer.await {
            again(session, failed);
        }
    });
}

const MAX_FAILS: u8 = 3;

// Retries a failed key up to [`MAX_FAILS`] times, which keeps a refusing store from being hit every second.
fn again(session: u64, failed: Vec<String>) {
    if failed.is_empty() || session != epoch() {
        return;
    }
    let retry: Vec<String> = FAILS.with(|fails| {
        let mut fails = fails.borrow_mut();
        failed
            .into_iter()
            .filter(|key| {
                let count = fails.entry(key.clone()).or_insert(0);
                *count = count.saturating_add(1);
                *count <= MAX_FAILS
            })
            .collect()
    });
    if retry.is_empty() {
        return;
    }
    DIRTY.with(|dirty| dirty.borrow_mut().extend(retry));
    schedule_write();
}

/// Writes the changed drafts at quit and waits briefly. The main loop has stopped and the
/// timer-based write wouldn't run.
pub(crate) fn flush_at_quit() {
    let Some((client, entries)) = take_dirty() else {
        return;
    };
    let done = store::send(client, entries);
    if crate::support::runtime::wait_at_quit(done, QUIT_WAIT).is_none() {
        tracing::warn!("failed to save last drafts before quitting");
    }
}

fn prune(
    drafts: HashMap<String, String>,
    known_rooms: &HashSet<String>,
) -> HashMap<String, String> {
    drafts
        .into_iter()
        .filter(|(key, text)| known_rooms.contains(split(key).0) && !text.is_empty())
        .collect()
}
