use matrix_sdk::ruma::push::Ruleset;
use matrix_sdk::ruma::{owned_user_id, room_id};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::async_test;
use serde_json::json;
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, ResponseTemplate};

use super::*;
use crate::matrix::room_settings::{room_notif_mode, set_room_notif};

#[test]
fn changed_keywords_trimmed_sorted_unique() {
    let held = vec!["deploy".to_owned()];
    assert_eq!(
        changed(held.clone(), Some("  build "), None),
        ["build", "deploy"]
    );
    assert_eq!(changed(held.clone(), Some("deploy"), None), ["deploy"]);
    assert_eq!(changed(held.clone(), Some("   "), None), ["deploy"]);
    assert!(changed(held.clone(), None, Some("deploy")).is_empty());
    assert_eq!(changed(held, None, Some("other")), ["deploy"]);
}

#[test]
fn other_room_foreign_rules_excluded() {
    let mut ruleset = Ruleset::server_default(&owned_user_id!("@me:localhost"));
    let here = room_id!("!here:localhost");
    let there = room_id!("!there:localhost");
    let rule = |id: &str, room: &RoomId, word: &str| {
        matrix_sdk::ruma::push::ConditionalPushRule::from(
            matrix_sdk::ruma::push::ConditionalPushRuleInit {
                actions: actions(NotifMode::All),
                default: false,
                enabled: true,
                rule_id: id.to_owned(),
                conditions: conditions(room, word),
            },
        )
    };
    ruleset
        .override_
        .insert(rule(&format!("{}a", prefix()), here, "deploy"));
    ruleset
        .override_
        .insert(rule(&format!("{}b", prefix()), there, "build"));
    ruleset
        .override_
        .insert(rule("someone.elses", here, "lunch"));
    assert_eq!(of_room(&ruleset, here), ["deploy"]);
    assert!(
        crate::matrix::server_rules::rules_of(&ruleset)
            .iter()
            .all(|shown| !shown.id.starts_with(&prefix())),
        "room keywords hidden"
    );
}

async fn rule_writes_succeed(server: &MatrixMockServer) {
    for verb in ["PUT", "DELETE"] {
        Mock::given(method(verb))
            .and(path_regex(r"^/_matrix/client/v3/pushrules/global/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .mount(server.server())
            .await;
    }
}

async fn joined() -> (MatrixMockServer, Room) {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    // The settings of a signed-in session are kept. Each call builds on the write before.
    crate::matrix::set_session_active(true);
    rule_writes_succeed(&server).await;
    let room = server
        .sync_joined_room(&client, room_id!("!kw:localhost"))
        .await;
    (server, room)
}

async fn notifying(room: &Room) -> Vec<bool> {
    let settings = crate::matrix::notification_rules::settings(&room.client()).await;
    let ruleset = settings.ruleset().await;
    ruleset
        .override_
        .iter()
        .filter(|rule| rule.enabled && rule.rule_id.starts_with(&prefix()))
        .map(|rule| rule.actions.iter().any(Action::should_notify))
        .collect()
}

#[async_test]
async fn test_keyword_leaves_room_mode_alone() {
    let (_server, room) = joined().await;
    for mode in [
        NotifMode::Default,
        NotifMode::All,
        NotifMode::Mentions,
        NotifMode::Mute,
    ] {
        set_room_notif(&room, mode).await.expect("the mode");
        change_room_keyword(&room, Some("deploy"), None)
            .await
            .expect("the keyword");
        assert_eq!(room_notif_mode(&room).await, mode);
        change_room_keyword(&room, None, Some("deploy"))
            .await
            .expect("the removal");
    }
}

#[async_test]
async fn test_keywords_survive_each_mode_change() {
    let (_server, room) = joined().await;
    change_room_keyword(&room, Some("deploy"), None)
        .await
        .expect("the keyword");
    change_room_keyword(&room, Some("build"), None)
        .await
        .expect("the keyword");
    for mode in [
        NotifMode::All,
        NotifMode::Mentions,
        NotifMode::Mute,
        NotifMode::Default,
    ] {
        set_room_notif(&room, mode).await.expect("the mode");
        assert_eq!(room_keywords(&room).await, ["build", "deploy"], "{mode:?}");
        assert_eq!(room_notif_mode(&room).await, mode);
    }
}

#[async_test]
async fn test_mute_silences_keywords_until_unmuted() {
    let (_server, room) = joined().await;
    change_room_keyword(&room, Some("deploy"), None)
        .await
        .expect("the keyword");
    set_room_notif(&room, NotifMode::Mute).await.expect("mute");
    assert_eq!(notifying(&room).await, [false]);
    change_room_keyword(&room, Some("build"), None)
        .await
        .expect("a keyword while muted");
    assert_eq!(notifying(&room).await, [false, false]);
    assert_eq!(room_notif_mode(&room).await, NotifMode::Mute);
    set_room_notif(&room, NotifMode::Mentions)
        .await
        .expect("unmute");
    assert_eq!(notifying(&room).await, [true, true]);
}

// A removal turns one rule off. A failed second request can't unmute the room.
#[async_test]
async fn test_keyword_removal_leaves_mute_mode() {
    let (server, room) = joined().await;
    set_room_notif(&room, NotifMode::Mute).await.expect("mute");
    change_room_keyword(&room, Some("deploy"), None)
        .await
        .expect("the keyword");
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .with_priority(1)
        .expect(0)
        .mount(server.server())
        .await;
    let after = change_room_keyword(&room, None, Some("deploy"))
        .await
        .expect("the removal");
    assert!(after.is_empty());
    assert!(room_keywords(&room).await.is_empty());
    assert_eq!(room_notif_mode(&room).await, NotifMode::Mute);
}

#[async_test]
async fn test_same_mode_again_deletes_nothing() {
    let (server, room) = joined().await;
    set_room_notif(&room, NotifMode::Mentions)
        .await
        .expect("the mode");
    change_room_keyword(&room, Some("deploy"), None)
        .await
        .expect("the keyword");
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .with_priority(1)
        .expect(0)
        .mount(server.server())
        .await;
    set_room_notif(&room, NotifMode::Mentions)
        .await
        .expect("the same mode");
    assert_eq!(notifying(&room).await, [true], "one rule, written once");
}

// Default with keywords has no SDK rule of its own. Choosing it again keeps them.
#[async_test]
async fn test_default_again_deletes_nothing() {
    let (server, room) = joined().await;
    change_room_keyword(&room, Some("deploy"), None)
        .await
        .expect("the keyword");
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .with_priority(1)
        .expect(0)
        .mount(server.server())
        .await;
    set_room_notif(&room, NotifMode::Default)
        .await
        .expect("the same mode");
    assert_eq!(notifying(&room).await, [true]);
}

#[async_test]
async fn test_removal_takes_only_its_keyword() {
    let (_server, room) = joined().await;
    set_room_notif(&room, NotifMode::Mentions)
        .await
        .expect("the mode");
    for word in ["deploy", "build"] {
        change_room_keyword(&room, Some(word), None)
            .await
            .expect("the keyword");
    }
    let after = change_room_keyword(&room, None, Some("deploy"))
        .await
        .expect("the removal");
    assert_eq!(after, ["build"]);
    assert_eq!(room_notif_mode(&room).await, NotifMode::Mentions);
}

#[async_test]
async fn test_refused_write_is_error() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    crate::matrix::set_session_active(true);
    Mock::given(method("PUT"))
        .and(path_regex(r"^/_matrix/client/v3/pushrules/global/"))
        .respond_with(
            ResponseTemplate::new(403)
                .set_body_json(json!({"errcode": "M_FORBIDDEN", "error": "No"})),
        )
        .mount(server.server())
        .await;
    let room = server
        .sync_joined_room(&client, room_id!("!kw:localhost"))
        .await;
    assert!(change_room_keyword(&room, Some("deploy"), None)
        .await
        .is_err());
}

#[async_test]
async fn test_keyword_add_writes_one_rule() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    crate::matrix::set_session_active(true);
    Mock::given(method("PUT"))
        .and(path_regex(
            r"^/_matrix/client/v3/pushrules/global/override/",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(server.server())
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(0)
        .mount(server.server())
        .await;
    let room = server
        .sync_joined_room(&client, room_id!("!kw:localhost"))
        .await;
    let after = change_room_keyword(&room, Some("deploy"), None)
        .await
        .expect("the keyword");
    assert_eq!(after, ["deploy"]);
}

#[async_test]
async fn test_mode_keyword_concurrent_both_apply() {
    let (_server, room) = joined().await;
    change_room_keyword(&room, Some("deploy"), None)
        .await
        .expect("the keyword");
    let (mode, word) = tokio::join!(
        set_room_notif(&room, NotifMode::Mentions),
        change_room_keyword(&room, Some("build"), None),
    );
    mode.expect("the mode");
    word.expect("the keyword");
    assert_eq!(room_notif_mode(&room).await, NotifMode::Mentions);
    assert_eq!(room_keywords(&room).await, ["build", "deploy"]);
}
