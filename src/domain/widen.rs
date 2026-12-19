//! Changes that open a room to more users, and the confirmation asked before each. Slash
//! commands and the Access page of Room Settings share the text.

use gettextrs::gettext;
use matrix_sdk::ruma::api::client::room::Visibility;
use matrix_sdk::ruma::events::room::history_visibility::HistoryVisibility;
use matrix_sdk::ruma::events::room::join_rules::JoinRule;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Widening {
    JoinPublic,
    /// A space rule, or one more space added to its list.
    JoinSpaces,
    HistoryPublic,
    DirectoryPublic,
    GuestsIn,
}

impl Widening {
    pub(crate) fn of_join(rule: &JoinRule) -> Option<Self> {
        match rule {
            JoinRule::Public => Some(Self::JoinPublic),
            JoinRule::Restricted(_) | JoinRule::KnockRestricted(_) => Some(Self::JoinSpaces),
            _ => None,
        }
    }

    /// [`Self::of_join`] for a change from `current`. A rule no more open than `current`
    /// asks nothing.
    pub(crate) fn of_join_change(
        current: crate::domain::join_rule::JoinKind,
        rule: &JoinRule,
    ) -> Option<Self> {
        use crate::domain::join_rule::JoinKind;
        match Self::of_join(rule)? {
            Self::JoinPublic if current == JoinKind::Public => None,
            Self::JoinSpaces if current == JoinKind::Public || current.uses_spaces() => None,
            widening => Some(widening),
        }
    }

    pub(crate) fn of_history(visibility: &HistoryVisibility) -> Option<Self> {
        matches!(visibility, HistoryVisibility::WorldReadable).then_some(Self::HistoryPublic)
    }

    pub(crate) fn of_directory(visibility: &Visibility) -> Option<Self> {
        matches!(visibility, Visibility::Public).then_some(Self::DirectoryPublic)
    }

    pub(crate) fn of_guests(allowed: bool) -> Option<Self> {
        allowed.then_some(Self::GuestsIn)
    }
}

pub(crate) struct Words {
    pub heading: String,
    pub body: String,
    pub verb: String,
}

pub(crate) fn words(widening: Widening) -> Words {
    let (heading, body, verb) = match widening {
        Widening::JoinPublic => (
            gettext("Make This Room Public?"),
            gettext("Anyone can join this room without an invite."),
            gettext("Make Public"),
        ),
        Widening::JoinSpaces => (
            gettext("Allow Space Members to Join?"),
            gettext("Members of a listed space can join this room without an invite."),
            gettext("Allow"),
        ),
        Widening::HistoryPublic => (
            gettext("Make Message History Public?"),
            gettext(
                "Anyone, including non-members, can read messages sent from now on. This cannot be undone for messages already read.",
            ),
            gettext("Make Public"),
        ),
        Widening::DirectoryPublic => (
            gettext("Show This Room in the Directory?"),
            gettext("Anyone can find this room in the public room directory on your homeserver."),
            gettext("Show"),
        ),
        Widening::GuestsIn => (
            gettext("Allow Guests?"),
            gettext("People with guest accounts on the homeserver will be able to join and read this room."),
            gettext("Allow"),
        ),
    };
    Words {
        heading,
        body,
        verb,
    }
}

pub(crate) fn directory_words(rooms: usize) -> Words {
    Words {
        heading: crate::support::i18n::ngettext(
            "Show {n} Room in the Directory?",
            "Show {n} Rooms in the Directory?",
            rooms,
        ),
        body: gettext(
            "Anyone can find these rooms in the public room directory on your homeserver.",
        ),
        verb: gettext("Show"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bulk_publish_names_count() {
        assert_eq!(directory_words(3).heading, "Show 3 Rooms in the Directory?");
    }

    #[test]
    fn join_change_asks_only_opening() {
        use crate::domain::join_rule::JoinKind;
        let spaces = || {
            matrix_sdk::ruma::events::room::join_rules::Restricted::new(vec![
                matrix_sdk::ruma::events::room::join_rules::AllowRule::room_membership(
                    matrix_sdk::ruma::owned_room_id!("!s:example.org"),
                ),
            ])
        };
        let space = JoinRule::Restricted(spaces());
        let space_or_ask = JoinRule::KnockRestricted(spaces());
        assert_eq!(Widening::of_join_change(JoinKind::Public, &space), None);
        assert_eq!(
            Widening::of_join_change(JoinKind::Public, &JoinRule::Invite),
            None
        );
        assert_eq!(
            Widening::of_join_change(JoinKind::Space, &space_or_ask),
            None
        );
        assert_eq!(
            Widening::of_join_change(JoinKind::KnockOrSpace, &space),
            None
        );
        assert_eq!(
            Widening::of_join_change(JoinKind::Invite, &space),
            Some(Widening::JoinSpaces)
        );
        assert_eq!(
            Widening::of_join_change(JoinKind::Knock, &space_or_ask),
            Some(Widening::JoinSpaces)
        );
        assert_eq!(
            Widening::of_join_change(JoinKind::Space, &JoinRule::Public),
            Some(Widening::JoinPublic)
        );
        assert_eq!(
            Widening::of_join_change(JoinKind::Public, &JoinRule::Public),
            None
        );
    }

    #[test]
    fn only_widest_choice_asks() {
        assert_eq!(
            Widening::of_join(&JoinRule::Public),
            Some(Widening::JoinPublic)
        );
        assert_eq!(Widening::of_join(&JoinRule::Invite), None);
        assert_eq!(Widening::of_join(&JoinRule::Knock), None);
        assert_eq!(
            Widening::of_history(&HistoryVisibility::WorldReadable),
            Some(Widening::HistoryPublic)
        );
        for narrower in [
            HistoryVisibility::Shared,
            HistoryVisibility::Invited,
            HistoryVisibility::Joined,
        ] {
            assert_eq!(Widening::of_history(&narrower), None);
        }
        assert_eq!(
            Widening::of_directory(&Visibility::Public),
            Some(Widening::DirectoryPublic)
        );
        assert_eq!(Widening::of_directory(&Visibility::Private), None);
        assert_eq!(Widening::of_guests(true), Some(Widening::GuestsIn));
        assert_eq!(Widening::of_guests(false), None);
    }

    #[test]
    fn space_rule_asks_first() {
        use matrix_sdk::ruma::events::room::join_rules::Restricted;
        let restricted = Restricted::new(Vec::new());
        assert_eq!(
            Widening::of_join(&JoinRule::Restricted(restricted.clone())),
            Some(Widening::JoinSpaces)
        );
        assert_eq!(
            Widening::of_join(&JoinRule::KnockRestricted(restricted)),
            Some(Widening::JoinSpaces)
        );
    }

    #[test]
    fn each_widening_has_own_heading() {
        let all = [
            Widening::JoinPublic,
            Widening::JoinSpaces,
            Widening::HistoryPublic,
            Widening::DirectoryPublic,
            Widening::GuestsIn,
        ];
        let headings: std::collections::BTreeSet<String> = all
            .into_iter()
            .map(words)
            .inspect(|w| assert!(!w.body.is_empty() && !w.verb.is_empty()))
            .map(|w| w.heading)
            .collect();
        assert_eq!(headings.len(), all.len());
    }
}
