use std::sync::{Arc, Mutex};

use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevelsEventContent;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::{int, room_id, user_id, OwnedUserId, RoomVersionId};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk::Room;
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_test::{async_test, JoinedRoomBuilder};
use serde_json::{json, Value};
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, Request, ResponseTemplate};

use super::guard::{Refusal, Risk};
use super::{commit, prepare, Change, PowerError, UserLevel};

const ME: &str = "@example:localhost";

async fn room_with(
    server: &MatrixMockServer,
    version: RoomVersionId,
    creator: &str,
    stale: Option<Value>,
) -> Room {
    let client = server.client_builder().build().await;
    let id = room_id!("!power:localhost");
    let room = server.sync_joined_room(&client, id).await;
    let f = EventFactory::new().room(id);
    let creator = OwnedUserId::try_from(creator).expect("a user id");
    let mut builder = JoinedRoomBuilder::new(id).add_state_event(f.create(&creator, version));
    if let Some(stale) = stale {
        let content: RoomPowerLevelsEventContent =
            serde_json::from_value(stale).expect("a power levels content");
        builder = builder.add_state_event(f.event(content).sender(&creator).state_key(""));
    }
    server.sync_room(&client, builder).await;
    room
}

async fn serves(server: &MatrixMockServer, content: Value) {
    Mock::given(method("GET"))
        .and(path_regex(r"/state/m\.room\.power_levels/?$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(content))
        .mount(server.server())
        .await;
}

async fn record_writes(server: &MatrixMockServer) -> Arc<Mutex<Vec<Value>>> {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let seen = sent.clone();
    server
        .mock_room_send_state()
        .for_type(StateEventType::RoomPowerLevels)
        .respond_with(move |request: &Request| {
            seen.lock()
                .expect("the lock")
                .push(serde_json::from_slice::<Value>(&request.body).expect("a JSON body"));
            ResponseTemplate::new(200).set_body_json(json!({"event_id": "$sent"}))
        })
        .mount()
        .await;
    sent
}

fn give(user: &str, level: UserLevel) -> Change {
    Change::Person {
        user_id: OwnedUserId::try_from(user).expect("a user id"),
        to: level,
    }
}

#[async_test]
async fn test_unknown_key_survives_commit() {
    let server = MatrixMockServer::new().await;
    let room = room_with(&server, RoomVersionId::V11, ME, None).await;
    serves(&server, json!({"users": {ME: 100}, "org.example.keep": 7})).await;
    let sent = record_writes(&server).await;

    commit(
        &room,
        &give("@bob:localhost", UserLevel::Exact(50)),
        &[],
        None,
    )
    .await
    .expect("the change goes out");

    let sent = sent.lock().expect("the lock");
    assert_eq!(
        sent.as_slice(),
        [json!({
            "users": {ME: 100, "@bob:localhost": 50},
            "org.example.keep": 7
        })]
    );
}

#[async_test]
async fn test_homeserver_event_beats_store() {
    let server = MatrixMockServer::new().await;
    let stale = json!({"users": {ME: 100, "@bob:localhost": 100}});
    let room = room_with(&server, RoomVersionId::V11, ME, Some(stale)).await;
    serves(&server, json!({"users": {ME: 100, "@carol:localhost": 50}})).await;
    let sent = record_writes(&server).await;

    commit(
        &room,
        &give("@mod:localhost", UserLevel::Exact(50)),
        &[],
        None,
    )
    .await
    .expect("the change goes out");

    let sent = sent.lock().expect("the lock");
    assert_eq!(
        sent[0]["users"],
        json!({ME: 100, "@carol:localhost": 50, "@mod:localhost": 50})
    );
}

#[async_test]
async fn test_missing_event_preserves_creator() {
    let server = MatrixMockServer::new().await;
    let room = room_with(&server, RoomVersionId::V11, ME, None).await;
    Mock::given(method("GET"))
        .and(path_regex(r"/state/m\.room\.power_levels/?$"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "errcode": "M_NOT_FOUND",
            "error": "Event not found."
        })))
        .mount(server.server())
        .await;
    let sent = record_writes(&server).await;

    commit(
        &room,
        &give("@bob:localhost", UserLevel::Exact(50)),
        &[],
        None,
    )
    .await
    .expect("the change goes out");

    let sent = sent.lock().expect("the lock");
    assert_eq!(sent[0]["users"], json!({ME: 100, "@bob:localhost": 50}));
}

#[async_test]
async fn test_v12_creator_removed_from_map() {
    let server = MatrixMockServer::new().await;
    let room = room_with(&server, RoomVersionId::V12, ME, None).await;
    serves(&server, json!({"users": {ME: 100}})).await;
    let sent = record_writes(&server).await;

    commit(
        &room,
        &give("@bob:localhost", UserLevel::Exact(50)),
        &[],
        None,
    )
    .await
    .expect("the change goes out");

    let sent = sent.lock().expect("the lock");
    assert_eq!(sent[0]["users"], json!({"@bob:localhost": 50}));
}

#[async_test]
async fn test_refused_change_sends_nothing() {
    let server = MatrixMockServer::new().await;
    let room = room_with(&server, RoomVersionId::V11, "@alice:localhost", None).await;
    serves(&server, json!({"users": {ME: 50, "@bob:localhost": 50}})).await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::RoomPowerLevels)
        .ok(matrix_sdk::ruma::owned_event_id!("$never"))
        .never()
        .mount()
        .await;

    let refused = prepare(&room, &give("@bob:localhost", UserLevel::Default), None).await;
    assert!(matches!(
        refused,
        Err(PowerError::Refused(Refusal::NotBelowYou))
    ));
    let refused = commit(
        &room,
        &give("@bob:localhost", UserLevel::Default),
        &[],
        None,
    )
    .await;
    assert!(matches!(
        refused,
        Err(PowerError::Refused(Refusal::NotBelowYou))
    ));
}

async fn bob_membership(server: &MatrixMockServer, status: u16, body: Value) {
    Mock::given(method("GET"))
        .and(path_regex(r"/state/m\.room\.member/.*bob"))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(server.server())
        .await;
}

async fn demote_myself(status: u16, body: Value) -> Result<Vec<Risk>, PowerError> {
    let server = MatrixMockServer::new().await;
    let room = room_with(&server, RoomVersionId::V11, "@alice:localhost", None).await;
    serves(&server, json!({"users": {ME: 100, "@bob:localhost": 100}})).await;
    bob_membership(&server, status, body).await;
    prepare(&room, &give(ME, UserLevel::Exact(0)), None)
        .await
        .map(|prepared| prepared.risks)
}

#[async_test]
async fn test_demotion_asks_other_admin_joined() {
    let risks = demote_myself(200, json!({"membership": "join"}))
        .await
        .expect("risks, not a refusal");
    assert_eq!(
        risks,
        [Risk::LowersYou { from: 100, to: 0 }, Risk::LosesControl]
    );
}

#[async_test]
async fn test_demotion_refused_other_admin_left() {
    let refused = demote_myself(
        404,
        json!({"errcode": "M_NOT_FOUND", "error": "Event not found."}),
    )
    .await;
    assert!(matches!(
        refused,
        Err(PowerError::Refused(Refusal::LeavesNobody))
    ));
    let left = demote_myself(200, json!({"membership": "leave"})).await;
    assert!(matches!(
        left,
        Err(PowerError::Refused(Refusal::LeavesNobody))
    ));
}

#[async_test]
async fn test_demotion_refused_when_nobody_checkable() {
    let refused = demote_myself(500, json!({"errcode": "M_UNKNOWN", "error": "boom"})).await;
    assert!(matches!(
        refused,
        Err(PowerError::Refused(Refusal::CannotCheck))
    ));
}

#[async_test]
async fn test_unconfirmed_risk_stops_commit() {
    let server = MatrixMockServer::new().await;
    let room = room_with(&server, RoomVersionId::V11, ME, None).await;
    serves(&server, json!({"users": {ME: 100}})).await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::RoomPowerLevels)
        .ok(matrix_sdk::ruma::owned_event_id!("$never"))
        .never()
        .mount()
        .await;

    let change = give("@bob:localhost", UserLevel::Exact(100));
    let prepared = prepare(&room, &change, None).await.expect("a risk");
    assert_eq!(prepared.risks, [Risk::MatchesYou]);
    assert!(matches!(
        commit(&room, &change, &[], None).await,
        Err(PowerError::NewRisks(risks)) if risks == [Risk::MatchesYou]
    ));
}

#[async_test]
async fn test_confirmed_risk_goes_out() {
    let server = MatrixMockServer::new().await;
    let room = room_with(&server, RoomVersionId::V11, ME, None).await;
    serves(&server, json!({"users": {ME: 100}})).await;
    let sent = record_writes(&server).await;

    let change = give("@bob:localhost", UserLevel::Exact(100));
    let committed = commit(&room, &change, &[Risk::MatchesYou], None)
        .await
        .expect("the change goes out");
    assert_eq!(
        committed.after.users.get(user_id!("@bob:localhost")),
        Some(&int!(100))
    );
    assert_eq!(sent.lock().expect("the lock").len(), 1);
}

#[async_test]
async fn test_mute_writes_below_talk_level() {
    let server = MatrixMockServer::new().await;
    let room = room_with(&server, RoomVersionId::V11, ME, None).await;
    serves(
        &server,
        json!({"users": {ME: 100}, "events": {"m.reaction": -5}}),
    )
    .await;
    let sent = record_writes(&server).await;

    commit(&room, &give("@bob:localhost", UserLevel::Mute), &[], None)
        .await
        .expect("the mute goes out");
    commit(&room, &give("@bob:localhost", UserLevel::Unmute), &[], None)
        .await
        .expect("the unmute goes out");

    let sent = sent.lock().expect("the lock");
    assert_eq!(sent[0]["users"]["@bob:localhost"], json!(-6));
    assert_eq!(sent[1]["users"], json!({ME: 100}));
}

#[async_test]
async fn test_oversized_event_is_error() {
    let server = MatrixMockServer::new().await;
    let room = room_with(&server, RoomVersionId::V11, ME, None).await;
    serves(&server, json!({"users": {ME: 100}})).await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::RoomPowerLevels)
        .error_too_large()
        .mount()
        .await;

    let failed = commit(
        &room,
        &give("@bob:localhost", UserLevel::Exact(50)),
        &[],
        None,
    )
    .await;
    assert!(matches!(
        failed,
        Err(PowerError::Sdk(_) | PowerError::Http(_))
    ));
}

// Returns the outcome and the number of writes sent.
async fn a_failed_read(status: u16, body: Value) -> (Result<(), PowerError>, usize) {
    let server = MatrixMockServer::new().await;
    let stale = json!({"users": {ME: 100, "@mod:localhost": 50}});
    let room = room_with(&server, RoomVersionId::V11, ME, Some(stale)).await;
    Mock::given(method("GET"))
        .and(path_regex(r"/state/m\.room\.power_levels/?$"))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(server.server())
        .await;
    let sent = record_writes(&server).await;
    let result = commit(
        &room,
        &give("@bob:localhost", UserLevel::Exact(10)),
        &[],
        None,
    )
    .await
    .map(|_| ());
    let count = sent.lock().expect("the lock").len();
    (result, count)
}

#[async_test]
async fn test_failed_read_writes_nothing() {
    for (status, kind) in [(500, "M_UNKNOWN"), (403, "M_FORBIDDEN")] {
        let (result, sent) = a_failed_read(status, json!({"errcode": kind, "error": "no"})).await;
        assert!(
            matches!(result, Err(PowerError::Http(_))),
            "{status}: {result:?}"
        );
        assert_eq!(sent, 0, "{status} must not fall back to the defaults");
    }
}

#[async_test]
async fn test_non_object_read_writes_nothing() {
    let (result, sent) = a_failed_read(200, json!([])).await;
    assert!(matches!(result, Err(PowerError::Json(_))), "{result:?}");
    assert_eq!(sent, 0);
}

#[async_test]
async fn test_refused_write_is_error() {
    let server = MatrixMockServer::new().await;
    let room = room_with(&server, RoomVersionId::V11, ME, None).await;
    serves(&server, json!({"users": {ME: 100}})).await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::RoomPowerLevels)
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "errcode": "M_FORBIDDEN",
            "error": "You don't have permission."
        })))
        .mount()
        .await;

    let refused = commit(
        &room,
        &give("@bob:localhost", UserLevel::Exact(10)),
        &[],
        None,
    )
    .await;
    assert!(matches!(
        refused,
        Err(PowerError::Sdk(_) | PowerError::Http(_))
    ));
}

#[async_test]
async fn test_homeserver_moves_before_commit() {
    let server = MatrixMockServer::new().await;
    let room = room_with(&server, RoomVersionId::V11, ME, None).await;
    Mock::given(method("GET"))
        .and(path_regex(r"/state/m\.room\.power_levels/?$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"users": {ME: 100}})))
        .up_to_n_times(1)
        .mount(server.server())
        .await;
    serves(&server, json!({"users": {ME: 100, "@bob:localhost": 100}})).await;
    let sent = record_writes(&server).await;

    let change = give("@bob:localhost", UserLevel::Exact(10));
    let prepared = prepare(&room, &change, None).await.expect("no refusal");
    assert!(prepared.risks.is_empty());
    assert!(matches!(
        commit(&room, &change, &[], None).await,
        Err(PowerError::Refused(Refusal::NotBelowYou))
    ));
    assert!(sent.lock().expect("the lock").is_empty());
}

fn mute_all(users: &[&str], to: UserLevel) -> Change {
    Change::People {
        user_ids: users
            .iter()
            .map(|user| OwnedUserId::try_from(*user).expect("a user id"))
            .collect(),
        to,
    }
}

#[async_test]
async fn test_group_mute_is_one_write() {
    let server = MatrixMockServer::new().await;
    let room = room_with(&server, RoomVersionId::V11, ME, None).await;
    // Carol's level isn't in the store: another admin set it since the last sync.
    serves(
        &server,
        json!({"users": {ME: 100, "@bob:localhost": 50, "@carol:localhost": 75}}),
    )
    .await;
    let sent = record_writes(&server).await;

    let people = mute_all(
        &["@alice:localhost", "@bob:localhost", "@mod:localhost"],
        UserLevel::Mute,
    );
    commit(&room, &people, &[], None)
        .await
        .expect("the change goes out");

    let sent = sent.lock().expect("the lock");
    assert_eq!(sent.len(), 1, "one event for everyone");
    assert_eq!(
        sent[0]["users"],
        json!({
            ME: 100,
            "@alice:localhost": -1,
            "@bob:localhost": -1,
            "@carol:localhost": 75,
            "@mod:localhost": -1
        })
    );
}

#[async_test]
async fn test_one_admin_stops_group_mute() {
    let server = MatrixMockServer::new().await;
    let room = room_with(&server, RoomVersionId::V11, ME, None).await;
    serves(&server, json!({"users": {ME: 100, "@bob:localhost": 100}})).await;
    let sent = record_writes(&server).await;

    let people = mute_all(&["@alice:localhost", "@bob:localhost"], UserLevel::Mute);
    let refused = commit(&room, &people, &[], None).await;

    assert!(matches!(
        refused,
        Err(PowerError::Refused(Refusal::NotBelowYou))
    ));
    assert!(sent.lock().expect("the lock").is_empty(), "nobody muted");
}

#[async_test]
async fn test_group_unmute_keeps_moderator() {
    let server = MatrixMockServer::new().await;
    let room = room_with(&server, RoomVersionId::V11, ME, None).await;
    serves(
        &server,
        json!({"users": {ME: 100, "@alice:localhost": -1, "@bob:localhost": 50}}),
    )
    .await;
    let sent = record_writes(&server).await;

    let people = mute_all(&["@alice:localhost", "@bob:localhost"], UserLevel::Unmute);
    commit(&room, &people, &[], None)
        .await
        .expect("the change goes out");

    let sent = sent.lock().expect("the lock");
    assert_eq!(sent[0]["users"], json!({ME: 100, "@bob:localhost": 50}));
}
