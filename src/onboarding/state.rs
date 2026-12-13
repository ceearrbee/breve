//! Which teaching surface runs and which tips the user still needs. It uses only `std`.
//! The caller passes the stored state in and writes the result back.

use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TipId {
    RoomOpened,
    ThreadOpened,
    EncryptedRoom,
    WidgetsPanel,
    InviteArrived,
    /// The first banner that lists users who asked to join a room.
    KnockArrived,
    SendFailed,
    /// The first time the user reads far back in a conversation.
    LongRoom,
    ModeratorPowers,
    DraftKept,
}

/// Every tip, for the catalog-parity tests and the "show tips again" row. Add new tips at the end.
pub(crate) const ALL_TIPS: [TipId; 10] = [
    TipId::RoomOpened,
    TipId::ThreadOpened,
    TipId::EncryptedRoom,
    TipId::WidgetsPanel,
    TipId::InviteArrived,
    TipId::KnockArrived,
    TipId::SendFailed,
    TipId::LongRoom,
    TipId::ModeratorPowers,
    TipId::DraftKept,
];

impl TipId {
    /// Key in the `onboarding-tips-seen` set. It is persisted, so changing one makes its tip show
    /// again.
    pub(crate) const fn as_key(self) -> &'static str {
        match self {
            Self::RoomOpened => "tip-room-opened",
            Self::ThreadOpened => "tip-thread-opened",
            Self::EncryptedRoom => "tip-encrypted-room",
            Self::WidgetsPanel => "tip-widgets-panel",
            Self::InviteArrived => "tip-invite-arrived",
            Self::KnockArrived => "tip-knock-arrived",
            Self::SendFailed => "tip-send-failed",
            Self::LongRoom => "tip-long-room",
            Self::ModeratorPowers => "tip-moderator-powers",
            Self::DraftKept => "tip-draft-kept",
        }
    }
}

/// Whether any tip is left. Unknown identifiers in `seen` belong to other versions and are ignored.
pub(crate) fn tips_pending(seen: &BTreeSet<String>) -> bool {
    ALL_TIPS.iter().any(|tip| !seen.contains(tip.as_key()))
}

/// Reads the stored set and drops blank and repeated entries, which carry no meaning.
/// Unknown identifiers stay: a newer version wrote them.
pub(crate) fn decode_seen(values: &[String]) -> BTreeSet<String> {
    values
        .iter()
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Converts the set to a list for storage. A `BTreeSet` keeps it sorted and two insertion orders
/// write the same list. The settings backend then sees no change.
pub(crate) fn encode_seen(seen: &BTreeSet<String>) -> Vec<String> {
    seen.iter().cloned().collect()
}

/// Adds `key` to `seen`. Returns `None` if it's already there, so a repeated tip causes no
/// settings write.
pub(crate) fn mark(seen: &BTreeSet<String>, key: &str) -> Option<BTreeSet<String>> {
    if seen.contains(key) {
        return None;
    }
    let mut next = seen.clone();
    next.insert(key.to_owned());
    Some(next)
}

pub(crate) struct TipContext {
    pub(crate) encrypted_room: bool,
    /// Any surface on screen, even a tip, holds a tip back so cards never overlap.
    pub(crate) running: Option<Surface>,
}

/// A tip held back by another surface isn't marked as seen and shows later.
pub(crate) fn should_show_tip(id: TipId, seen: &BTreeSet<String>, ctx: &TipContext) -> bool {
    if ctx.running.is_some() {
        return false;
    }
    if seen.contains(id.as_key()) {
        return false;
    }
    match id {
        TipId::EncryptedRoom => ctx.encrypted_room,
        _ => true,
    }
}

/// The teaching surface for this launch. Only one runs at a time.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Surface {
    Setup,
    /// The user asks for the tour pages from the menu, and a launch never starts them.
    Tour,
    CoachMarks,
    Tips,
    /// The walk of one part, or the card that offers it.
    Walk,
    Nothing,
}

pub(crate) struct Progress {
    pub(crate) tour_seen: bool,
    pub(crate) coachmarks_seen: bool,
    pub(crate) tips_pending: bool,
}

/// The surface to run, from the one that explains most to the one that explains least. `tour_seen`
/// records the end of the setup or an answer to the older welcome card, under an older key's name.
pub(crate) fn next_surface(progress: &Progress) -> Surface {
    if !progress.tour_seen {
        Surface::Setup
    } else if !progress.coachmarks_seen {
        Surface::CoachMarks
    } else if progress.tips_pending {
        Surface::Tips
    } else {
        Surface::Nothing
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Outcome {
    pub(crate) tour_seen: bool,
    pub(crate) coachmarks_seen: bool,
}

/// The gates to write at the end of the tour. "Skip" also stops the coach marks. "Done" leaves
/// them for the next launch.
pub(crate) const fn tour_outcome(skipped: bool) -> Outcome {
    Outcome {
        tour_seen: true,
        coachmarks_seen: skipped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(values: &[&str]) -> BTreeSet<String> {
        decode_seen(&values.iter().map(|v| (*v).to_owned()).collect::<Vec<_>>())
    }

    fn ctx() -> TipContext {
        TipContext {
            encrypted_room: false,
            running: None,
        }
    }

    #[test]
    fn decode_drops_blanks_repeats() {
        let seen = set(&["", "   ", "tip-room-opened", "tip-room-opened"]);
        assert_eq!(seen.len(), 1);
        assert!(seen.contains("tip-room-opened"));
    }

    #[test]
    fn encode_seen_order_is_stable() {
        let first = set(&["tip-thread-opened", "tip-room-opened"]);
        let second = set(&["tip-room-opened", "tip-thread-opened"]);
        assert_eq!(encode_seen(&first), encode_seen(&second));
    }

    #[test]
    fn unknown_identifier_survives_round_trip() {
        let seen = set(&["tip-from-a-later-version"]);
        let marked = mark(&seen, TipId::RoomOpened.as_key()).expect("a new tip changes the set");
        let stored = encode_seen(&marked);
        assert!(stored.iter().any(|v| v == "tip-from-a-later-version"));
        assert!(stored.iter().any(|v| v == TipId::RoomOpened.as_key()));
    }

    #[test]
    fn second_mark_reports_no_change() {
        let seen = set(&[]);
        let once = mark(&seen, TipId::RoomOpened.as_key()).expect("the first mark changes the set");
        assert!(mark(&once, TipId::RoomOpened.as_key()).is_none());
    }

    #[test]
    fn tip_waits_for_other_surfaces() {
        for surface in [
            Surface::Setup,
            Surface::Tour,
            Surface::CoachMarks,
            Surface::Tips,
        ] {
            let context = TipContext {
                encrypted_room: false,
                running: Some(surface),
            };
            assert!(
                !should_show_tip(TipId::RoomOpened, &set(&[]), &context),
                "{surface:?}"
            );
        }
    }

    #[test]
    fn encryption_tip_needs_encrypted_room() {
        let mut context = ctx();
        assert!(!should_show_tip(TipId::EncryptedRoom, &set(&[]), &context));
        context.encrypted_room = true;
        assert!(should_show_tip(TipId::EncryptedRoom, &set(&[]), &context));
    }

    #[test]
    fn seen_tip_never_shows_again() {
        let seen = set(&[TipId::ThreadOpened.as_key()]);
        assert!(!should_show_tip(TipId::ThreadOpened, &seen, &ctx()));
        assert!(should_show_tip(TipId::RoomOpened, &seen, &ctx()));
    }

    #[test]
    fn tips_pending_until_all_seen() {
        assert!(tips_pending(&set(&[])));
        let all: Vec<&str> = ALL_TIPS.iter().map(|tip| tip.as_key()).collect();
        assert!(!tips_pending(&set(&all)));
        assert!(tips_pending(&set(&["tip-from-a-later-version"])));
    }

    #[test]
    fn first_tip_keys_unchanged() {
        let first: Vec<&str> = ALL_TIPS[..4].iter().map(|tip| tip.as_key()).collect();
        assert_eq!(
            first,
            [
                "tip-room-opened",
                "tip-thread-opened",
                "tip-encrypted-room",
                "tip-widgets-panel"
            ]
        );
    }

    #[test]
    fn tip_keys_are_unique() {
        let keys: BTreeSet<&str> = ALL_TIPS.iter().map(|tip| tip.as_key()).collect();
        assert_eq!(keys.len(), ALL_TIPS.len());
    }

    // The setup says what Breve is before it asks about a window the user hasn't met yet.
    #[test]
    fn first_session_starts_with_setup() {
        let progress = Progress {
            tour_seen: false,
            coachmarks_seen: false,
            tips_pending: true,
        };
        assert_eq!(next_surface(&progress), Surface::Setup);
    }

    #[test]
    fn seen_everything_shows_no_surface() {
        let progress = Progress {
            tour_seen: true,
            coachmarks_seen: true,
            tips_pending: false,
        };
        assert_eq!(next_surface(&progress), Surface::Nothing);
    }

    #[test]
    fn tips_pending_picks_coach_marks() {
        let progress = Progress {
            tour_seen: true,
            coachmarks_seen: false,
            tips_pending: true,
        };
        assert_eq!(next_surface(&progress), Surface::CoachMarks);
    }

    #[test]
    fn tips_run_when_others_idle() {
        let progress = Progress {
            tour_seen: true,
            coachmarks_seen: true,
            tips_pending: true,
        };
        assert_eq!(next_surface(&progress), Surface::Tips);
    }

    #[test]
    fn nothing_runs_when_all_seen() {
        let progress = Progress {
            tour_seen: true,
            coachmarks_seen: true,
            tips_pending: false,
        };
        assert_eq!(next_surface(&progress), Surface::Nothing);
    }

    #[test]
    fn skipping_tour_stops_coach_marks() {
        assert_eq!(
            tour_outcome(true),
            Outcome {
                tour_seen: true,
                coachmarks_seen: true
            }
        );
    }

    #[test]
    fn finished_tour_marks_only_tour_seen() {
        assert_eq!(
            tour_outcome(false),
            Outcome {
                tour_seen: true,
                coachmarks_seen: false
            }
        );
    }
}
