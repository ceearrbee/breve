use matrix_sdk::ruma::{room_id, user_id, OwnedRoomId};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_test::{async_test, JoinedRoomBuilder};
use serde_json::json;
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, ResponseTemplate};

use super::*;

#[test]
fn server_rule_matches_port_homeserver() {
    let user = user_id!("@spam:spam.example:8448");
    assert_eq!(server_of(user), "spam.example:8448");
    let rule = json!({
        "type": "m.policy.rule.server",
        "state_key": "s",
        "content": { "entity": "spam.example", "recommendation": "m.ban" }
    });
    assert_eq!(
        hits_of("List", &[rule], user.as_str(), server_of(user)).len(),
        1
    );
}

#[async_test]
async fn test_store_path_sends_no_request() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let me = client.user_id().expect("signed in").to_owned();
    let f = EventFactory::new().sender(&me);
    let rule = json!({
        "type": "m.policy.rule.user",
        "state_key": "rule:glob",
        "sender": me,
        "event_id": "$rule",
        "origin_server_ts": 1,
        "content": { "entity": "@*:spam.example", "recommendation": "m.ban" }
    });
    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id!("!quiet:localhost"))
                .add_state_event(f.member(&me).banned(&spammer().user_id))
                .add_state_event(
                    matrix_sdk::ruma::serde::Raw::new(&rule)
                        .expect("json")
                        .cast_unchecked(),
                ),
        )
        .await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(server.server())
        .await;
    let scan = snapshot(&client, &[]).await;
    let first = stored_risk(&client, &spammer(), &scan).await;
    let other = Inviter {
        user_id: user_id!("@other:spam.example").to_owned(),
        display_name: None,
        has_avatar_url: false,
    };
    let second = stored_risk(&client, &other, &scan).await;
    assert!(first.risk.folds());
    assert_eq!(second.risk.hits.len(), 1, "glob names second inviter");
}

#[test]
fn shared_rooms_reach_checks_late() {
    let stored = Stored {
        names: NameFacts {
            inviter: Account {
                user_id: "@xk7qz9pw2m:example.org".to_owned(),
                display_name: None,
            },
            ..NameFacts::default()
        },
        ..Stored::default()
    };
    assert!(stored.risk_with(None).looks.is_empty());
    assert_eq!(
        stored.risk_with(Some(0)).looks,
        [crate::domain::invite_risk::Look::Throwaway]
    );
}

fn spammer() -> Inviter {
    Inviter {
        user_id: user_id!("@spammer:spam.example").to_owned(),
        display_name: None,
        has_avatar_url: true,
    }
}

fn member_read() -> wiremock::MockBuilder {
    Mock::given(method("GET")).and(path_regex(
        r"/rooms/[^/]+/state/m\.room\.member/@spammer:spam\.example$",
    ))
}

#[test]
fn only_member_ban_is_ban() {
    let content = |value: serde_json::Value| value.as_object().cloned();
    assert_eq!(ban_of(None), None);
    let joined = content(json!({ "membership": "join" }));
    assert_eq!(ban_of(joined.as_ref()), None);
    let banned = content(json!({ "membership": "ban", "reason": "  spam\nlinks " }));
    assert_eq!(
        ban_of(banned.as_ref()),
        Some(BanFound {
            reason: Some("spam links".to_owned())
        })
    );
    let bare = content(json!({ "membership": "ban" }));
    assert_eq!(ban_of(bare.as_ref()), Some(BanFound { reason: None }));
}

#[async_test]
async fn test_stored_ban_needs_no_request() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let me = client.user_id().expect("signed in").to_owned();
    let f = EventFactory::new().sender(&me);
    let id = room_id!("!club:localhost");
    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(id).add_state_event(
                f.member(&me)
                    .banned(&spammer().user_id)
                    .reason("spam links"),
            ),
        )
        .await;
    member_read()
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(server.server())
        .await;

    let stored = stored_risk(&client, &spammer(), &snapshot(&client, &[]).await).await;
    assert_eq!(stored.risk.bans.len(), 1);
    assert_eq!(stored.risk.bans[0].room_id, id.as_str());
    assert_eq!(stored.risk.bans[0].reason.as_deref(), Some("spam links"));
    assert!(stored.risk.folds());
}

#[async_test]
async fn test_stored_glob_rule_matches() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let me = client.user_id().expect("signed in").to_owned();
    let id = room_id!("!list:localhost");
    let rule = json!({
        "type": "m.policy.rule.user",
        "state_key": "rule:glob",
        "sender": me,
        "event_id": "$rule",
        "origin_server_ts": 1,
        "content": { "entity": "@*:spam.example", "recommendation": "m.ban", "reason": "spam" }
    });
    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(id).add_state_event(
                matrix_sdk::ruma::serde::Raw::new(&rule)
                    .expect("json")
                    .cast_unchecked(),
            ),
        )
        .await;

    let stored = stored_risk(&client, &spammer(), &snapshot(&client, &[]).await).await;
    assert_eq!(stored.risk.hits.len(), 1);
    assert_eq!(
        stored.risk.hits[0].kind,
        crate::domain::invite_risk::RuleMatch::Glob
    );
    let lists: Vec<OwnedRoomId> = vec![id.to_owned()];
    assert_eq!(stored.lists, lists);
}

#[async_test]
async fn test_configured_list_found_in_store() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let id = room_id!("!configured:localhost");
    server.sync_joined_room(&client, id).await;
    let lists = [
        " !configured:localhost ".to_owned(),
        "#unknown:example.org".to_owned(),
    ];
    let stored = stored_risk(&client, &spammer(), &snapshot(&client, &lists).await).await;
    assert_eq!(stored.lists, vec![id.to_owned()]);
}

#[async_test]
async fn test_invite_open_finds_state_ban() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server
        .sync_joined_room(&client, room_id!("!garden:localhost"))
        .await;
    member_read()
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "membership": "ban", "reason": "spam" })),
        )
        .expect(1)
        .mount(server.server())
        .await;

    let asked = asked_risk(&client, &spammer(), &Stored::default()).await;
    assert_eq!(asked.risk.bans.len(), 1);
    assert_eq!(asked.risk.bans[0].reason.as_deref(), Some("spam"));
    assert_eq!(asked.unanswered, 0);
}

#[async_test]
async fn test_404_no_ban_403_unanswered() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server
        .sync_joined_room(&client, room_id!("!a:localhost"))
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"/rooms/!a:localhost/state/m\.room\.member/"))
        .respond_with(
            ResponseTemplate::new(404)
                .set_body_json(json!({ "errcode": "M_NOT_FOUND", "error": "no" })),
        )
        .mount(server.server())
        .await;
    let asked = asked_risk(&client, &spammer(), &Stored::default()).await;
    assert!(asked.risk.bans.is_empty());
    assert_eq!(asked.unanswered, 0);

    server
        .sync_joined_room(&client, room_id!("!b:localhost"))
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"/rooms/!b:localhost/state/m\.room\.member/"))
        .respond_with(
            ResponseTemplate::new(403)
                .set_body_json(json!({ "errcode": "M_FORBIDDEN", "error": "no" })),
        )
        .mount(server.server())
        .await;
    let asked = asked_risk(&client, &spammer(), &Stored::default()).await;
    assert!(asked.risk.bans.is_empty());
    assert_eq!(asked.unanswered, 1);
}

#[async_test]
async fn test_invite_open_asks_bounded_rooms() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    for n in 0..25 {
        let id = matrix_sdk::ruma::RoomId::parse(format!("!r{n}:localhost")).expect("an ID");
        server.sync_joined_room(&client, &id).await;
    }
    Mock::given(method("GET"))
        .and(path_regex(r"/rooms/!r0:localhost/state/"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .with_priority(1)
        .mount(server.server())
        .await;
    member_read()
        .respond_with(
            ResponseTemplate::new(404)
                .set_body_json(json!({ "errcode": "M_NOT_FOUND", "error": "no" })),
        )
        .expect(ASKED_ROOMS_MAX as u64)
        .mount(server.server())
        .await;
    let stored = Stored {
        risk: Risk {
            bans: vec![Ban {
                room_id: "!r0:localhost".to_owned(),
                room: "r0".to_owned(),
                reason: None,
            }],
            ..Risk::default()
        },
        ..Stored::default()
    };
    // The store answered one room, and the bound asks 20 of the 24 others.
    let _ = asked_risk(&client, &spammer(), &stored).await;
}

#[async_test]
async fn test_opening_invite_reads_list_rules() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let id = room_id!("!list:localhost");
    server.sync_joined_room(&client, id).await;
    member_read()
        .respond_with(
            ResponseTemplate::new(404)
                .set_body_json(json!({ "errcode": "M_NOT_FOUND", "error": "no" })),
        )
        .mount(server.server())
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"/rooms/!list:localhost/state$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{
            "type": "m.policy.rule.server",
            "state_key": "rule:server",
            "sender": "@mod:localhost",
            "event_id": "$s",
            "origin_server_ts": 1,
            "room_id": id,
            "content": { "entity": "spam.example", "recommendation": "m.ban" }
        }])))
        .expect(1)
        .mount(server.server())
        .await;
    let stored = Stored {
        lists: vec![id.to_owned()],
        ..Stored::default()
    };
    let asked = asked_risk(&client, &spammer(), &stored).await;
    assert_eq!(asked.risk.hits.len(), 1);
    assert_eq!(
        asked.risk.hits[0].kind,
        crate::domain::invite_risk::RuleMatch::Server
    );
}

#[test]
fn snapshot_names_banned_room() {
    let snapshot = Snapshot {
        banned: Vec::new(),
        lists: vec![(
            OwnedRoomId::try_from("!list:example.org").expect("an ID"),
            "Community bans".to_owned(),
            vec![
                json!({"type": "m.policy.rule.room", "state_key": "a", "content": {"entity": "#scam:bad.org", "recommendation": "m.ban", "reason": "scam"}}),
                json!({"type": "m.policy.rule.user", "state_key": "b", "content": {"entity": "!r:example.org", "recommendation": "m.ban"}}),
            ],
        )],
    };
    let hits = snapshot.room_hits("!r:example.org", &["#scam:bad.org".to_owned()]);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].list, "Community bans");
    assert_eq!(hits[0].reason.as_deref(), Some("scam"));
    assert!(snapshot.room_hits("!r:example.org", &[]).is_empty());
}
