//! Notices for calls that other users start. Breve can't join a call. It reads the room's call
//! membership (MSC3401 state), not the ringing event, which MSC4075 still changes.

use std::collections::HashMap;

use crate::support::i18n::ngettext;

/// Minimum ms between two notices for the same room. A client that drops and rejoins doesn't
/// trigger a second notice.
pub(crate) const QUIET_MS: u64 = 120_000;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CallFacts {
    pub is_direct: bool,
    pub call_on: bool,
    pub own_in_call: bool,
}

#[derive(Debug, Default)]
pub(crate) struct CallNotices {
    calls: HashMap<String, bool>,
    noticed: HashMap<String, u64>,
}

impl CallNotices {
    /// Records the call state of `room`. Returns true if the call needs a notice.
    ///
    /// Only a call that starts in a direct message, without this account, gets a notice. The
    /// first observation of a room is the baseline. A call that's already on gets none.
    /// Before the room list loads, every observation is a baseline.
    pub(crate) fn observe(
        &mut self,
        room: &str,
        facts: CallFacts,
        loaded: bool,
        now_ms: u64,
    ) -> bool {
        let before = self.calls.insert(room.to_owned(), facts.call_on);
        let started = before == Some(false) && facts.call_on;
        if !(started && loaded && facts.is_direct && !facts.own_in_call) {
            return false;
        }
        let quiet = self
            .noticed
            .get(room)
            .is_some_and(|at| now_ms.saturating_sub(*at) < QUIET_MS);
        if quiet {
            return false;
        }
        self.noticed.insert(room.to_owned(), now_ms);
        true
    }
}

/// `name` is the user who started the call, if known.
pub(crate) fn notice_body(name: Option<&str>) -> String {
    let started = match name {
        Some(name) => gettextrs::gettext("{name} started a call.").replace("{name}", name),
        None => gettextrs::gettext("A call started."),
    };
    format!(
        "{started} {}",
        gettextrs::gettext("Joining calls isn't supported yet.")
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CallMark {
    None,
    Here(u32),
    /// The other user in a DM is in a call, possibly in another room.
    Elsewhere,
}

impl CallMark {
    /// A call in this room takes priority over a call elsewhere.
    pub(crate) fn of(people_here: u32, partner_in_call: bool) -> Self {
        match (people_here, partner_in_call) {
            (0, false) => Self::None,
            (0, true) => Self::Elsewhere,
            (count, _) => Self::Here(count),
        }
    }
}

/// A call in this room takes priority. Empty if there is no call.
pub(crate) fn member_line(in_a_call: bool, in_room_call: bool) -> String {
    if in_room_call {
        gettextrs::gettext("In the call")
    } else if in_a_call {
        gettextrs::gettext("In a call")
    } else {
        String::new()
    }
}

pub(crate) fn mark_label(people: u32) -> String {
    gettextrs::gettext("In a call · {n}").replace("{n}", &people.to_string())
}

pub(crate) fn mark_description(people: u32) -> String {
    ngettext(
        "{n} person is in a call in this room",
        "{n} people are in a call in this room",
        people,
    )
}

#[cfg(test)]
mod tests {
    use super::{
        mark_description, mark_label, member_line, notice_body, CallFacts, CallMark, CallNotices,
        QUIET_MS,
    };

    const DM: CallFacts = CallFacts {
        is_direct: true,
        call_on: false,
        own_in_call: false,
    };

    fn on(facts: CallFacts) -> CallFacts {
        CallFacts {
            call_on: true,
            ..facts
        }
    }

    #[test]
    fn dm_call_gets_one_notice() {
        let mut notices = CallNotices::default();
        assert!(!notices.observe("!dm", DM, true, 0));
        assert!(notices.observe("!dm", on(DM), true, 1_000));
        assert!(
            !notices.observe("!dm", on(DM), true, 2_000),
            "no second notice"
        );
    }

    #[test]
    fn first_observation_is_baseline() {
        let mut notices = CallNotices::default();
        assert!(
            !notices.observe("!dm", on(DM), true, 0),
            "on before first look"
        );
    }

    #[test]
    fn observation_before_list_is_baseline() {
        let mut notices = CallNotices::default();
        assert!(!notices.observe("!dm", DM, false, 0));
        assert!(!notices.observe("!dm", on(DM), false, 1_000));
        assert!(!notices.observe("!dm", on(DM), true, 2_000));
    }

    #[test]
    fn group_room_gets_no_notice() {
        let group = CallFacts {
            is_direct: false,
            ..DM
        };
        let mut notices = CallNotices::default();
        assert!(!notices.observe("!group", group, true, 0));
        assert!(!notices.observe("!group", on(group), true, 1_000));
    }

    #[test]
    fn own_account_call_no_notice() {
        let mine = CallFacts {
            own_in_call: true,
            ..DM
        };
        let mut notices = CallNotices::default();
        assert!(!notices.observe("!dm", mine, true, 0));
        assert!(!notices.observe("!dm", on(mine), true, 1_000));
        assert!(
            !notices.observe("!dm", on(DM), true, 2_000),
            "departure, no new call"
        );
    }

    #[test]
    fn quick_restart_no_second_notice() {
        let mut notices = CallNotices::default();
        assert!(!notices.observe("!dm", DM, true, 0));
        assert!(notices.observe("!dm", on(DM), true, 1_000));
        assert!(!notices.observe("!dm", DM, true, 5_000));
        assert!(
            !notices.observe("!dm", on(DM), true, 1_000 + QUIET_MS - 1),
            "rejoin, no new call"
        );
        assert!(!notices.observe("!dm", DM, true, 1_000 + QUIET_MS));
        assert!(notices.observe("!dm", on(DM), true, 1_000 + QUIET_MS));
    }

    #[test]
    fn each_room_has_own_state() {
        let mut notices = CallNotices::default();
        assert!(!notices.observe("!a", DM, true, 0));
        assert!(!notices.observe("!b", DM, true, 0));
        assert!(notices.observe("!a", on(DM), true, 1_000));
        assert!(notices.observe("!b", on(DM), true, 1_000));
    }

    #[test]
    fn backward_clock_does_not_wrap() {
        let mut notices = CallNotices::default();
        assert!(!notices.observe("!dm", DM, true, 10_000));
        assert!(notices.observe("!dm", on(DM), true, 10_000));
        assert!(!notices.observe("!dm", DM, true, 0));
        assert!(
            !notices.observe("!dm", on(DM), true, 0),
            "earlier time is quiet"
        );
    }

    #[test]
    fn notice_names_caller_says_unsupported() {
        assert_eq!(
            notice_body(Some("Alice")),
            "Alice started a call. Joining calls isn't supported yet."
        );
        assert_eq!(
            notice_body(None),
            "A call started. Joining calls isn't supported yet."
        );
    }

    #[test]
    fn mark_shows_people_count() {
        assert_eq!(mark_label(3), "In a call · 3");
        assert_eq!(mark_description(1), "1 person is in a call in this room");
        assert_eq!(mark_description(4), "4 people are in a call in this room");
    }

    #[test]
    fn member_row_names_which_call() {
        assert_eq!(member_line(false, false), "");
        assert_eq!(member_line(true, false), "In a call");
        assert_eq!(member_line(false, true), "In the call");
        assert_eq!(member_line(true, true), "In the call");
    }

    #[test]
    fn room_call_beats_other_call() {
        assert_eq!(CallMark::of(0, false), CallMark::None);
        assert_eq!(CallMark::of(0, true), CallMark::Elsewhere);
        assert_eq!(CallMark::of(2, false), CallMark::Here(2));
        assert_eq!(CallMark::of(2, true), CallMark::Here(2));
    }
}
