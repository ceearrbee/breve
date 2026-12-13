//! The earlier room above an upgraded room's timeline. This decides when it joins the new
//! timeline, what the start row of each part shows, and which actions its rows offer.

/// What the view knows when the new room's timeline reaches its start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EarlierRoomFacts<'a> {
    pub room: &'a str,
    /// The room this one continues. Set only if that room's tombstone names this room.
    pub verified_earlier: Option<&'a str>,
    pub earlier_joined: bool,
}

/// Whether the earlier room's timeline goes above this one. A create event that names the
/// room itself is a loop and doesn't count. A thread or a view of one message never asks
/// (`ChatView::maybe_show_earlier_room`).
pub(crate) fn is_showing_earlier_room(facts: EarlierRoomFacts<'_>) -> bool {
    facts.earlier_joined
        && facts
            .verified_earlier
            .is_some_and(|earlier| earlier != facts.room)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StartMark {
    /// "Beginning of the conversation", and nothing more.
    Plain,
    /// The button that opens the earlier room, which isn't shown above.
    OlderButton,
    Divider,
}

/// `joined_above` is true on the start row of the part that has the earlier timeline above it.
pub(crate) fn start_mark(is_start: bool, joined_above: bool, has_predecessor: bool) -> StartMark {
    match (is_start, joined_above, has_predecessor) {
        (true, true, _) => StartMark::Divider,
        (true, false, true) => StartMark::OlderButton,
        _ => StartMark::Plain,
    }
}

const EARLIER_ROW_ACTIONS: [&str; 7] = [
    "quote",
    "copy-text",
    "copy-link",
    "info",
    "enlarge-media",
    "save-media",
    "open-media",
];

/// Rows of the earlier room are read-only. A reply, reaction, edit or delete would go to the old
/// room, or to the new room by mistake.
pub(crate) fn earlier_row_offers(action: &str) -> bool {
    EARLIER_ROW_ACTIONS.contains(&action)
}

/// The read marker doesn't show. The new room owns "New messages".
pub(crate) fn is_showing_earlier_row(read_marker: bool) -> bool {
    !read_marker
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(earlier: Option<&str>, joined: bool) -> EarlierRoomFacts<'_> {
        EarlierRoomFacts {
            room: "!new:example.org",
            verified_earlier: earlier,
            earlier_joined: joined,
        }
    }

    #[test]
    fn verified_joined_earlier_shown() {
        assert!(is_showing_earlier_room(facts(
            Some("!old:example.org"),
            true
        )));
    }

    #[test]
    fn unverified_unjoined_earlier_hidden() {
        assert!(
            !is_showing_earlier_room(facts(None, true)),
            "nothing verified"
        );
        assert!(
            !is_showing_earlier_room(facts(Some("!old:example.org"), false)),
            "not joined"
        );
    }

    #[test]
    fn room_naming_itself_is_loop() {
        assert!(!is_showing_earlier_room(facts(
            Some("!new:example.org"),
            true
        )));
    }

    #[test]
    fn divider_marks_joined_part_start() {
        assert_eq!(start_mark(true, true, true), StartMark::Divider);
        assert_eq!(start_mark(true, false, true), StartMark::OlderButton);
        assert_eq!(start_mark(true, false, false), StartMark::Plain);
        assert_eq!(start_mark(false, true, true), StartMark::Plain);
        assert_eq!(start_mark(false, false, true), StartMark::Plain);
    }

    #[test]
    fn earlier_row_offers_read_only() {
        for allowed in [
            "quote",
            "copy-text",
            "copy-link",
            "info",
            "enlarge-media",
            "save-media",
            "open-media",
        ] {
            assert!(earlier_row_offers(allowed), "{allowed}");
        }
        for refused in [
            "reply",
            "thread",
            "react",
            "edit",
            "delete",
            "forward",
            "pin",
            "unpin",
            "mark-unread",
            "save",
            "report",
            "bot-ban",
            "mute-sender",
            "who-reacted",
            "edit-history",
            "details",
            "add-sticker",
            "an-action-added-later",
        ] {
            assert!(!earlier_row_offers(refused), "{refused}");
        }
    }

    #[test]
    fn earlier_read_marker_is_hidden() {
        assert!(!is_showing_earlier_row(true));
        assert!(is_showing_earlier_row(false));
    }
}
