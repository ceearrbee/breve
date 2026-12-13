//! Who is typing in each room, for the buddy list marker. A typing event carries the room's
//! whole list of typists. A missing stop event expires after [`TYPING_EXPIRY_MS`].

use std::collections::HashMap;

/// A room whose last typing event is this old counts as quiet.
pub(crate) const TYPING_EXPIRY_MS: u64 = 30_000;

pub(crate) fn others<'a>(
    typists: impl IntoIterator<Item = &'a str>,
    own_user_id: &str,
) -> Vec<String> {
    typists
        .into_iter()
        .filter(|id| *id != own_user_id)
        .map(str::to_owned)
        .collect()
}

#[derive(Debug, Default)]
pub(crate) struct TypingRooms {
    rooms: HashMap<String, (Vec<String>, u64)>,
}

impl TypingRooms {
    /// Returns true when the room started or stopped showing typists, or the typists changed.
    pub(crate) fn set(&mut self, room_id: &str, typists: Vec<String>, now_ms: u64) -> bool {
        if typists.is_empty() {
            return self.rooms.remove(room_id).is_some();
        }
        let changed = self
            .rooms
            .get(room_id)
            .is_none_or(|(before, _)| *before != typists);
        self.rooms.insert(room_id.to_owned(), (typists, now_ms));
        changed
    }

    pub(crate) fn typists(&self, room_id: &str, now_ms: u64) -> &[String] {
        match self.rooms.get(room_id) {
            Some((typists, at)) if !expired(*at, now_ms) => typists,
            _ => &[],
        }
    }

    /// Returns the IDs of the rooms removed.
    pub(crate) fn expire(&mut self, now_ms: u64) -> Vec<String> {
        let gone: Vec<String> = self
            .rooms
            .iter()
            .filter(|(_, (_, at))| expired(*at, now_ms))
            .map(|(room_id, _)| room_id.clone())
            .collect();
        for room_id in &gone {
            self.rooms.remove(room_id);
        }
        gone
    }

    pub(crate) fn next_expiry(&self) -> Option<u64> {
        self.rooms
            .values()
            .map(|(_, at)| at.saturating_add(TYPING_EXPIRY_MS))
            .min()
    }

    pub(crate) fn clear(&mut self) -> Vec<String> {
        self.rooms.drain().map(|(room_id, _)| room_id).collect()
    }
}

fn expired(at_ms: u64, now_ms: u64) -> bool {
    now_ms >= at_ms.saturating_add(TYPING_EXPIRY_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn current_user_is_not_typist() {
        assert_eq!(
            others(["@me:example.org", "@alice:example.org"], "@me:example.org"),
            ids(&["@alice:example.org"])
        );
        assert!(others(["@me:example.org"], "@me:example.org").is_empty());
    }

    #[test]
    fn set_reports_room_change() {
        let mut rooms = TypingRooms::default();
        assert!(rooms.set("!a:example.org", ids(&["@alice:example.org"]), 0));
        assert!(
            !rooms.set("!a:example.org", ids(&["@alice:example.org"]), 5),
            "the same typists"
        );
        assert!(rooms.set(
            "!a:example.org",
            ids(&["@alice:example.org", "@bob:example.org"]),
            6
        ));
        assert_eq!(
            rooms.typists("!a:example.org", 6),
            ids(&["@alice:example.org", "@bob:example.org"])
        );
        assert!(rooms.typists("!b:example.org", 6).is_empty());
    }

    #[test]
    fn empty_event_clears_room() {
        let mut rooms = TypingRooms::default();
        rooms.set("!a:example.org", ids(&["@alice:example.org"]), 0);
        assert!(rooms.set("!a:example.org", Vec::new(), 1));
        assert!(rooms.typists("!a:example.org", 1).is_empty());
        assert!(
            !rooms.set("!a:example.org", Vec::new(), 2),
            "quiet room stays quiet"
        );
        assert_eq!(rooms.next_expiry(), None);
    }

    #[test]
    fn missing_stop_event_expires() {
        let mut rooms = TypingRooms::default();
        rooms.set("!a:example.org", ids(&["@alice:example.org"]), 1_000);
        rooms.set("!b:example.org", ids(&["@bob:example.org"]), 11_000);
        assert_eq!(rooms.next_expiry(), Some(1_000 + TYPING_EXPIRY_MS));
        let edge = 1_000 + TYPING_EXPIRY_MS;
        assert!(!rooms.typists("!a:example.org", edge - 1).is_empty());
        assert!(
            rooms.typists("!a:example.org", edge).is_empty(),
            "quiet at the expiry"
        );
        assert!(rooms.expire(edge - 1).is_empty());
        assert_eq!(rooms.expire(edge), ids(&["!a:example.org"]));
        assert_eq!(rooms.next_expiry(), Some(11_000 + TYPING_EXPIRY_MS));
        // A new event starts the wait again.
        rooms.set("!b:example.org", ids(&["@bob:example.org"]), 40_000);
        assert!(rooms.expire(11_000 + TYPING_EXPIRY_MS).is_empty());
        assert!(!rooms.typists("!b:example.org", 41_000).is_empty());
    }

    #[test]
    fn clear_returns_every_room() {
        let mut rooms = TypingRooms::default();
        rooms.set("!a:example.org", ids(&["@alice:example.org"]), 0);
        rooms.set("!b:example.org", ids(&["@bob:example.org"]), 0);
        let mut cleared = rooms.clear();
        cleared.sort();
        assert_eq!(cleared, ids(&["!a:example.org", "!b:example.org"]));
        assert!(rooms.typists("!a:example.org", 0).is_empty());
    }
}
