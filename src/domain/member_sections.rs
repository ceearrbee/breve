//! Member list sections, grouped by who can act. They come from [`Role`], which keeps the list
//! and each row's role badge in agreement.

use gettextrs::gettext;

use crate::matrix::power::Role;

/// Sections in list order, most power first. The discriminants are the sort keys.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Bucket {
    Owner = 0,
    Admin = 1,
    Moderator = 2,
    Member = 3,
    Muted = 4,
}

pub(crate) fn member_bucket(role: Role) -> Bucket {
    match role {
        Role::Owner => Bucket::Owner,
        Role::Admin => Bucket::Admin,
        Role::Moderator => Bucket::Moderator,
        Role::Member | Role::Level(_) => Bucket::Member,
        Role::Muted => Bucket::Muted,
    }
}

impl Bucket {
    /// Plural, even for a section with one member.
    pub(crate) fn label(self) -> String {
        match self {
            Self::Owner => gettext("Owners"),
            Self::Admin => gettext("Administrators"),
            Self::Moderator => gettext("Moderators"),
            Self::Member => gettext("Members"),
            Self::Muted => gettext("Muted"),
        }
    }

    pub(crate) fn rank(self) -> i32 {
        self as i32
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum MemberOrder {
    /// Power level, high first, then name.
    #[default]
    Role,
    Name,
    /// Latest membership change first (join, invite, ban or leave), within the list shown.
    Newest,
}

impl MemberOrder {
    pub(crate) const ALL: [Self; 3] = [Self::Role, Self::Name, Self::Newest];

    pub(crate) fn label(self) -> String {
        match self {
            Self::Role => gettext("By Role"),
            Self::Name => gettext("By Name"),
            Self::Newest => gettext("Newest First"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_role_has_its_section() {
        for (role, expected) in [
            (Role::Owner, Bucket::Owner),
            (Role::Admin, Bucket::Admin),
            (Role::Moderator, Bucket::Moderator),
            (Role::Member, Bucket::Member),
            (Role::Level(10), Bucket::Member),
            (Role::Level(-3), Bucket::Member),
            (Role::Muted, Bucket::Muted),
        ] {
            assert_eq!(member_bucket(role), expected, "{role:?}");
        }
    }

    #[test]
    fn sections_rank_in_list_order() {
        let order = [
            Bucket::Owner,
            Bucket::Admin,
            Bucket::Moderator,
            Bucket::Member,
            Bucket::Muted,
        ];
        assert!(order.windows(2).all(|pair| pair[0].rank() < pair[1].rank()));
        assert_eq!(member_bucket(Role::Owner).rank(), 0);
    }
}
