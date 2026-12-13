use crate::matrix::MutualRooms;

pub(crate) fn mutual_label(result: &MutualRooms) -> String {
    match result {
        MutualRooms::Unsupported => unsupported_note(),
        MutualRooms::Unknown => unknown_note(),
        MutualRooms::Rooms(rooms) if rooms.is_empty() => empty_note(),
        MutualRooms::Rooms(rooms) => {
            crate::support::i18n::ngettext("{n} room in common", "{n} rooms in common", rooms.len())
        }
    }
}

/// Why the list is empty, or `None` when it has rooms.
pub(crate) fn mutual_note(result: &MutualRooms) -> Option<String> {
    match result {
        MutualRooms::Unsupported => Some(unsupported_note()),
        MutualRooms::Unknown => Some(unknown_note()),
        MutualRooms::Rooms(rooms) if rooms.is_empty() => Some(empty_note()),
        MutualRooms::Rooms(_) => None,
    }
}

fn unsupported_note() -> String {
    gettextrs::gettext("Your homeserver doesn't support this")
}

fn unknown_note() -> String {
    gettextrs::gettext("Couldn't load shared rooms right now. Try again later.")
}

fn empty_note() -> String {
    gettextrs::gettext("No rooms in common")
}

#[cfg(test)]
mod tests {
    use super::{mutual_label, mutual_note};
    use crate::matrix::MutualRooms;

    fn some_rooms(count: usize) -> MutualRooms {
        MutualRooms::Rooms(
            (0..count)
                .map(|n| crate::matrix::MutualRoom {
                    room_id: matrix_sdk::ruma::owned_room_id!("!a:example.org"),
                    name: format!("Room {n}"),
                    joined: true,
                })
                .collect(),
        )
    }

    #[test]
    fn mutual_label_covers_each_case() {
        assert_eq!(
            mutual_label(&MutualRooms::Unsupported),
            "Your homeserver doesn't support this"
        );
        assert_eq!(
            mutual_label(&MutualRooms::Rooms(Vec::new())),
            "No rooms in common"
        );
        assert_eq!(
            mutual_label(&MutualRooms::Unknown),
            "Couldn't load shared rooms right now. Try again later."
        );
        assert_eq!(mutual_label(&some_rooms(1)), "1 room in common");
        assert_eq!(mutual_label(&some_rooms(3)), "3 rooms in common");
    }

    #[test]
    fn mutual_note_only_without_rooms() {
        assert_eq!(
            mutual_note(&MutualRooms::Unsupported).as_deref(),
            Some("Your homeserver doesn't support this")
        );
        assert_eq!(
            mutual_note(&MutualRooms::Rooms(Vec::new())).as_deref(),
            Some("No rooms in common")
        );
        assert_eq!(
            mutual_note(&MutualRooms::Unknown),
            Some(mutual_label(&MutualRooms::Unknown))
        );
        assert_eq!(mutual_note(&some_rooms(2)), None);
    }
}
