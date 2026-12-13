use std::collections::{HashMap, HashSet};

use super::Roster;
use crate::models::RoomObject;

impl Roster {
    pub(crate) fn room_ids(&self) -> HashSet<String> {
        crate::support::list_model::items::<RoomObject>(&self.store)
            .map(|room| room.room_id())
            .collect()
    }

    pub(crate) fn objects_among(&self, ids: &HashSet<String>) -> HashMap<String, RoomObject> {
        crate::support::list_model::items::<RoomObject>(&self.store)
            .filter_map(|room| {
                let id = room.room_id();
                ids.contains(&id).then_some((id, room))
            })
            .collect()
    }

    /// Excludes invites and spaces.
    pub(crate) fn joined_rooms_among(&self, ids: &HashSet<String>) -> usize {
        crate::support::list_model::items::<RoomObject>(&self.store)
            .filter(|room| !room.is_invite() && !room.is_space() && ids.contains(&room.room_id()))
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk::prelude::*;

    // Rooms as `(id, invite, space)`.
    fn roster_of(rooms: &[(&str, bool, bool)]) -> Roster {
        let roster = Roster::new();
        for (id, invite, space) in rooms {
            let room: RoomObject = glib::Object::new();
            room.set_room_id(*id);
            room.set_is_invite(*invite);
            room.set_is_space(*space);
            roster.store.append(&room);
        }
        roster
    }

    fn set(ids: &[&str]) -> HashSet<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn joined_among_counts_joined_only() {
        skip_without_gtk!();
        let roster = roster_of(&[
            ("!joined:example.org", false, false),
            ("!invite:example.org", true, false),
            ("!sub:example.org", false, true),
            ("!elsewhere:example.org", false, false),
        ]);
        assert_eq!(
            roster.joined_rooms_among(&set(&["!invite:example.org", "!sub:example.org"])),
            0
        );
        assert_eq!(
            roster.joined_rooms_among(&set(&["!joined:example.org", "!sub:example.org"])),
            1
        );
        assert_eq!(
            roster.joined_rooms_among(&set(&["!not-here:example.org"])),
            0
        );
        assert_eq!(roster.joined_rooms_among(&HashSet::new()), 0);
    }

    #[test]
    fn objects_among_from_store() {
        skip_without_gtk!();
        let roster = roster_of(&[
            ("!a:example.org", false, false),
            ("!sub:example.org", false, true),
        ]);
        let found = roster.objects_among(&set(&[
            "!a:example.org",
            "!sub:example.org",
            "!gone:example.org",
        ]));
        assert_eq!(found.len(), 2);
        assert!(!found.contains_key("!gone:example.org"));
        let held = roster.store.item(0).and_downcast::<RoomObject>();
        assert_eq!(found.get("!a:example.org"), held.as_ref());
        assert!(roster.objects_among(&HashSet::new()).is_empty());
    }
}
