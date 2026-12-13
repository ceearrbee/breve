//! The main button of a room in Join a Room. Join rule, membership and replacement room decide it.
//! A space can let a user in (MSC3083, MSC3787), and a ban list makes a click ask first.

use std::collections::HashSet;

use super::{JoinRule, Membership};

#[derive(Debug, Clone, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts, not a state"
)]
pub(crate) struct JoinFacts {
    pub join_rule: JoinRule,
    pub membership: Option<Membership>,
    pub joined: bool,
    /// A ban list includes the room or its server.
    pub flagged: bool,
    pub replacement: Option<String>,
    pub is_space: bool,
    /// The rooms whose members can join, for a restricted rule.
    pub allowed_rooms: Vec<String>,
    pub joined_rooms: HashSet<String>,
    /// The user asked to join from this dialog.
    pub knocked: bool,
}

impl JoinFacts {
    pub(crate) fn in_allowed_room(&self) -> bool {
        self.allowed_rooms
            .iter()
            .any(|room| self.joined_rooms.contains(room))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Primary {
    Open,
    Join,
    JoinSpace,
    JoinAgain,
    AskToJoin,
    /// The user already asked, so the button is disabled.
    Asked,
    AcceptInvite,
    GoToNewRoom(String),
    /// The room banned the user. The button is disabled.
    Banned,
    /// Only an invite lets a user in. The button is disabled.
    NeedsInvite,
    /// Only members of a specific space can join, and the user is in none. The button is
    /// disabled.
    NeedsSpace,
}

impl Primary {
    pub(crate) fn label(&self) -> String {
        match self {
            Self::Open => gettextrs::gettext("Open"),
            Self::Join => gettextrs::gettext("Join"),
            Self::JoinSpace => gettextrs::gettext("Join Space"),
            Self::JoinAgain => gettextrs::gettext("Join Again"),
            Self::AskToJoin => gettextrs::gettext("Ask to Join"),
            Self::Asked => gettextrs::gettext("Request Sent"),
            Self::AcceptInvite => gettextrs::gettext("Accept Invite"),
            Self::GoToNewRoom(_) => gettextrs::gettext("Go to New Room"),
            Self::Banned => gettextrs::gettext("Banned"),
            Self::NeedsInvite => gettextrs::gettext("Needs an Invite"),
            Self::NeedsSpace => gettextrs::gettext("Needs a Space"),
        }
    }

    pub(crate) fn enabled(&self) -> bool {
        !matches!(
            self,
            Self::Asked | Self::Banned | Self::NeedsInvite | Self::NeedsSpace
        )
    }

    pub(crate) fn reason(&self) -> Option<String> {
        Some(match self {
            Self::Asked => gettextrs::gettext("Request sent. Waiting for a member to approve it."),
            Self::Banned => gettextrs::gettext("You are banned from this room."),
            Self::NeedsInvite => gettextrs::gettext("You need an invite from a member."),
            Self::NeedsSpace => gettextrs::gettext(
                "Only members of a listed space can join, and you aren't in any of them.",
            ),
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct JoinPlan {
    pub primary: Primary,
    /// A ban list includes the room. A click that sends a request asks first.
    pub confirm_first: bool,
    /// A replaced room also offers Join Old Room.
    pub join_old_room: bool,
}

pub(crate) fn plan(facts: &JoinFacts) -> JoinPlan {
    let primary = primary(facts);
    let join_old_room = matches!(primary, Primary::GoToNewRoom(_)) && can_join(facts);
    JoinPlan {
        confirm_first: facts.flagged && primary.enabled() && primary != Primary::Open,
        join_old_room,
        primary,
    }
}

fn primary(facts: &JoinFacts) -> Primary {
    if facts.joined || facts.membership == Some(Membership::Join) {
        return Primary::Open;
    }
    match facts.membership {
        Some(Membership::Ban) => return Primary::Banned,
        Some(Membership::Invite) => return Primary::AcceptInvite,
        Some(Membership::Knock) => return Primary::Asked,
        _ if facts.knocked => return Primary::Asked,
        _ => {}
    }
    if let Some(new_room) = &facts.replacement {
        return Primary::GoToNewRoom(new_room.clone());
    }
    let by_rule = by_rule(facts);
    if facts.membership == Some(Membership::Leave)
        && matches!(by_rule, Primary::Join | Primary::JoinSpace)
    {
        return Primary::JoinAgain;
    }
    by_rule
}

fn by_rule(facts: &JoinFacts) -> Primary {
    let join = if facts.is_space {
        Primary::JoinSpace
    } else {
        Primary::Join
    };
    match facts.join_rule {
        // An unknown rule tries anyway. The homeserver decides.
        JoinRule::Public | JoinRule::Unknown => join,
        JoinRule::Restricted | JoinRule::KnockRestricted if facts.in_allowed_room() => join,
        JoinRule::Invite => Primary::NeedsInvite,
        JoinRule::Knock | JoinRule::KnockRestricted => Primary::AskToJoin,
        JoinRule::Restricted => Primary::NeedsSpace,
    }
}

// Whether the rule lets the user join this room itself. Used for Join Old Room.
fn can_join(facts: &JoinFacts) -> bool {
    matches!(by_rule(facts), Primary::Join | Primary::JoinSpace)
}

#[cfg(test)]
mod tests {
    use super::super::{JoinRule, Membership};
    use super::{plan, JoinFacts, Primary};

    fn facts(rule: JoinRule) -> JoinFacts {
        JoinFacts {
            join_rule: rule,
            ..JoinFacts::default()
        }
    }

    #[test]
    fn each_rule_gives_its_button() {
        for (rule, primary) in [
            (JoinRule::Public, Primary::Join),
            (JoinRule::Unknown, Primary::Join),
            (JoinRule::Invite, Primary::NeedsInvite),
            (JoinRule::Knock, Primary::AskToJoin),
            (JoinRule::Restricted, Primary::NeedsSpace),
            (JoinRule::KnockRestricted, Primary::AskToJoin),
        ] {
            assert_eq!(plan(&facts(rule)).primary, primary, "{rule:?}");
        }
    }

    #[test]
    fn space_says_join_space() {
        let mut space = facts(JoinRule::Public);
        space.is_space = true;
        assert_eq!(plan(&space).primary, Primary::JoinSpace);
    }

    #[test]
    fn restricted_room_admits_space_member() {
        let mut restricted = facts(JoinRule::Restricted);
        restricted.allowed_rooms = vec![
            "!space:example.org".to_owned(),
            "!other:example.org".to_owned(),
        ];
        assert_eq!(plan(&restricted).primary, Primary::NeedsSpace);
        restricted
            .joined_rooms
            .insert("!unrelated:example.org".to_owned());
        assert_eq!(plan(&restricted).primary, Primary::NeedsSpace);
        restricted
            .joined_rooms
            .insert("!other:example.org".to_owned());
        assert_eq!(plan(&restricted).primary, Primary::Join);

        let mut knock = facts(JoinRule::KnockRestricted);
        knock.allowed_rooms = vec!["!space:example.org".to_owned()];
        assert_eq!(plan(&knock).primary, Primary::AskToJoin);
        knock.joined_rooms.insert("!space:example.org".to_owned());
        assert_eq!(plan(&knock).primary, Primary::Join);
    }

    #[test]
    fn membership_wins_over_rule() {
        let mut room = facts(JoinRule::Public);
        room.membership = Some(Membership::Ban);
        assert_eq!(plan(&room).primary, Primary::Banned);
        room.membership = Some(Membership::Invite);
        assert_eq!(plan(&room).primary, Primary::AcceptInvite);
        room.membership = Some(Membership::Knock);
        assert_eq!(plan(&room).primary, Primary::Asked);
        room.membership = Some(Membership::Join);
        assert_eq!(plan(&room).primary, Primary::Open);
    }

    #[test]
    fn left_user_rejoins_if_allowed() {
        let mut room = facts(JoinRule::Public);
        room.membership = Some(Membership::Leave);
        assert_eq!(plan(&room).primary, Primary::JoinAgain);
        let mut closed = facts(JoinRule::Invite);
        closed.membership = Some(Membership::Leave);
        assert_eq!(plan(&closed).primary, Primary::NeedsInvite);
    }

    #[test]
    fn knock_reports_asked_without_summary() {
        let mut room = facts(JoinRule::Knock);
        room.knocked = true;
        assert_eq!(plan(&room).primary, Primary::Asked);
        room.membership = Some(Membership::Ban);
        assert_eq!(plan(&room).primary, Primary::Banned);
        room.membership = Some(Membership::Invite);
        assert_eq!(
            plan(&room).primary,
            Primary::AcceptInvite,
            "a later invite wins"
        );
    }

    #[test]
    fn joined_room_open_no_confirmation() {
        let mut room = facts(JoinRule::Invite);
        room.joined = true;
        room.flagged = true;
        let plan = plan(&room);
        assert_eq!(plan.primary, Primary::Open);
        assert!(!plan.confirm_first, "Open joins nothing");
    }

    #[test]
    fn replaced_room_routes_to_successor() {
        let mut room = facts(JoinRule::Public);
        room.replacement = Some("!new:example.org".to_owned());
        let open = plan(&room);
        assert_eq!(
            open.primary,
            Primary::GoToNewRoom("!new:example.org".to_owned())
        );
        assert!(open.join_old_room);

        let mut closed = facts(JoinRule::Invite);
        closed.replacement = Some("!new:example.org".to_owned());
        assert!(!plan(&closed).join_old_room);
    }

    #[test]
    fn flagged_room_asks_before_join() {
        let mut room = facts(JoinRule::Public);
        room.flagged = true;
        assert!(plan(&room).confirm_first);

        let mut replaced = room.clone();
        replaced.replacement = Some("!new:example.org".to_owned());
        assert!(plan(&replaced).confirm_first, "replaced room still asks");

        let mut banned = room.clone();
        banned.membership = Some(Membership::Ban);
        assert!(!plan(&banned).confirm_first);

        let mut knock = facts(JoinRule::Knock);
        knock.flagged = true;
        assert!(plan(&knock).confirm_first, "knock reaches room too");

        let mut moved = facts(JoinRule::Public);
        moved.flagged = true;
        moved.replacement = Some("!new:example.org".to_owned());
        assert!(plan(&moved).confirm_first, "new room asks too");
    }

    #[test]
    fn disabled_button_explains_why() {
        for off in [
            Primary::Asked,
            Primary::Banned,
            Primary::NeedsInvite,
            Primary::NeedsSpace,
        ] {
            assert!(!off.enabled());
            assert!(off.reason().is_some());
        }
        for on in [
            Primary::Open,
            Primary::Join,
            Primary::JoinSpace,
            Primary::JoinAgain,
            Primary::AskToJoin,
            Primary::AcceptInvite,
            Primary::GoToNewRoom("!n:example.org".to_owned()),
        ] {
            assert!(on.enabled());
            assert!(on.reason().is_none());
            assert!(!on.label().is_empty());
        }
    }
}
