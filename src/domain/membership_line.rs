#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Transition {
    Joined,
    Left,
    Removed,
    Banned,
    RemovedAndBanned,
    Unbanned,
    Invited,
    InviteAccepted,
    InviteDeclined,
    InviteCanceled,
    Knocked,
    KnockAccepted,
    KnockWithdrawn,
    KnockDeclined,
}

use crate::support::i18n::fill;
use matrix_sdk::ruma::events::room::member::MembershipState;

const REASON_MAX: usize = 200;

/// `by_self` is true when the member sent the event. `None` when the user would see no
/// change, such as a new display name for a member who stays.
pub(crate) fn transition_of(
    before: Option<&str>,
    after: &str,
    by_self: bool,
) -> Option<Transition> {
    Some(match (before, after) {
        (Some("join"), "join") => return None,
        (Some("invite"), "join") => Transition::InviteAccepted,
        (_, "join") => Transition::Joined,
        (Some("ban"), "leave") => Transition::Unbanned,
        (Some("invite"), "leave") if by_self => Transition::InviteDeclined,
        (Some("invite"), "leave") => Transition::InviteCanceled,
        (Some("knock"), "leave") if by_self => Transition::KnockWithdrawn,
        (Some("knock"), "leave") => Transition::KnockDeclined,
        (_, "leave") if by_self => Transition::Left,
        (_, "leave") => Transition::Removed,
        (Some("join"), "ban") => Transition::RemovedAndBanned,
        (_, "ban") => Transition::Banned,
        (Some("knock"), "invite") => Transition::KnockAccepted,
        (_, "invite") => Transition::Invited,
        (_, "knock") => Transition::Knocked,
        _ => return None,
    })
}

/// `actor` is set only when someone other than the member made the change.
pub(crate) fn sentence(
    transition: Transition,
    name: &str,
    actor: Option<&str>,
    reason: Option<&str>,
) -> String {
    let actor = actor.map(str::trim).filter(|actor| !actor.is_empty());
    let template = match actor {
        Some(_) => by_actor(transition).unwrap_or_else(|| plain(transition)),
        None => plain(transition),
    };
    let line = fill(
        &template,
        &[("{actor}", actor.unwrap_or_default()), ("{name}", name)],
    );
    with_reason(line, reason)
}

fn with_reason(line: String, reason: Option<&str>) -> String {
    match clean_reason(reason) {
        Some(reason) => fill(
            &gettextrs::gettext("{sentence}. Reason: {reason}"),
            &[("{sentence}", &line), ("{reason}", &reason)],
        ),
        None => line,
    }
}

fn plain(transition: Transition) -> String {
    use Transition as T;
    match transition {
        T::Joined => gettextrs::gettext("{name} joined"),
        T::Left => gettextrs::gettext("{name} left"),
        T::Removed => gettextrs::gettext("{name} was removed"),
        T::Banned => gettextrs::gettext("{name} was banned"),
        T::RemovedAndBanned => gettextrs::gettext("{name} was removed and banned"),
        T::Unbanned => gettextrs::gettext("{name} was unbanned"),
        T::Invited => gettextrs::gettext("{name} was invited"),
        T::InviteAccepted => gettextrs::gettext("{name} accepted the invite"),
        T::InviteDeclined => gettextrs::gettext("{name} declined the invite"),
        T::InviteCanceled => gettextrs::gettext("{name}'s invite was canceled"),
        T::Knocked => gettextrs::gettext("{name} asked to join"),
        T::KnockAccepted => gettextrs::gettext("{name}'s request to join was accepted"),
        T::KnockWithdrawn => gettextrs::gettext("{name} canceled their request to join"),
        T::KnockDeclined => gettextrs::gettext("{name}'s request to join was declined"),
    }
}

fn by_actor(transition: Transition) -> Option<String> {
    use Transition as T;
    Some(match transition {
        T::Removed => gettextrs::gettext("{actor} removed {name}"),
        T::Banned => gettextrs::gettext("{actor} banned {name}"),
        T::RemovedAndBanned => gettextrs::gettext("{actor} removed and banned {name}"),
        T::Unbanned => gettextrs::gettext("{actor} unbanned {name}"),
        T::Invited => gettextrs::gettext("{actor} invited {name}"),
        T::InviteCanceled => gettextrs::gettext("{actor} canceled {name}'s invite"),
        T::KnockAccepted => gettextrs::gettext("{actor} accepted {name}'s request to join"),
        T::KnockDeclined => gettextrs::gettext("{actor} declined {name}'s request to join"),
        _ => return None,
    })
}

/// `actor` is the moderator, when the event names one.
pub(crate) fn own_removal(banned: bool, actor: Option<&str>, reason: Option<&str>) -> String {
    let actor = actor.map(str::trim).filter(|actor| !actor.is_empty());
    let line = match (banned, actor) {
        (false, Some(actor)) => fill(
            &gettextrs::gettext("{actor} removed you from this room"),
            &[("{actor}", actor)],
        ),
        (true, Some(actor)) => fill(
            &gettextrs::gettext("{actor} banned you from this room"),
            &[("{actor}", actor)],
        ),
        (false, None) => gettextrs::gettext("You were removed from this room"),
        (true, None) => gettextrs::gettext("You were banned from this room"),
    };
    with_reason(line, reason)
}

/// One line, trimmed, with no characters that hide or reverse the surrounding text, capped
/// at `REASON_MAX`. `None` for a missing or empty reason.
pub(crate) fn clean_reason(reason: Option<&str>) -> Option<String> {
    let spaced: String = reason?
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let visible = crate::support::chars::visible(&spaced);
    let words: Vec<&str> = visible.split_whitespace().collect();
    if words.is_empty() {
        return None;
    }
    let line = words.join(" ");
    if line.chars().count() <= REASON_MAX {
        return Some(line);
    }
    let cut: String = line.chars().take(REASON_MAX - 1).collect();
    Some(format!("{}…", cut.trim_end()))
}

pub(crate) fn leaves_room(membership: &MembershipState) -> bool {
    matches!(membership, MembershipState::Leave | MembershipState::Ban)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_in_value_is_kept() {
        assert_eq!(
            sentence(Transition::Removed, "Ana", Some("{name}"), Some("{reason}")),
            "{name} removed Ana. Reason: {reason}"
        );
        assert_eq!(
            sentence(Transition::Banned, "{actor}", Some("Bob"), None),
            "Bob banned {actor}"
        );
        assert_eq!(
            own_removal(false, Some("{sentence}"), Some("x")),
            "{sentence} removed you from this room. Reason: x"
        );
    }

    #[test]
    fn leave_and_ban_end_membership() {
        assert!(leaves_room(&MembershipState::Leave));
        assert!(leaves_room(&MembershipState::Ban));
        assert!(!leaves_room(&MembershipState::Join));
        assert!(!leaves_room(&MembershipState::Invite));
        assert!(!leaves_room(&MembershipState::Knock));
    }

    #[test]
    fn filler_only_reason_is_empty() {
        assert_eq!(clean_reason(Some("\u{3164}")), None);
        assert_eq!(clean_reason(Some("a\u{2028}b")).as_deref(), Some("ab"));
    }

    #[test]
    fn reason_loses_its_hidden_characters() {
        assert_eq!(
            clean_reason(Some("spam\u{202E}gnimaps\u{200B} ads")).as_deref(),
            Some("spamgnimaps ads")
        );
        assert_eq!(clean_reason(Some("\u{202E}\u{200B}")), None);
        assert_eq!(clean_reason(Some("a\u{7}b")).as_deref(), Some("a b"));
    }

    #[test]
    fn removal_names_moderator_and_reason() {
        assert_eq!(
            sentence(Transition::Removed, "Ana", Some("Bob"), Some("spam")),
            "Bob removed Ana. Reason: spam"
        );
        assert_eq!(
            sentence(Transition::RemovedAndBanned, "Ana", Some("Bob"), None),
            "Bob removed and banned Ana"
        );
    }

    #[test]
    fn no_actor_sentence_is_passive() {
        assert_eq!(
            sentence(Transition::Banned, "Ana", None, None),
            "Ana was banned"
        );
        assert_eq!(
            sentence(Transition::Banned, "Ana", Some("  "), None),
            "Ana was banned"
        );
    }

    #[test]
    fn own_change_uses_name_reason() {
        assert_eq!(
            sentence(Transition::Left, "Ana", Some("Ana"), Some("moving on")),
            "Ana left. Reason: moving on"
        );
        assert_eq!(
            sentence(Transition::KnockWithdrawn, "Ana", Some("Bob"), Some("oops")),
            "Ana canceled their request to join. Reason: oops"
        );
    }

    #[test]
    fn empty_reason_shows_nothing() {
        assert_eq!(
            sentence(Transition::Removed, "Ana", None, Some(" \n\t ")),
            "Ana was removed"
        );
    }

    #[test]
    fn reason_is_one_line_bounded() {
        assert_eq!(
            clean_reason(Some("  too\nmany\r\n  lines ")).as_deref(),
            Some("too many lines")
        );
        let long = "é".repeat(500);
        let clipped = clean_reason(Some(&long)).unwrap();
        assert_eq!(clipped.chars().count(), REASON_MAX);
        assert!(clipped.ends_with('…'));
        assert_eq!(clean_reason(None), None);
    }

    #[test]
    fn reason_markup_passes_verbatim() {
        assert_eq!(
            clean_reason(Some("<b>x</b> & y")).as_deref(),
            Some("<b>x</b> & y")
        );
    }

    #[test]
    fn own_removal_names_moderator_reason() {
        assert_eq!(
            own_removal(false, Some("Bob"), Some("spam")),
            "Bob removed you from this room. Reason: spam"
        );
        assert_eq!(
            own_removal(true, None, None),
            "You were banned from this room"
        );
        assert_eq!(
            own_removal(true, Some(""), Some(" ")),
            "You were banned from this room"
        );
    }

    #[test]
    fn each_membership_pair_has_transition() {
        use Transition as T;
        let cases = [
            (Some("join"), "join", true, None),
            (Some("invite"), "join", true, Some(T::InviteAccepted)),
            (None, "join", true, Some(T::Joined)),
            (Some("ban"), "leave", false, Some(T::Unbanned)),
            (Some("invite"), "leave", true, Some(T::InviteDeclined)),
            (Some("invite"), "leave", false, Some(T::InviteCanceled)),
            (Some("knock"), "leave", true, Some(T::KnockWithdrawn)),
            (Some("knock"), "leave", false, Some(T::KnockDeclined)),
            (Some("join"), "leave", true, Some(T::Left)),
            (Some("join"), "leave", false, Some(T::Removed)),
            (Some("join"), "ban", false, Some(T::RemovedAndBanned)),
            (Some("leave"), "ban", false, Some(T::Banned)),
            (Some("knock"), "invite", false, Some(T::KnockAccepted)),
            (None, "invite", false, Some(T::Invited)),
            (None, "knock", true, Some(T::Knocked)),
            (None, "unknown", true, None),
        ];
        for (before, after, by_self, want) in cases {
            assert_eq!(
                transition_of(before, after, by_self),
                want,
                "{before:?} → {after}"
            );
        }
    }
}
