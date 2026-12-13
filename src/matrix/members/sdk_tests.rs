use std::collections::BTreeMap;

use matrix_sdk::ruma::events::room::member::{MembershipState, RoomMemberEventContent};
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::{int, room_id, user_id, RoomVersionId};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_test::{async_test, JoinedRoomBuilder};

use super::{load, member_info};

#[async_test]
async fn test_missing_power_levels_no_capabilities() {
    let server = MatrixMockServer::new().await;
    let room = crate::test_support::mock_joined_room(
        &server,
        matrix_sdk::ruma::room_id!("!bare:localhost"),
    )
    .await;
    assert!(super::my_capabilities(&room).await.is_none());
    assert!(crate::matrix::power::view::permissions(&room)
        .await
        .is_none());
}

// The missing own member event is read from the homeserver. A new avatar keeps the room nick.
#[async_test]
async fn test_room_avatar_write_preserves_nick() {
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    let room_id = room_id!("!room:localhost");
    let server = MatrixMockServer::new().await;
    let room = crate::test_support::mock_joined_room(&server, room_id).await;
    Mock::given(method("GET"))
        .and(path_regex(r"/state/m\.room\.member/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "membership": "join",
            "displayname": "Nick"
        })))
        .mount(server.server())
        .await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::RoomMember)
        .body_matches_partial_json(serde_json::json!({
            "membership": "join",
            "displayname": "Nick",
            "avatar_url": "mxc://localhost/new"
        }))
        .ok(matrix_sdk::ruma::owned_event_id!("$member"))
        .mock_once()
        .mount()
        .await;

    let mxc = matrix_sdk::ruma::OwnedMxcUri::from("mxc://localhost/new");
    super::set_room_member_avatar(&room, &mxc)
        .await
        .expect("the picture");
}

// The store still holds the nick from before a recent change, but a new avatar keeps the
// homeserver's nick.
#[async_test]
async fn test_picture_change_sends_homeserver_nick() {
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    let room_id = room_id!("!room:localhost");
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let me = client.user_id().expect("a user").to_owned();
    let old = EventFactory::new()
        .room(room_id)
        .member(&me)
        .display_name("Old");
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id).add_state_event(old),
        )
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"/state/m\.room\.member/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "membership": "join",
            "displayname": "New"
        })))
        .mount(server.server())
        .await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::RoomMember)
        .body_matches_partial_json(serde_json::json!({ "displayname": "New" }))
        .ok(matrix_sdk::ruma::owned_event_id!("$member"))
        .mock_once()
        .mount()
        .await;

    let mxc = matrix_sdk::ruma::OwnedMxcUri::from("mxc://localhost/new");
    super::set_room_member_avatar(&room, &mxc)
        .await
        .expect("the picture");
}

#[async_test]
async fn test_unknown_own_member_sends_nothing() {
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    let room_id = room_id!("!room:localhost");
    let server = MatrixMockServer::new().await;
    let room = crate::test_support::mock_joined_room(&server, room_id).await;
    Mock::given(method("GET"))
        .and(path_regex(r"/state/m\.room\.member/"))
        .respond_with(ResponseTemplate::new(500))
        .mount(server.server())
        .await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::RoomMember)
        .ok(matrix_sdk::ruma::owned_event_id!("$member"))
        .never()
        .mount()
        .await;

    assert!(super::set_room_nick(&room, "New").await.is_err());
}

#[async_test]
async fn test_load_returns_members_with_levels() {
    let room_id = room_id!("!room:localhost");
    let alice = user_id!("@alice:localhost");
    let bob = user_id!("@bob:localhost");

    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;

    let room = server.sync_joined_room(&client, room_id).await;

    let f = EventFactory::new().room(room_id);
    let mut levels = BTreeMap::from([(bob.to_owned(), int!(100))]);
    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_state_event(f.create(alice, RoomVersionId::V11))
                .add_state_event(
                    f.power_levels()
                        .set_users(std::mem::take(&mut levels))
                        .sender(alice),
                ),
        )
        .await;

    let alice_member = f
        .event(RoomMemberEventContent::new(MembershipState::Join))
        .sender(alice)
        .state_key(alice)
        .into_raw();
    let bob_member = f
        .event(RoomMemberEventContent::new(MembershipState::Join))
        .sender(bob)
        .state_key(bob)
        .into_raw();
    server
        .mock_get_members()
        .ok(vec![alice_member, bob_member])
        .mount()
        .await;

    let members = load(&room, super::Shown::Joined).await.unwrap();

    assert_eq!(members.len(), 2);
    let bob_info = members
        .iter()
        .find(|m| m.user_id == bob)
        .expect("bob is present");
    assert_eq!(bob_info.power_level, 100);
    let alice_info = members
        .iter()
        .find(|m| m.user_id == alice)
        .expect("alice is present");
    assert!(alice_info.power_level < 100);
}

#[async_test]
async fn test_member_info_returns_member_power() {
    let room_id = room_id!("!room:localhost");
    let alice = user_id!("@alice:localhost");
    let bob = user_id!("@bob:localhost");

    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room = server.sync_joined_room(&client, room_id).await;

    let f = EventFactory::new().room(room_id);
    let mut levels = BTreeMap::from([(bob.to_owned(), int!(100))]);
    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_state_event(f.create(alice, RoomVersionId::V11))
                .add_state_event(
                    f.power_levels()
                        .set_users(std::mem::take(&mut levels))
                        .sender(alice),
                ),
        )
        .await;

    let bob_member = f
        .event(RoomMemberEventContent::new(MembershipState::Join))
        .sender(bob)
        .state_key(bob)
        .into_raw();
    server.mock_get_members().ok(vec![bob_member]).mount().await;

    let info = member_info(&room, &bob.to_owned())
        .await
        .expect("bob is a known member");
    assert_eq!(info.user_id, bob);
    assert_eq!(info.power_level, 100);
    assert!(!info.muted);
    assert_eq!(info.default_level, 0);
}

#[async_test]
async fn test_member_below_talk_is_muted() {
    let room_id = room_id!("!room:localhost");
    let alice = user_id!("@alice:localhost");
    let bob = user_id!("@bob:localhost");

    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room = server.sync_joined_room(&client, room_id).await;

    let f = EventFactory::new().room(room_id);
    let mut levels = BTreeMap::from([(bob.to_owned(), int!(-1))]);
    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_state_event(f.create(alice, RoomVersionId::V11))
                .add_state_event(
                    f.power_levels()
                        .set_users(std::mem::take(&mut levels))
                        .sender(alice),
                ),
        )
        .await;
    let bob_member = f
        .event(RoomMemberEventContent::new(MembershipState::Join))
        .sender(bob)
        .state_key(bob)
        .into_raw();
    server.mock_get_members().ok(vec![bob_member]).mount().await;

    let info = member_info(&room, &bob.to_owned())
        .await
        .expect("bob is a known member");
    assert_eq!(info.power_level, -1);
    assert!(info.muted);
}
