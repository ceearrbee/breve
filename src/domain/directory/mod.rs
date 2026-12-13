pub(crate) mod avatar_choice;
pub(crate) mod ban_match;
pub(crate) mod contact;
pub(crate) mod facts;
pub(crate) mod filter;
pub(crate) mod join_action;
pub(crate) mod looked_at;
pub(crate) mod peek_lines;
pub(crate) mod query_kind;
pub(crate) mod sort;
pub(crate) mod tags;

use matrix_sdk::ruma::{OwnedMxcUri, OwnedRoomAliasId, OwnedRoomId};

/// How a user can join the room. [`JoinRule::label`] has the user-facing text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum JoinRule {
    Public,
    Invite,
    Knock,
    Restricted,
    KnockRestricted,
    #[default]
    Unknown,
}

impl JoinRule {
    pub(crate) fn from_kind(kind: &str) -> Self {
        match kind {
            "public" => Self::Public,
            "invite" => Self::Invite,
            "knock" => Self::Knock,
            "restricted" => Self::Restricted,
            "knock_restricted" => Self::KnockRestricted,
            _ => Self::Unknown,
        }
    }

    pub(crate) fn label(self) -> String {
        match self {
            Self::Public => gettextrs::gettext("Anyone can join"),
            Self::Invite => gettextrs::gettext("Only invited people can join"),
            Self::Knock => gettextrs::gettext("People can ask to join"),
            Self::Restricted => gettextrs::gettext("Members of a specific space can join"),
            Self::KnockRestricted => gettextrs::gettext(
                "Members of a specific space can join. Other people can ask to join",
            ),
            Self::Unknown => gettextrs::gettext("The homeserver didn't specify who can join"),
        }
    }

    /// For `KnockRestricted`, only users outside the listed spaces must knock.
    pub(crate) fn takes_a_knock(self) -> bool {
        matches!(self, Self::Knock | Self::KnockRestricted)
    }

    pub(crate) fn uses_spaces(self) -> bool {
        matches!(self, Self::Restricted | Self::KnockRestricted)
    }
}

/// The membership the room summary reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Membership {
    Join,
    Invite,
    Knock,
    Leave,
    Ban,
}

impl Membership {
    /// An unknown name gives `None`.
    pub(crate) fn from_state(state: &str) -> Option<Self> {
        Some(match state {
            "join" => Self::Join,
            "invite" => Self::Invite,
            "knock" => Self::Knock,
            "leave" => Self::Leave,
            "ban" => Self::Ban,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PublicRoom {
    pub room_id: OwnedRoomId,
    pub alias: Option<OwnedRoomAliasId>,
    /// The room name, else the canonical alias, else the room ID.
    pub display_name: String,
    pub topic: String,
    pub members: u64,
    pub avatar_url: Option<OwnedMxcUri>,
    /// A user who hasn't joined can read the history.
    pub world_readable: bool,
    pub guest_can_join: bool,
    pub join_rule: JoinRule,
    pub is_space: bool,
}

impl PublicRoom {
    /// A room with only an ID, shown as a row before the homeserver answers.
    pub(crate) fn bare(room_id: OwnedRoomId) -> Self {
        Self {
            display_name: room_id.to_string(),
            room_id,
            alias: None,
            topic: String::new(),
            members: 0,
            avatar_url: None,
            world_readable: false,
            guest_can_join: false,
            join_rule: JoinRule::Unknown,
            is_space: false,
        }
    }

    /// The server name in the room ID. A version 12 room has none.
    pub(crate) fn id_server(&self) -> Option<&str> {
        self.room_id
            .server_name()
            .map(matrix_sdk::ruma::ServerName::as_str)
    }
}

/// What Breve knows about a listed room from sources other than the directory.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Context {
    pub joined: bool,
    /// A ban list the user joined includes the room or its server.
    pub flagged: bool,
    pub replaced: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Kind {
    #[default]
    All,
    Rooms,
    Spaces,
}

impl Kind {
    /// Whether a room of this kind is shown. A homeserver can ignore the MSC3827 filter, so
    /// the list applies the filter again.
    pub(crate) fn retains_room(self, is_space: bool) -> bool {
        match self {
            Self::All => true,
            Self::Rooms => !is_space,
            Self::Spaces => is_space,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{JoinRule, Kind, Membership, PublicRoom};
    use matrix_sdk::ruma::owned_room_id;

    #[test]
    fn protocol_name_maps_join_rule() {
        for (kind, rule) in [
            ("public", JoinRule::Public),
            ("invite", JoinRule::Invite),
            ("knock", JoinRule::Knock),
            ("restricted", JoinRule::Restricted),
            ("knock_restricted", JoinRule::KnockRestricted),
            ("private", JoinRule::Unknown),
            ("", JoinRule::Unknown),
            ("PUBLIC", JoinRule::Unknown),
        ] {
            assert_eq!(JoinRule::from_kind(kind), rule, "{kind}");
        }
        assert!(JoinRule::KnockRestricted.takes_a_knock());
        assert!(JoinRule::KnockRestricted.uses_spaces());
        assert!(!JoinRule::Public.takes_a_knock());
        assert!(!JoinRule::Unknown.uses_spaces());
    }

    #[test]
    fn membership_reads_five_states_only() {
        assert_eq!(Membership::from_state("ban"), Some(Membership::Ban));
        assert_eq!(Membership::from_state("leave"), Some(Membership::Leave));
        assert_eq!(Membership::from_state("knock"), Some(Membership::Knock));
        assert_eq!(Membership::from_state("invite"), Some(Membership::Invite));
        assert_eq!(Membership::from_state("join"), Some(Membership::Join));
        assert_eq!(Membership::from_state("xyz.custom"), None);
    }

    #[test]
    fn v12_room_no_id_server() {
        let old = PublicRoom::bare(owned_room_id!("!a:example.org"));
        assert_eq!(old.id_server(), Some("example.org"));
        assert_eq!(old.display_name, "!a:example.org");
        let new = PublicRoom::bare(owned_room_id!(
            "!31hneApxJ_1o-63DmFrpeqnkFfWppnzWso1JvH3ogLM"
        ));
        assert_eq!(new.id_server(), None);
    }

    #[test]
    fn kind_filter_retains_matching_rooms() {
        assert!(Kind::All.retains_room(true) && Kind::All.retains_room(false));
        assert!(Kind::Rooms.retains_room(false) && !Kind::Rooms.retains_room(true));
        assert!(Kind::Spaces.retains_room(true) && !Kind::Spaces.retains_room(false));
    }
}
