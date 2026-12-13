//! Finds who else can change power levels after a change, without loading the member list.
//! Only joined users count, as one who left an invite-only room can't return.

use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevels;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::{OwnedUserId, UserId};
use matrix_sdk::Room;

use super::guard::Others;

/// `None` when the default level suffices: then every member can.
pub(super) fn candidates(
    after: &RoomPowerLevels,
    creators: &[OwnedUserId],
    own: &UserId,
) -> Option<Vec<OwnedUserId>> {
    let needed = after.for_state(StateEventType::RoomPowerLevels);
    if after.users_default >= needed {
        return None;
    }
    let mut people: Vec<OwnedUserId> = creators
        .iter()
        .chain(
            after
                .users
                .iter()
                .filter(|(_, level)| **level >= needed)
                .map(|(user, _)| user),
        )
        .filter(|user| user.as_str() != own.as_str())
        .cloned()
        .collect();
    people.sort();
    people.dedup();
    Some(people)
}

pub(super) async fn others_in_control(
    room: &Room,
    after: &RoomPowerLevels,
    creators: &[OwnedUserId],
    own: &UserId,
) -> Others {
    let Some(people) = candidates(after, creators, own) else {
        return if room.joined_members_count() > 1 {
            Others::Keep
        } else {
            Others::Nobody
        };
    };
    let mut unknown = false;
    for person in people {
        match is_joined(room, &person).await {
            Some(true) => return Others::Keep,
            Some(false) => {}
            None => unknown = true,
        }
    }
    if unknown {
        Others::Unknown
    } else {
        Others::Nobody
    }
}

async fn is_joined(room: &Room, user: &UserId) -> Option<bool> {
    if let Ok(Some(member)) = room.get_member_no_sync(user).await {
        return Some(*member.membership() == MembershipState::Join);
    }
    let key = user.to_string();
    match crate::matrix::state_fetch::raw_key(room, StateEventType::RoomMember, &key).await {
        // No membership field reads as unknown, like an error.
        Ok(Some(content)) => content
            .get("membership")
            .and_then(|membership| membership.as_str())
            .map(|membership| membership == "join"),
        Ok(None) => Some(false),
        Err(crate::matrix::state_fetch::RawReadError::Http(error)) => {
            let error = crate::support::net::describe_http(&error);
            tracing::warn!(%error, "failed to read membership of user with power");
            None
        }
        // A parse error's text can quote the event content. None of it is logged.
        Err(crate::matrix::state_fetch::RawReadError::Parse(_)) => {
            tracing::warn!("failed to read membership of user with power");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::room::power_levels::{
        RoomPowerLevelsEventContent, RoomPowerLevelsSource,
    };
    use matrix_sdk::ruma::room_version_rules::AuthorizationRules;
    use matrix_sdk::ruma::{int, owned_user_id, user_id};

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
    fn candidates_at_level_exclude_user() {
        let after = levels(|c| {
            c.users.insert(owned_user_id!("@me:example.org"), int!(100));
            c.users.insert(owned_user_id!("@bob:example.org"), int!(50));
            c.users
                .insert(owned_user_id!("@alice:example.org"), int!(49));
        });
        assert_eq!(
            candidates(&after, &[], user_id!("@me:example.org")),
            Some(vec![owned_user_id!("@bob:example.org")])
        );
    }

    #[test]
    fn creator_is_candidate_once() {
        let after = levels(|c| {
            c.users
                .insert(owned_user_id!("@root:example.org"), int!(100));
        });
        assert_eq!(
            candidates(
                &after,
                &[owned_user_id!("@root:example.org")],
                user_id!("@me:example.org")
            ),
            Some(vec![owned_user_id!("@root:example.org")])
        );
    }

    #[test]
    fn default_power_no_candidate_list() {
        let after = levels(|c| c.users_default = int!(50));
        assert_eq!(candidates(&after, &[], user_id!("@me:example.org")), None);
    }

    #[test]
    fn empty_map_has_no_candidates() {
        assert_eq!(
            candidates(&levels(|_| {}), &[], user_id!("@me:example.org")),
            Some(vec![])
        );
    }
}
