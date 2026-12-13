use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevels;

use super::mute;

pub(crate) const ADMIN: i64 = 100;
pub(crate) const MODERATOR: i64 = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    Owner,
    Admin,
    Moderator,
    Member,
    Muted,
    Level(i64),
}

impl Role {
    pub(crate) fn of(levels: &RoomPowerLevels, level: i64) -> Self {
        Self::from_facts(
            level,
            levels.users_default.into(),
            mute::is_muted(levels, level),
        )
    }

    pub(crate) fn from_facts(level: i64, default: i64, muted: bool) -> Self {
        match level {
            i64::MAX => Self::Owner,
            _ if muted => Self::Muted,
            // Check the default first: a user with no level of their own is a member.
            level if level == default => Self::Member,
            level if level >= ADMIN => Self::Admin,
            level if level >= MODERATOR => Self::Moderator,
            level => Self::Level(level),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn default_of_room_is_member() {
        use super::Role;
        assert_eq!(Role::from_facts(50, 50, false), Role::Member);
        assert_eq!(Role::from_facts(100, 50, false), Role::Admin);
        assert_eq!(Role::from_facts(50, 0, false), Role::Moderator);
    }

    use matrix_sdk::ruma::events::room::power_levels::{
        RoomPowerLevelsEventContent, RoomPowerLevelsSource,
    };
    use matrix_sdk::ruma::int;
    use matrix_sdk::ruma::room_version_rules::AuthorizationRules;

    use super::*;

    fn levels(edit: impl FnOnce(&mut RoomPowerLevelsEventContent)) -> RoomPowerLevels {
        let mut content = RoomPowerLevelsEventContent::new(&AuthorizationRules::V11);
        edit(&mut content);
        RoomPowerLevels::new(
            RoomPowerLevelsSource::Original(content),
            &AuthorizationRules::V11,
            Vec::new(),
        )
    }

    #[test]
    fn each_level_has_its_role() {
        let room = levels(|_| {});
        assert_eq!(Role::of(&room, i64::MAX), Role::Owner);
        assert_eq!(Role::of(&room, 150), Role::Admin);
        assert_eq!(Role::of(&room, 100), Role::Admin);
        assert_eq!(Role::of(&room, 99), Role::Moderator);
        assert_eq!(Role::of(&room, 50), Role::Moderator);
        assert_eq!(Role::of(&room, 10), Role::Level(10));
        assert_eq!(Role::of(&room, 0), Role::Member);
        assert_eq!(Role::of(&room, -1), Role::Muted);
    }

    #[test]
    fn member_has_default_of_room() {
        let room = levels(|c| c.users_default = int!(10));
        assert_eq!(Role::of(&room, 10), Role::Member);
        assert_eq!(Role::of(&room, 0), Role::Level(0), "0 can still talk here");
    }

    #[test]
    fn silent_room_default_is_member() {
        let room = levels(|c| c.events_default = int!(50));
        assert_eq!(Role::of(&room, 0), Role::Member);
        assert_eq!(Role::of(&room, -1), Role::Muted);
    }
}
