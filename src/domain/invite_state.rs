use matrix_sdk::ruma::events::room::member::MembershipState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InviteState {
    /// No membership, or the user left. An invite can be sent.
    Open,
    Joined,
    Invited,
    Banned,
}

impl InviteState {
    pub(crate) fn of(membership: Option<&MembershipState>) -> Self {
        match membership {
            Some(MembershipState::Join) => Self::Joined,
            Some(MembershipState::Invite) => Self::Invited,
            Some(MembershipState::Ban) => Self::Banned,
            _ => Self::Open,
        }
    }

    pub(crate) fn open(self) -> bool {
        self == Self::Open
    }

    /// Label next to a user who can't get an invite. `None` if an invite can be sent.
    pub(crate) fn label(self) -> Option<String> {
        match self {
            Self::Open => None,
            Self::Joined => Some(gettextrs::gettext("In the room")),
            Self::Invited => Some(gettextrs::gettext("Invited")),
            Self::Banned => Some(gettextrs::gettext("Banned")),
        }
    }
}

/// Offers only a room, not a space or DM, where the user can invite and the invitee can get an
/// invite.
pub(crate) fn offers_invite(
    can_invite: bool,
    direct: bool,
    space: bool,
    state: InviteState,
) -> bool {
    can_invite && !direct && !space && state.open()
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::room::member::MembershipState;

    use super::{offers_invite, InviteState};

    #[test]
    fn members_invitees_banned_no_invite() {
        assert_eq!(
            InviteState::of(Some(&MembershipState::Join)),
            InviteState::Joined
        );
        assert_eq!(
            InviteState::of(Some(&MembershipState::Invite)),
            InviteState::Invited
        );
        assert_eq!(
            InviteState::of(Some(&MembershipState::Ban)),
            InviteState::Banned
        );
        assert!(InviteState::of(Some(&MembershipState::Leave)).open());
        assert!(InviteState::of(None).open());
        assert!(InviteState::Open.label().is_none());
        assert!(InviteState::Banned.label().is_some());
    }

    #[test]
    fn invite_offered_only_where_allowed() {
        assert!(offers_invite(true, false, false, InviteState::Open));
        assert!(!offers_invite(false, false, false, InviteState::Open));
        assert!(
            !offers_invite(true, true, false, InviteState::Open),
            "a direct message"
        );
        assert!(
            !offers_invite(true, false, true, InviteState::Open),
            "a space"
        );
        assert!(!offers_invite(true, false, false, InviteState::Joined));
    }
}
