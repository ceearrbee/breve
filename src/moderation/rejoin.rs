//! How a user who left, was removed or was unbanned can rejoin, derived from the room's join rule.

use matrix_sdk::ruma::events::room::join_rules::JoinRule;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rejoin {
    Open,
    Space,
    Invite,
    Ask,
    Unknown,
}

impl Rejoin {
    pub(crate) fn of(rule: Option<&JoinRule>) -> Self {
        match rule {
            Some(JoinRule::Public) => Self::Open,
            Some(JoinRule::Restricted(_)) => Self::Space,
            Some(JoinRule::Knock | JoinRule::KnockRestricted(_)) => Self::Ask,
            Some(_) => Self::Invite,
            None => Self::Unknown,
        }
    }

    /// Wording for a user who is out of the room but not banned.
    pub(crate) fn words(self, name: &str) -> String {
        match self {
            Self::Open => gettextrs::gettext("{name} can join the room again."),
            Self::Space => gettextrs::gettext(
                "{name} can join the room again if they're in a space that the room allows.",
            ),
            Self::Invite => gettextrs::gettext("{name} needs an invite to join the room again."),
            Self::Ask => gettextrs::gettext("{name} can ask to join the room again."),
            Self::Unknown => {
                gettextrs::gettext("{name} can join the room again if the room's rules allow it.")
            }
        }
        .replace("{name}", name)
    }

    /// Wording for several users.
    pub(crate) fn words_for_group(self) -> String {
        match self {
            Self::Invite => gettextrs::gettext("They need an invite to join the room again."),
            _ => self.words(&gettextrs::gettext("They")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::ruma::events::room::join_rules::Restricted;

    #[test]
    fn join_rules_map_to_rejoin() {
        let space = JoinRule::Restricted(Restricted::new(Vec::new()));
        let knock_space = JoinRule::KnockRestricted(Restricted::new(Vec::new()));
        assert_eq!(Rejoin::of(Some(&JoinRule::Public)), Rejoin::Open);
        assert_eq!(Rejoin::of(Some(&JoinRule::Invite)), Rejoin::Invite);
        assert_eq!(Rejoin::of(Some(&JoinRule::Private)), Rejoin::Invite);
        assert_eq!(Rejoin::of(Some(&JoinRule::Knock)), Rejoin::Ask);
        assert_eq!(Rejoin::of(Some(&knock_space)), Rejoin::Ask);
        assert_eq!(Rejoin::of(Some(&space)), Rejoin::Space);
        assert_eq!(Rejoin::of(None), Rejoin::Unknown);
    }

    #[test]
    fn group_words_agree_in_number() {
        assert_eq!(
            Rejoin::Invite.words_for_group(),
            "They need an invite to join the room again."
        );
        assert_eq!(
            Rejoin::Open.words_for_group(),
            "They can join the room again."
        );
    }

    #[test]
    fn rejoin_words_name_user_path() {
        assert_eq!(
            Rejoin::Invite.words("Ana"),
            "Ana needs an invite to join the room again."
        );
        assert_eq!(Rejoin::Open.words("Ana"), "Ana can join the room again.");
        assert_eq!(
            Rejoin::Ask.words("Ana"),
            "Ana can ask to join the room again."
        );
    }
}
