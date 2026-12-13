//! Open conversations, saved so the next start can reopen them. The device-local record holds room
//! IDs and thread roots, never message content. Tabs write it, and session restore reads it once.

use super::keys::{OPEN_LAYOUT, OPEN_ROOMS, OPEN_ROOM_CURRENT};
use super::SETTINGS;

/// Each reopened conversation builds a timeline and subscribes its room to sync, which is why the
/// record is bounded.
pub(crate) const REOPEN_CAP: usize = 12;

pub(crate) fn open_rooms() -> Vec<String> {
    SETTINGS.with(|s| s.strv_or_empty(OPEN_ROOMS))
}

pub(crate) fn current_open_room() -> Option<String> {
    Some(OPEN_ROOM_CURRENT.get()).filter(|id| !id.is_empty())
}

pub(crate) fn open_layout() -> Option<String> {
    Some(OPEN_LAYOUT.get()).filter(|text| !text.is_empty())
}

/// No `layout` means one pane. Every tab or focus change calls this and most change one key
/// or none. Only changed keys are written: each write hits the disk and, with the keyfile
/// backend, syncs.
pub(crate) fn set_open_rooms(rooms: &[String], current: Option<&str>, layout: Option<&str>) {
    let (current, layout) = (current.unwrap_or_default(), layout.unwrap_or_default());
    let rooms_changed = open_rooms() != rooms;
    let current_changed = OPEN_ROOM_CURRENT.get() != current;
    let layout_changed = OPEN_LAYOUT.get() != layout;
    SETTINGS.with(|s| {
        if rooms_changed {
            s.set_strv(OPEN_ROOMS, rooms);
        }
        if current_changed {
            s.set_string(OPEN_ROOM_CURRENT.name, current);
        }
        if layout_changed {
            s.set_string(OPEN_LAYOUT.name, layout);
        }
    });
}

/// Sign-out calls this to keep the next account from opening the previous account's rooms.
pub(crate) fn clear_open_rooms() {
    set_open_rooms(&[], None, None);
}

/// The record for `open` rooms, ordered by `mru` and cut to `cap`. Rooms not in `mru` go last.
#[cfg(test)]
pub(crate) fn to_persist(open: &[String], mru: &[&str], cap: usize) -> Vec<String> {
    to_persist_by(open, mru, cap, str::to_owned)
}

/// [`to_persist`] where `room_of` gives the room an entry ranks as. A thread or view
/// entry then ranks with its room.
pub(crate) fn to_persist_by(
    open: &[String],
    mru: &[&str],
    cap: usize,
    room_of: impl Fn(&str) -> String,
) -> Vec<String> {
    let rank = |id: &String| {
        let room = room_of(id);
        mru.iter()
            .position(|seen| *seen == room)
            .unwrap_or(usize::MAX)
    };
    let mut ordered: Vec<String> = Vec::with_capacity(open.len());
    for id in open {
        if !ordered.contains(id) {
            ordered.push(id.clone());
        }
    }
    ordered.sort_by_cached_key(rank);
    ordered.truncate(cap);
    ordered
}

#[cfg(test)]
mod tests {
    use super::to_persist;

    fn ids(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| (*v).to_owned()).collect()
    }

    #[test]
    fn record_follows_recency_list() {
        let open = ids(&["!a", "!b", "!c"]);
        assert_eq!(
            to_persist(&open, &["!c", "!a", "!b"], 10),
            ids(&["!c", "!a", "!b"])
        );
    }

    #[test]
    fn cap_drops_oldest_visits() {
        let open = ids(&["!a", "!b", "!c", "!d"]);
        assert_eq!(
            to_persist(&open, &["!d", "!c", "!b", "!a"], 2),
            ids(&["!d", "!c"])
        );
    }

    #[test]
    fn unfocused_room_survives() {
        let open = ids(&["!never", "!seen"]);
        assert_eq!(to_persist(&open, &["!seen"], 10), ids(&["!seen", "!never"]));
    }

    #[test]
    fn room_open_twice_one_entry() {
        let open = ids(&["!a", "!b", "!a"]);
        assert_eq!(to_persist(&open, &["!a", "!b"], 10), ids(&["!a", "!b"]));
    }

    #[test]
    fn no_open_room_writes_nothing() {
        assert!(to_persist(&[], &["!a"], 10).is_empty());
    }
}
