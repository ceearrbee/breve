//! A short-lived memo of a room's state spares the widgets panel a whole-room state request.
//! Entries expire fast, as members can add widgets any time. Our own writes drop them.

use crate::support::generation::SharedGeneration;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use matrix_sdk::ruma::{OwnedRoomId, RoomId};

const KEEP_FOR: Duration = Duration::from_secs(120);

type Remembered = (Instant, Vec<super::state::StateEnvelope>);

// Bumped on each forget. A read that started before a bump is not kept.
static GENERATION: SharedGeneration = SharedGeneration::new();

static ROOM_STATE: Mutex<Option<HashMap<OwnedRoomId, Remembered>>> = Mutex::new(None);

/// `None` for a stale entry.
pub(super) fn get(room_id: &RoomId) -> Option<Vec<super::state::StateEnvelope>> {
    let mut guard = crate::support::locks::lock(&ROOM_STATE);
    let rooms = guard.as_mut()?;
    let (read_at, state) = rooms.get(room_id)?;
    if read_at.elapsed() < KEEP_FOR {
        return Some(state.clone());
    }
    rooms.remove(room_id);
    None
}

/// Taken before a read starts. Pass it to [`put_if_fresh`].
pub(super) fn generation() -> u64 {
    GENERATION.current()
}

/// Keeps `state` unless a forget came after `started`, checked under the forget's lock.
pub(super) fn put_if_fresh(room_id: &RoomId, state: &[super::state::StateEnvelope], started: u64) {
    let mut guard = crate::support::locks::lock(&ROOM_STATE);
    if generation() != started {
        return;
    }
    let rooms = guard.get_or_insert_with(HashMap::new);
    // Old entries go with each insert. The memo stays bounded.
    rooms.retain(|_, (read_at, _)| read_at.elapsed() < KEEP_FOR);
    rooms.insert(room_id.to_owned(), (Instant::now(), state.to_vec()));
}

pub(super) fn forget(room_id: &RoomId) {
    let mut guard = crate::support::locks::lock(&ROOM_STATE);
    GENERATION.bump();
    if let Some(rooms) = guard.as_mut() {
        rooms.remove(room_id);
    }
}

/// Clears every room at session end: the next account can share a room ID.
pub(in crate::matrix) fn forget_all() {
    let mut guard = crate::support::locks::lock(&ROOM_STATE);
    GENERATION.bump();
    guard.take();
}

#[cfg(test)]
mod tests {
    use super::*;

    // A read that started before a write must be dropped, or the memo holds the stale room for its
    // window.
    #[test]
    fn stale_read_after_forget_dropped() {
        let room_id = matrix_sdk::ruma::room_id!("!passed:example.org");
        let started = generation();
        forget(room_id);
        put_if_fresh(room_id, &[], started);
        assert!(get(room_id).is_none(), "stale read kept");

        let started = generation();
        forget_all();
        put_if_fresh(room_id, &[], started);
        assert!(get(room_id).is_none(), "stale read kept");

        let started = generation();
        put_if_fresh(room_id, &[], started);
        assert!(get(room_id).is_some(), "fresh read lost");
    }

    #[test]
    fn answer_older_than_window_dropped() {
        let room_id = matrix_sdk::ruma::room_id!("!old:example.org");
        let Some(old) = Instant::now().checked_sub(KEEP_FOR + Duration::from_secs(1)) else {
            return;
        };
        let mut guard = crate::support::locks::lock(&ROOM_STATE);
        guard
            .get_or_insert_with(HashMap::new)
            .insert(room_id.to_owned(), (old, Vec::new()));
        drop(guard);
        assert!(get(room_id).is_none(), "old answer served");
        assert!(crate::support::locks::lock(&ROOM_STATE)
            .as_ref()
            .is_some_and(|rooms| !rooms.contains_key(room_id)));
    }

    #[test]
    fn cache_reads_back_then_forgets() {
        let room_id = matrix_sdk::ruma::room_id!("!kept:example.org");
        assert!(get(room_id).is_none(), "starts empty");
        put_if_fresh(room_id, &[], generation());
        assert!(get(room_id).is_some(), "fresh answer kept");
        forget(room_id);
        assert!(get(room_id).is_none(), "write drops entry");
    }

    #[test]
    fn forget_all_drops_then_refills() {
        let one = matrix_sdk::ruma::room_id!("!all-one:example.org");
        let two = matrix_sdk::ruma::room_id!("!all-two:example.org");
        put_if_fresh(one, &[], generation());
        put_if_fresh(two, &[], generation());
        forget_all();
        assert!(get(one).is_none() && get(two).is_none());
        // Clearing an empty memo is harmless, and it still accepts a new entry.
        forget_all();
        put_if_fresh(one, &[], generation());
        assert!(get(one).is_some());
    }
}
