//! Filters menu of Join a Room. The homeserver can't apply these. The list applies them to the
//! rooms Breve has loaded.

use super::sort::Sort;
use super::{Context, Kind, PublicRoom};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Filters {
    /// Keep only rooms whose history a user can read before joining.
    pub readable: bool,
    pub guests: bool,
    /// Drop rooms that Breve saw were replaced.
    pub hide_replaced: bool,
}

impl Filters {
    /// The menu button shows a dot while this is true.
    pub(crate) fn any(self) -> bool {
        self.readable || self.guests || self.hide_replaced
    }

    pub(crate) fn retains_room(self, room: &PublicRoom, context: Context) -> bool {
        (!self.readable || room.world_readable)
            && (!self.guests || room.guest_can_join)
            && (!self.hide_replaced || !context.replaced)
    }
}

pub(crate) fn apply(kind: Kind, filters: Filters, rooms: &[(PublicRoom, Context)]) -> Vec<usize> {
    rooms
        .iter()
        .enumerate()
        .filter(|(_, (room, context))| {
            kind.retains_room(room.is_space) && filters.retains_room(room, *context)
        })
        .map(|(at, _)| at)
        .collect()
}

/// Whether the list differs from the homeserver's order and set. The count line then says
/// the filters apply only to the rooms Breve has loaded.
pub(crate) fn is_local(filters: Filters, sort: Sort) -> bool {
    filters.any() || sort != Sort::MostMembers
}

#[cfg(test)]
mod tests {
    use super::super::sort::Sort;
    use super::super::{Context, Kind, PublicRoom};
    use super::{apply, is_local, Filters};

    fn room(id: &str, readable: bool, guests: bool, space: bool) -> PublicRoom {
        let mut room = PublicRoom::bare(id.try_into().expect("a room ID"));
        room.world_readable = readable;
        room.guest_can_join = guests;
        room.is_space = space;
        room
    }

    fn rooms() -> Vec<(PublicRoom, Context)> {
        vec![
            (
                room("!a:example.org", true, false, false),
                Context::default(),
            ),
            (
                room("!b:example.org", false, true, false),
                Context::default(),
            ),
            (
                room("!c:example.org", true, true, true),
                Context {
                    replaced: true,
                    ..Context::default()
                },
            ),
            (
                room("!d:example.org", false, false, false),
                Context::default(),
            ),
        ]
    }

    #[test]
    fn no_filter_lists_in_order() {
        assert_eq!(apply(Kind::All, Filters::default(), &rooms()), [0, 1, 2, 3]);
        assert!(!Filters::default().any());
    }

    #[test]
    fn each_filter_drops_its_rooms() {
        let readable = Filters {
            readable: true,
            ..Filters::default()
        };
        assert_eq!(apply(Kind::All, readable, &rooms()), [0, 2]);
        let guests = Filters {
            guests: true,
            ..Filters::default()
        };
        assert_eq!(apply(Kind::All, guests, &rooms()), [1, 2]);
        let replaced = Filters {
            hide_replaced: true,
            ..Filters::default()
        };
        assert_eq!(apply(Kind::All, replaced, &rooms()), [0, 1, 3]);
    }

    #[test]
    fn filters_combine() {
        let both = Filters {
            readable: true,
            guests: true,
            hide_replaced: true,
        };
        assert!(both.any());
        assert!(apply(Kind::All, both, &rooms()).is_empty());
    }

    #[test]
    fn kind_applies_with_filters() {
        assert_eq!(apply(Kind::Spaces, Filters::default(), &rooms()), [2]);
        assert_eq!(apply(Kind::Rooms, Filters::default(), &rooms()), [0, 1, 3]);
        assert!(apply(Kind::All, Filters::default(), &[]).is_empty());
    }

    #[test]
    fn filter_or_sort_is_local() {
        assert!(!is_local(Filters::default(), Sort::MostMembers));
        assert!(is_local(Filters::default(), Sort::Name));
        assert!(is_local(Filters::default(), Sort::JoinedFirst));
        let on = Filters {
            guests: true,
            ..Filters::default()
        };
        assert!(is_local(on, Sort::MostMembers));
    }

    #[test]
    fn replaced_mark_covers_seen_only() {
        let hide = Filters {
            hide_replaced: true,
            ..Filters::default()
        };
        let plain = room("!x:example.org", false, false, false);
        assert!(hide.retains_room(&plain, Context::default()));
        let seen = Context {
            replaced: true,
            joined: true,
            flagged: false,
        };
        assert!(!hide.retains_room(&plain, seen));
    }
}
