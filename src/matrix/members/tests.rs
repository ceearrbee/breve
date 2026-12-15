#[test]
fn only_membership_change_gives_time() {
    use matrix_sdk::ruma::events::room::member::MembershipState as M;
    assert!(super::membership_changed(None, &M::Join));
    assert!(super::membership_changed(Some(&M::Invite), &M::Join));
    assert!(!super::membership_changed(Some(&M::Join), &M::Join));
}

#[test]
fn own_edit_preserves_unknown_keys() {
    let raw = serde_json::json!({
        "membership": "join", "displayname": "Old", "org.example.x": 1
    });
    let edited = serde_json::json!({"membership": "join", "avatar_url": "mxc://h/a"});
    let (serde_json::Value::Object(raw), serde_json::Value::Object(edited)) = (raw, edited) else {
        unreachable!("objects")
    };
    let out = super::with_member_fields(raw, edited);
    assert_eq!(out["org.example.x"], 1);
    assert_eq!(out["avatar_url"], "mxc://h/a");
    assert!(!out.contains_key("displayname"), "the edit cleared it");
}
#[matrix_sdk_test::async_test]
async fn test_synced_join_reaches_member_watcher() {
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::JoinedRoomBuilder;

    let room_id = matrix_sdk::ruma::room_id!("!room:localhost");
    let carol = user_id!("@carol:localhost");
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room = server.sync_joined_room(&client, room_id).await;
    let (guard, mut changes) = watch_member_events(&room);
    assert!(changes.try_recv().is_err(), "nothing changed yet");

    let f = EventFactory::new().room(room_id);
    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id).add_timeline_event(
                f.member(carol)
                    .membership(MembershipState::Join)
                    .display_name("Carol"),
            ),
        )
        .await;
    assert!(changes.try_recv().is_ok(), "join reached watcher");
    let member = room
        .get_member_no_sync(carol)
        .await
        .expect("store")
        .expect("member");
    assert_eq!(member.display_name(), Some("Carol"));

    while changes.try_recv().is_ok() {}
    let levels = serde_json::from_value::<RoomPowerLevelsEventContent>(
        serde_json::json!({"users": {"@carol:localhost": -1}}),
    )
    .expect("power levels");
    let muted = f.event(levels).sender(carol).state_key("");
    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id).add_timeline_event(muted),
        )
        .await;
    assert!(changes.try_recv().is_ok(), "mute reached watcher");

    drop(guard);
    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_timeline_event(f.member(carol).membership(MembershipState::Leave)),
        )
        .await;
    assert!(changes.try_recv().is_err(), "dropped guard stops watcher");
}

use super::*;

use matrix_sdk::ruma::events::room::power_levels::{
    RoomPowerLevels, RoomPowerLevelsEventContent, RoomPowerLevelsSource,
};
use matrix_sdk::ruma::room_version_rules::AuthorizationRules;
use matrix_sdk::ruma::{int, user_id};

fn levels(content: RoomPowerLevelsEventContent) -> RoomPowerLevels {
    RoomPowerLevels::new(
        RoomPowerLevelsSource::Original(content),
        &AuthorizationRules::V11,
        Vec::new(),
    )
}

fn can(caps: &[Capability], label: &str) -> bool {
    caps.iter()
        .find(|c| c.label == label)
        .expect("known cap")
        .can
}

#[test]
fn default_member_talks_no_moderation() {
    let alice = user_id!("@alice:localhost");
    // Spec defaults: send/react/invite at 0, moderation and state at 50.
    let caps = capabilities_for(
        &levels(RoomPowerLevelsEventContent::new(&AuthorizationRules::V11)),
        alice,
    );
    assert!(can(&caps, "Send messages"));
    assert!(can(&caps, "Send reactions"));
    assert!(can(&caps, "Invite people"));
    assert!(!can(&caps, "Ban members"));
    assert!(!can(&caps, "Remove members"));
    assert!(!can(&caps, "Change permissions"));
    assert!(!can(&caps, "Change the topic"));
}

#[test]
fn admin_can_do_everything() {
    let alice = user_id!("@alice:localhost");
    let mut content = RoomPowerLevelsEventContent::new(&AuthorizationRules::V11);
    content.users.insert(alice.to_owned(), int!(100));
    let caps = capabilities_for(&levels(content), alice);
    assert!(caps.iter().all(|c| c.can), "admin can do all");
}
