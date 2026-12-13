//! One user's display name and avatar in one room, taken from their member event.
//! The profile window (`domain::profile_header`) shows them.

use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::UserId;
use matrix_sdk::Room;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MemberProfile {
    pub membership: crate::domain::profile_header::Membership,
    pub profile: crate::domain::profile_header::Profile,
    pub role: super::power::Role,
    /// When the membership last changed, or `None` for a stripped event.
    pub since_ms: Option<u64>,
}

/// Reads the store. With `sync`, a joined room that has no member event yet loads the member list
/// once. `None` means the room has no event for the user.
pub(crate) async fn member_profile(
    room: &Room,
    user_id: &UserId,
    sync: bool,
) -> Option<MemberProfile> {
    let mut member = room.get_member_no_sync(user_id).await.ok().flatten();
    if member.is_none() && sync && room.state() == matrix_sdk::RoomState::Joined {
        // Lazy loading leaves members out of the store until the list loads.
        if let Err(error) = room.sync_members().await {
            tracing::warn!(
                error = %crate::support::net::describe_sdk(&error),
                "failed to sync members before profile"
            );
        }
        member = room.get_member_no_sync(user_id).await.ok().flatten();
    }
    let member = member?;
    let membership = membership_of(member.membership())?;
    let profile = crate::domain::profile_header::Profile {
        name: super::names::shown_name(member.display_name()),
        avatar_url: member.avatar_url().map(ToString::to_string),
    };
    let levels = room.power_levels_or_default().await;
    let level = super::power::flatten(member.power_level());
    let role = super::power::Role::from_facts(
        level,
        levels.users_default.into(),
        super::power::mute::is_muted(&levels, level),
    );
    Some(MemberProfile {
        membership,
        profile,
        role,
        since_ms: super::members::membership_since(&member),
    })
}

fn membership_of(state: &MembershipState) -> Option<crate::domain::profile_header::Membership> {
    use crate::domain::profile_header::Membership;
    Some(match state {
        MembershipState::Join => Membership::Join,
        MembershipState::Invite => Membership::Invite,
        MembershipState::Knock => Membership::Knock,
        MembershipState::Leave => Membership::Leave,
        MembershipState::Ban => Membership::Ban,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::room::member::MembershipState;
    use matrix_sdk::ruma::{mxc_uri, room_id, user_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::{async_test, JoinedRoomBuilder};

    use crate::domain::profile_header::Membership;

    #[test]
    fn every_meaningful_membership_maps() {
        use MembershipState as M;
        assert_eq!(super::membership_of(&M::Join), Some(Membership::Join));
        assert_eq!(super::membership_of(&M::Invite), Some(Membership::Invite));
        assert_eq!(super::membership_of(&M::Knock), Some(Membership::Knock));
        assert_eq!(super::membership_of(&M::Leave), Some(Membership::Leave));
        assert_eq!(super::membership_of(&M::Ban), Some(Membership::Ban));
        assert_eq!(super::membership_of(&M::from("org.example.odd")), None);
    }

    #[async_test]
    async fn test_room_profile_from_member_event() {
        let room_id = room_id!("!profiles:localhost");
        let ada = user_id!("@alice:localhost");
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room = server.sync_joined_room(&client, room_id).await;
        let f = EventFactory::new().room(room_id);
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(room_id).add_state_event(
                    f.member(ada)
                        .membership(MembershipState::Join)
                        .display_name("Alice (work)")
                        .avatar_url(mxc_uri!("mxc://localhost/work")),
                ),
            )
            .await;

        let got = super::member_profile(&room, ada, false)
            .await
            .expect("in the store");
        assert_eq!(got.membership, Membership::Join);
        assert_eq!(got.profile.name.as_deref(), Some("Alice (work)"));
        assert_eq!(
            got.profile.avatar_url.as_deref(),
            Some("mxc://localhost/work")
        );
        assert_eq!(got.role, crate::matrix::power::Role::Member);
    }

    #[async_test]
    async fn test_left_member_reads_as_leave() {
        let room_id = room_id!("!left:localhost");
        let ada = user_id!("@alice:localhost");
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room = server.sync_joined_room(&client, room_id).await;
        let f = EventFactory::new().room(room_id);
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(room_id)
                    .add_state_event(f.member(ada).membership(MembershipState::Leave)),
            )
            .await;

        let got = super::member_profile(&room, ada, false)
            .await
            .expect("a leave event");
        assert_eq!(got.membership, Membership::Leave);
    }
}
