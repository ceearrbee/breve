//! Power levels as Room Settings shows them, split into users with their own level and muted users.
//! It reads the store, and a change re-reads the homeserver in [`super::write`].

use std::collections::HashMap;

use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevels;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::{OwnedUserId, UserId};
use matrix_sdk::Room;

use super::{flatten, mute};

#[derive(Debug, Clone)]
pub(crate) struct Permissions {
    pub levels: RoomPowerLevels,
    pub own: OwnedUserId,
    pub owners: Vec<OwnedUserId>,
    pub names: HashMap<OwnedUserId, String>,
    pub is_space: bool,
}

impl Permissions {
    pub(crate) fn own_level(&self) -> i64 {
        flatten(self.levels.for_user(&self.own))
    }

    /// Falls back to the user ID.
    pub(crate) fn name_of(&self, user: &UserId) -> String {
        self.names
            .get(user)
            .cloned()
            .unwrap_or_else(|| user.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    pub user_id: OwnedUserId,
    pub level: i64,
}

/// Owners first, then each unmuted user with a level of their own, highest first.
pub(crate) fn powered(levels: &RoomPowerLevels, owners: &[OwnedUserId]) -> Vec<Listed> {
    let mut people: Vec<Listed> = owners
        .iter()
        .map(|user_id| Listed {
            user_id: user_id.clone(),
            level: i64::MAX,
        })
        .collect();
    let mut listed: Vec<Listed> = levels
        .users
        .iter()
        .filter(|(user, _)| !owners.contains(user))
        .map(|(user, level)| Listed {
            user_id: user.clone(),
            level: (*level).into(),
        })
        .filter(|person| !mute::is_muted(levels, person.level))
        .collect();
    listed.sort_by(|a, b| {
        b.level
            .cmp(&a.level)
            .then_with(|| a.user_id.cmp(&b.user_id))
    });
    people.extend(listed);
    people
}

pub(crate) fn muted(levels: &RoomPowerLevels) -> Vec<Listed> {
    levels
        .users
        .iter()
        .map(|(user, level)| Listed {
            user_id: user.clone(),
            level: (*level).into(),
        })
        .filter(|person| mute::is_muted(levels, person.level))
        .collect()
}

/// Reads from the store only. `None` when the store has no power levels yet, which is not level 0.
pub(crate) async fn permissions(room: &Room) -> Option<Permissions> {
    let levels = room.power_levels().await.ok()?;
    let privileged = room
        .clone_info()
        .room_version_rules_or_default()
        .authorization
        .explicitly_privilege_room_creators;
    let owners = if privileged {
        room.creators().unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut names = HashMap::new();
    for user in owners.iter().chain(levels.users.keys()) {
        if let Ok(Some(member)) = room.get_member_no_sync(user).await {
            if let Some(name) = crate::matrix::shown_name(member.display_name()) {
                names.insert(user.clone(), name);
            }
        }
    }
    Some(Permissions {
        levels,
        own: room.own_user_id().to_owned(),
        owners,
        names,
        is_space: room.is_space(),
    })
}

pub(crate) fn level_to_change(levels: &RoomPowerLevels, types: &[StateEventType]) -> Option<i64> {
    types
        .iter()
        .map(|ty| i64::from(levels.for_state(ty.clone())))
        .min()
}

pub(crate) async fn required_level(room: &Room, types: &[StateEventType]) -> Option<i64> {
    let levels = room.power_levels().await.ok()?;
    level_to_change(&levels, types)
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::room::power_levels::{
        RoomPowerLevelsEventContent, RoomPowerLevelsSource,
    };
    use matrix_sdk::ruma::room_version_rules::AuthorizationRules;
    use matrix_sdk::ruma::{int, owned_user_id};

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

    fn ids(people: &[Listed]) -> Vec<(&str, i64)> {
        people
            .iter()
            .map(|person| (person.user_id.as_str(), person.level))
            .collect()
    }

    #[test]
    fn owners_first_then_highest_level() {
        let held = levels(|c| {
            c.users.insert(owned_user_id!("@mod:example.org"), int!(50));
            c.users
                .insert(owned_user_id!("@admin:example.org"), int!(100));
            c.users
                .insert(owned_user_id!("@quiet:example.org"), int!(-1));
        });
        assert_eq!(
            ids(&powered(&held, &[owned_user_id!("@root:example.org")])),
            [
                ("@root:example.org", i64::MAX),
                ("@admin:example.org", 100),
                ("@mod:example.org", 50)
            ]
        );
    }

    #[test]
    fn muted_person_only_muted_list() {
        let held = levels(|c| {
            c.users
                .insert(owned_user_id!("@admin:example.org"), int!(100));
            c.users
                .insert(owned_user_id!("@quiet:example.org"), int!(-1));
        });
        assert_eq!(ids(&muted(&held)), [("@quiet:example.org", -1)]);
    }

    #[test]
    fn owner_in_map_shows_once() {
        let held = levels(|c| {
            c.users
                .insert(owned_user_id!("@root:example.org"), int!(100));
        });
        assert_eq!(
            ids(&powered(&held, &[owned_user_id!("@root:example.org")])),
            [("@root:example.org", i64::MAX)]
        );
    }

    #[test]
    fn room_without_person_lists_nobody() {
        let held = levels(|_| {});
        assert!(powered(&held, &[]).is_empty());
        assert!(muted(&held).is_empty());
    }

    #[test]
    fn page_needs_lowest_state_level() {
        let levels = levels(|content| {
            content.state_default = int!(50);
            content
                .events
                .insert(StateEventType::RoomName.into(), int!(75));
            content
                .events
                .insert(StateEventType::RoomTopic.into(), int!(100));
        });
        assert_eq!(
            level_to_change(
                &levels,
                &[StateEventType::RoomName, StateEventType::RoomTopic]
            ),
            Some(75)
        );
        assert_eq!(
            level_to_change(&levels, &[StateEventType::RoomTopic]),
            Some(100)
        );
        assert_eq!(
            level_to_change(&levels, &[StateEventType::RoomJoinRules]),
            Some(50)
        );
        assert_eq!(level_to_change(&levels, &[]), None);
    }
}
