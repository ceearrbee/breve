//! Entries of the quick switcher (Ctrl+K). The rooms visited lately come first, then every other
//! joined room, invitation and space in a fixed order.

use super::*;
use crate::dialogs::quick_switcher::SwitcherEntry;

// What an entry opens. The derived `Ord` gives the list order, rooms first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Room,
    Invite,
    Space,
}

struct Candidate {
    entry: SwitcherEntry,
    kind: Kind,
    // Latest message time in Unix ms, `0` for none.
    last_ts: u64,
}

// Rooms, then invitations, then spaces, each by newest message, then name, then ID. Without this
// the order would follow the room ID hash and change on each start.
fn order_rest(rest: &mut [Candidate]) {
    rest.sort_by_cached_key(|c| {
        (
            c.kind,
            std::cmp::Reverse(c.last_ts),
            crate::support::casefold::key(&c.entry.name),
            c.entry.room_id.clone(),
        )
    });
}

impl MatrixClientApplication {
    /// Rooms visited lately come first, then the rest in [`order_rest`] order. A room's subtitle is
    /// its parent space.
    pub(super) fn quick_switch_entries(&self, window: &MatrixClientWindow) -> Vec<SwitcherEntry> {
        let Some(client) = self.imp().session.borrow().clone() else {
            return Vec::new();
        };
        let roster = window.roster_view();
        // A room the account left stays in the store but isn't a conversation.
        let mut rooms: Vec<(matrix_sdk::Room, Kind)> = client
            .joined_rooms()
            .into_iter()
            .map(|room| {
                let kind = if room.is_space() {
                    Kind::Space
                } else {
                    Kind::Room
                };
                (room, kind)
            })
            .collect();
        // Skip declined invites and possible spam, and the Invites page filters the same way.
        rooms.extend(
            client
                .invited_rooms()
                .into_iter()
                .filter(|room| listed_invite(room.room_id().as_str()))
                .map(|room| (room, Kind::Invite)),
        );
        let ids: HashSet<String> = rooms
            .iter()
            .map(|(room, _)| room.room_id().to_string())
            .collect();
        // Take avatars from the buddy list, which has already loaded them.
        let objects = roster.room_objects(&ids);
        let mut by_id: HashMap<String, Candidate> = HashMap::new();
        for (room, kind) in rooms {
            let id = room.room_id().to_string();
            let object = objects.get(&id);
            let subtitle = match kind {
                Kind::Invite => gettextrs::gettext("Invitation"),
                Kind::Space => gettextrs::gettext("Space"),
                Kind::Room => roster
                    .parent_of(&id)
                    .map_or_else(String::new, |(_, space_name)| {
                        gettextrs::gettext("in {space}").replace("{space}", &space_name)
                    }),
            };
            let entry = SwitcherEntry {
                avatar: object.and_then(crate::models::RoomObject::avatar),
                direct: object.is_some_and(crate::models::RoomObject::is_direct),
                name: crate::matrix::room_label(&room),
                room_id: id.clone(),
                subtitle,
            };
            let last_ts = object.map_or(0, crate::models::RoomObject::last_ts);
            by_id.insert(
                id,
                Candidate {
                    entry,
                    kind,
                    last_ts,
                },
            );
        }
        let mut entries = Vec::new();
        for id in self.imp().recents.borrow().entries() {
            if let Some(found) = by_id.remove(id) {
                entries.push(found.entry);
            }
        }
        let mut rest: Vec<Candidate> = by_id.into_values().collect();
        order_rest(&mut rest);
        entries.extend(rest.into_iter().map(|c| c.entry));
        entries
    }
}

fn listed_invite(room_id: &str) -> bool {
    !crate::matrix::invite_dropped(room_id) && !crate::models::invite_risk::is_suspect(room_id)
}

#[cfg(test)]
mod tests {
    use super::{order_rest, Candidate, Kind, SwitcherEntry};

    fn candidate(id: &str, name: &str, kind: Kind, last_ts: u64) -> Candidate {
        Candidate {
            entry: SwitcherEntry {
                room_id: id.to_owned(),
                name: name.to_owned(),
                subtitle: String::new(),
                avatar: None,
                direct: false,
            },
            kind,
            last_ts,
        }
    }

    fn ids(rest: &[Candidate]) -> Vec<&str> {
        rest.iter().map(|c| c.entry.room_id.as_str()).collect()
    }

    #[test]
    fn declined_or_risky_invite_unlisted() {
        assert!(super::listed_invite("!fresh:example.org"));
        crate::matrix::mark_invite_dropped("!declined:example.org");
        assert!(!super::listed_invite("!declined:example.org"));
        crate::models::invite_risk::mark("!spam:example.org", true);
        assert!(!super::listed_invite("!spam:example.org"));
    }

    #[test]
    fn rest_sorted_newest_then_name() {
        let mut rest = vec![
            candidate("!old:example.org", "Alpha", Kind::Room, 10),
            candidate("!new:example.org", "Zulu", Kind::Room, 99),
            candidate("!none-b:example.org", "bravo", Kind::Room, 0),
            candidate("!none-a:example.org", "Atlas", Kind::Room, 0),
        ];
        order_rest(&mut rest);
        assert_eq!(
            ids(&rest),
            [
                "!new:example.org",
                "!old:example.org",
                "!none-a:example.org",
                "!none-b:example.org"
            ]
        );
    }

    #[test]
    fn rooms_before_invitations_spaces() {
        let mut rest = vec![
            candidate("!space:example.org", "Work", Kind::Space, 500),
            candidate("!invite:example.org", "Chess", Kind::Invite, 400),
            candidate("!room:example.org", "Zed", Kind::Room, 1),
        ];
        order_rest(&mut rest);
        assert_eq!(
            ids(&rest),
            [
                "!room:example.org",
                "!invite:example.org",
                "!space:example.org"
            ]
        );
    }

    #[test]
    fn equal_names_sort_by_id() {
        let mut one = vec![
            candidate("!b:example.org", "Same", Kind::Room, 5),
            candidate("!a:example.org", "same", Kind::Room, 5),
        ];
        let mut other = vec![
            candidate("!a:example.org", "same", Kind::Room, 5),
            candidate("!b:example.org", "Same", Kind::Room, 5),
        ];
        order_rest(&mut one);
        order_rest(&mut other);
        assert_eq!(ids(&one), ["!a:example.org", "!b:example.org"]);
        assert_eq!(ids(&one), ids(&other), "input order ignored");
    }
}
