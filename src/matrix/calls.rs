//! Who is in a room's call, from the SDK's `MatrixRTC` membership state (MSC3401). It makes no
//! request. The room list syncs that state. Breve reads calls and can't join one.

use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::Room;

use crate::domain::call_notice::CallFacts;

pub(crate) fn call_participants(room: &Room) -> Vec<OwnedUserId> {
    one_for_each_account(room.active_room_call_participants())
}

pub(crate) fn call_facts(room: &Room) -> CallFacts {
    let people = room.active_room_call_participants();
    CallFacts {
        is_direct: room.is_dm(),
        call_on: !people.is_empty(),
        own_in_call: people.iter().any(|user| user == room.own_user_id()),
    }
}

// The SDK lists an account once per device in the call, so keep the first.
fn one_for_each_account(mut users: Vec<OwnedUserId>) -> Vec<OwnedUserId> {
    let mut seen = std::collections::HashSet::new();
    users.retain(|user| seen.insert(user.clone()));
    users
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::{owned_user_id, room_id, OwnedUserId};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::{async_test, JoinedRoomBuilder};

    use super::{call_facts, call_participants, one_for_each_account};

    #[async_test]
    async fn test_synced_call_names_people() {
        let room_id = room_id!("!room:localhost");
        let alice: OwnedUserId = owned_user_id!("@alice:localhost");
        let bob: OwnedUserId = owned_user_id!("@bob:localhost");
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let own = client.user_id().expect("signed in").to_owned();
        let room = server.sync_joined_room(&client, room_id).await;
        assert!(call_participants(&room).is_empty());
        assert!(!call_facts(&room).call_on);

        let f = EventFactory::new().room(room_id);
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(room_id)
                    .add_state_event(f.call_membership_state(alice.clone(), "PHONE".to_owned()))
                    .add_state_event(f.call_membership_state(bob.clone(), "DESK".to_owned()))
                    .add_state_event(f.call_membership_state(alice.clone(), "LAPTOP".to_owned())),
            )
            .await;
        let people = call_participants(&room);
        assert_eq!(people.len(), 2, "one per account: {people:?}");
        assert!(people.contains(&alice) && people.contains(&bob));
        let facts = call_facts(&room);
        assert!(facts.call_on);
        assert!(!facts.own_in_call);

        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(room_id)
                    .add_state_event(f.call_membership_state(own.clone(), "OWN".to_owned())),
            )
            .await;
        assert!(call_facts(&room).own_in_call, "own device joined");

        let mut left = JoinedRoomBuilder::new(room_id);
        for (user, device) in [
            (&alice, "PHONE"),
            (&bob, "DESK"),
            (&alice, "LAPTOP"),
            (&own, "OWN"),
        ] {
            left = left.add_state_event(
                f.call_membership_state(user.clone(), device.to_owned())
                    .leave(),
            );
        }
        server.sync_room(&client, left).await;
        assert!(call_participants(&room).is_empty(), "each device left");
        assert!(!call_facts(&room).call_on);
    }

    #[test]
    fn two_device_account_counts_once() {
        let alice: OwnedUserId = owned_user_id!("@alice:example.org");
        let bob: OwnedUserId = owned_user_id!("@bob:example.org");
        let listed = vec![alice.clone(), bob.clone(), alice.clone()];
        assert_eq!(one_for_each_account(listed), vec![alice, bob]);
        assert!(one_for_each_account(Vec::new()).is_empty());
    }
}
