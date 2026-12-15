use std::sync::atomic::Ordering::SeqCst;
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::{Arc, Mutex};

use matrix_sdk::config::RequestConfig;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::{owned_event_id, room_id, user_id, OwnedEventId};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk::Room;
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_test::{async_test, JoinedRoomBuilder};
use serde_json::json;
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, Request as Received, ResponseTemplate};

use crate::matrix::archive::{read as read_archive, read_redactable};

use super::{apply, apply_many, Action, FlagOutcome, Pacing, Report, Request, REDACT_CAP};

// Never set.
static GO_ON: AtomicBool = AtomicBool::new(false);
const BO: &str = "@bob:localhost";
const ALICE: &str = "@alice:localhost";

fn bo_message(n: usize) -> OwnedEventId {
    OwnedEventId::try_from(format!("$bo{n}")).expect("an event id")
}

async fn room_with_messages(server: &MatrixMockServer, count: usize) -> Room {
    let client = server.client_builder().build().await;
    let id = room_id!("!mod:localhost");
    let f = EventFactory::new().room(id);
    let mut builder = JoinedRoomBuilder::new(id).add_timeline_event(
        f.text_msg("hello")
            .sender(user_id!("@alice:localhost"))
            .event_id(owned_event_id!("$alice")),
    );
    for n in 0..count {
        builder = builder.add_timeline_event(
            f.text_msg(format!("spam {n}"))
                .sender(user_id!("@bob:localhost"))
                .event_id(bo_message(n)),
        );
    }
    let room = server.sync_room(&client, builder).await;
    for _ in 0..200 {
        if read_archive(&room).await.len() > count {
            return room;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the event cache never held the messages");
}

// A joined room whose event cache holds three events of Bo: a message, an edit of it, and an
// edit of a message older than the cache.
async fn room_with_edits(server: &MatrixMockServer) -> Room {
    use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation as Content;

    // As the app builds it: the client retries nothing, and the pacing does.
    let client = server
        .client_builder()
        .on_builder(|builder| builder.request_config(RequestConfig::new().retry_limit(1)))
        .build()
        .await;
    let id = room_id!("!mod:localhost");
    let f = EventFactory::new()
        .room(id)
        .sender(user_id!("@bob:localhost"));
    let builder = JoinedRoomBuilder::new(id)
        .add_timeline_event(f.text_msg("spam").event_id(bo_message(0)).server_ts(100u64))
        .add_timeline_event(
            f.text_msg("* worse spam")
                .edit(bo_message(0), Content::text_plain("worse spam"))
                .event_id(owned_event_id!("$edit0"))
                .server_ts(200u64),
        )
        .add_timeline_event(
            f.text_msg("* old spam")
                .edit(owned_event_id!("$older"), Content::text_plain("old spam"))
                .event_id(owned_event_id!("$orphan"))
                .server_ts(300u64),
        );
    let room = server.sync_room(&client, builder).await;
    for _ in 0..200 {
        if read_redactable(&room, BO).await.concat().len() == 3 {
            return room;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the event cache never held the edits");
}

async fn record_redactions(server: &MatrixMockServer, refuse: &[&str]) -> Arc<Mutex<Vec<String>>> {
    record_redactions_limited(server, refuse, None).await
}

async fn record_redactions_limited(
    server: &MatrixMockServer,
    refuse: &[&str],
    limit: Option<(&str, usize)>,
) -> Arc<Mutex<Vec<String>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let refuse: Vec<String> = refuse.iter().map(|id| (*id).to_owned()).collect();
    let limit = limit.map(|(id, times)| (id.to_owned(), times));
    let limited = AtomicUsize::new(0);
    Mock::given(method("PUT"))
        .and(path_regex(r"/rooms/.*/redact/"))
        .respond_with(move |request: &Received| {
            let id = request
                .url
                .path()
                .split("/redact/")
                .nth(1)
                .and_then(|rest| rest.split('/').next())
                .unwrap_or_default()
                .replace("%24", "$");
            let refused = refuse.contains(&id);
            let slow = limit
                .as_ref()
                .is_some_and(|(name, times)| *name == id && limited.fetch_add(1, SeqCst) < *times);
            log.lock().expect("the lock").push(id);
            if slow {
                ResponseTemplate::new(429).set_body_json(json!({
                    "errcode": "M_LIMIT_EXCEEDED",
                    "error": "Too many requests",
                    "retry_after_ms": 1
                }))
            } else if refused {
                ResponseTemplate::new(403).set_body_json(json!({
                    "errcode": "M_FORBIDDEN",
                    "error": "You can't redact this event"
                }))
            } else {
                ResponseTemplate::new(200).set_body_json(json!({"event_id": "$redaction"}))
            }
        })
        .mount(server.server())
        .await;
    seen
}

fn request(action: Action, redact: bool) -> Request {
    Request {
        action,
        user_id: user_id!("@bob:localhost").to_owned(),
        reason: Some("spam".to_owned()),
        redact,
    }
}

#[async_test]
async fn test_deleting_ban_counts_redactions() {
    let server = MatrixMockServer::new().await;
    let room = room_with_messages(&server, 3).await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::RoomMember)
        .error500()
        .mount()
        .await;
    server.mock_ban_user().ok().mock_once().mount().await;
    let seen = record_redactions(&server, &["$bo0"]).await;

    let report = apply(&room, &request(Action::Ban, true))
        .await
        .expect("the ban");

    assert_eq!(
        report,
        Report {
            redacted: 2,
            failed: 1,
            flag: FlagOutcome::Unsupported
        }
    );
    let seen = seen.lock().expect("the lock");
    assert_eq!(seen.as_slice(), ["$bo2", "$bo1", "$bo0"]);
    assert!(!seen.iter().any(|id| id == "$alice"), "{ALICE} keeps hers");
}

async fn room_with_edited_messages(server: &MatrixMockServer, count: usize) -> Room {
    use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation as Content;

    let client = server.client_builder().build().await;
    let id = room_id!("!mod:localhost");
    let f = EventFactory::new()
        .room(id)
        .sender(user_id!("@bob:localhost"));
    let mut builder = JoinedRoomBuilder::new(id);
    for n in 0..count {
        let at = 1_000 + 2 * n as u64;
        builder = builder
            .add_timeline_event(f.text_msg("spam").event_id(bo_message(n)).server_ts(at))
            .add_timeline_event(
                f.text_msg("* worse spam")
                    .edit(bo_message(n), Content::text_plain("worse spam"))
                    .event_id(edit_of(n))
                    .server_ts(at + 1),
            );
    }
    let room = server.sync_room(&client, builder).await;
    for _ in 0..200 {
        if read_redactable(&room, BO).await.len() == count {
            return room;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the event cache never held the edited messages");
}

fn edit_of(n: usize) -> OwnedEventId {
    OwnedEventId::try_from(format!("$edit{n}")).expect("an event id")
}

// A deletion redacts the message with each of its edits, including an edit whose message the cache
// no longer holds. The report counts two messages, not three events.
#[async_test]
async fn test_deletion_redacts_each_edit() {
    let server = MatrixMockServer::new().await;
    let room = room_with_edits(&server).await;
    let seen = record_redactions(&server, &[]).await;

    let report = apply(&room, &request(Action::Delete, false))
        .await
        .expect("the deletion");

    assert_eq!(report.redacted, 2, "message plus lone edit");
    assert_eq!(report.failed, 0);
    let mut seen = seen.lock().expect("the lock").clone();
    seen.sort();
    assert_eq!(seen, ["$bo0", "$edit0", "$orphan"]);
}

// A rate limit on an edit retries only the edit. Resending the message would duplicate its
// redaction.
#[async_test]
async fn test_rate_limited_edit_skips_resend() {
    let server = MatrixMockServer::new().await;
    let room = room_with_edits(&server).await;
    let seen = record_redactions_limited(&server, &[], Some(("$edit0", 1))).await;

    let report = apply(&room, &request(Action::Delete, false))
        .await
        .expect("the deletion");

    assert_eq!((report.redacted, report.failed), (2, 0));
    let seen = seen.lock().expect("the lock");
    let count = |id: &str| seen.iter().filter(|done| *done == id).count();
    assert_eq!(count("$bo0"), 1, "sent once: {seen:?}");
    assert_eq!(count("$edit0"), 2, "edit retried: {seen:?}");
    assert_eq!(count("$orphan"), 1);
}

// The cap counts messages, not events. The cut never leaves the original of an edit that went;
// the oldest messages stay whole.
#[async_test]
async fn test_cap_counts_messages_with_edits() {
    let server = MatrixMockServer::new().await;
    let total = REDACT_CAP + 5;
    let room = room_with_edited_messages(&server, total).await;
    let seen = record_redactions(&server, &[]).await;

    let report = apply(&room, &request(Action::Delete, false))
        .await
        .expect("the deletion");

    assert_eq!(report.redacted, REDACT_CAP);
    assert_eq!(report.failed, 0);
    let seen = seen.lock().expect("the lock");
    assert_eq!(seen.len(), 2 * REDACT_CAP, "message plus edit");
    for n in 0..total {
        let gone = |id: OwnedEventId| seen.iter().any(|done| done == id.as_str());
        let went = n >= total - REDACT_CAP;
        assert_eq!(gone(bo_message(n)), went, "the message {n}");
        assert_eq!(gone(edit_of(n)), went, "edit of {n}");
    }
}

#[async_test]
async fn test_delete_alone_redacts_no_ban() {
    let server = MatrixMockServer::new().await;
    let room = room_with_messages(&server, 2).await;
    server.mock_ban_user().ok().never().mount().await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::RoomMember)
        .ok(owned_event_id!("$never"))
        .never()
        .mount()
        .await;
    let seen = record_redactions(&server, &[]).await;

    let report = apply(&room, &request(Action::Delete, false))
        .await
        .expect("the deletion");

    assert_eq!(report.redacted, 2);
    assert_eq!(report.flag, FlagOutcome::NotAsked);
    assert_eq!(seen.lock().expect("the lock").len(), 2);
}

#[async_test]
async fn test_ban_without_redaction_redacts_none() {
    let server = MatrixMockServer::new().await;
    let room = room_with_messages(&server, 2).await;
    server.mock_ban_user().ok().mock_once().mount().await;
    let seen = record_redactions(&server, &[]).await;

    let report = apply(&room, &request(Action::Ban, false))
        .await
        .expect("the ban");

    assert_eq!(report, Report::default());
    assert!(seen.lock().expect("the lock").is_empty());
}

#[async_test]
async fn test_applied_flag_skips_local_redaction() {
    let server = MatrixMockServer::new().await;
    let room = room_with_messages(&server, 2).await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::RoomMember)
        .ok(owned_event_id!("$ban"))
        .mock_once()
        .mount()
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"/state/m\.room\.member/@bob:localhost$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "membership": "ban",
            "org.matrix.msc4293.redact_events": true
        })))
        .mount(server.server())
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"/event/(%24|\$)bo1$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "type": "m.room.message",
            "event_id": "$bo1",
            "sender": BO,
            "origin_server_ts": 1,
            "room_id": "!mod:localhost",
            "content": {},
            "unsigned": {"redacted_because": {"type": "m.room.redaction"}}
        })))
        .mount(server.server())
        .await;
    let seen = record_redactions(&server, &[]).await;

    let report = apply(&room, &request(Action::Ban, true))
        .await
        .expect("the ban");

    assert_eq!(report.flag, FlagOutcome::Applied);
    assert_eq!(report.redacted, 0);
    assert!(seen.lock().expect("the lock").is_empty());
}

#[async_test]
async fn test_redaction_caps_newest_first() {
    let server = MatrixMockServer::new().await;
    let total = REDACT_CAP + 10;
    let room = room_with_messages(&server, total).await;
    let seen = record_redactions(&server, &[]).await;

    let report = apply(&room, &request(Action::Delete, false))
        .await
        .expect("the deletion");

    assert_eq!(report.redacted, REDACT_CAP);
    let seen = seen.lock().expect("the lock");
    assert_eq!(seen.len(), REDACT_CAP);
    assert_eq!(
        seen.first().map(String::as_str),
        Some(bo_message(total - 1).as_str())
    );
    assert_eq!(
        seen.last().map(String::as_str),
        Some(bo_message(10).as_str())
    );
}

async fn room_to_moderate(server: &MatrixMockServer, answer: ResponseTemplate) -> Room {
    let client = server.client_builder().build().await;
    let own = client.user_id().expect("a user").to_owned();
    let id = room_id!("!bans:localhost");
    let f = EventFactory::new().room(id).sender(&own);
    let mut levels =
        std::collections::BTreeMap::from([(own.clone(), matrix_sdk::ruma::Int::from(100))]);
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(id)
                .add_state_event(f.create(&own, matrix_sdk::ruma::RoomVersionId::V11))
                .add_state_event(f.power_levels().set_users(std::mem::take(&mut levels))),
        )
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"/members"))
        .respond_with(answer)
        .mount(server.server())
        .await;
    room
}

#[async_test]
async fn test_unloaded_ban_list_is_error() {
    let server = MatrixMockServer::new().await;
    let room = room_to_moderate(&server, ResponseTemplate::new(500)).await;
    assert!(super::banned(&room).await.is_err());
}

#[async_test]
async fn test_unloaded_ban_list_reports_reason() {
    use crate::domain::error_text::Reason;
    let coded = |status: u16, code: &str| {
        ResponseTemplate::new(status).set_body_json(json!({ "errcode": code, "error": "x" }))
    };
    for (answer, reason) in [
        (coded(429, "M_LIMIT_EXCEEDED"), Reason::RateLimited),
        (coded(403, "M_FORBIDDEN"), Reason::Forbidden),
    ] {
        let server = MatrixMockServer::new().await;
        let room = room_to_moderate(&server, answer).await;
        let failure = super::banned(&room).await.expect_err("not loaded");
        assert_eq!(failure.reason, Some(reason));
    }
}

#[async_test]
async fn test_room_without_bans_is_answer() {
    let server = MatrixMockServer::new().await;
    let room = room_to_moderate(
        &server,
        ResponseTemplate::new(200).set_body_json(json!({ "chunk": [] })),
    )
    .await;
    assert_eq!(
        super::banned(&room).await.map(|people| people.len()).ok(),
        Some(0)
    );
}

#[async_test]
async fn test_ban_list_asks_bans_alone() {
    let server = MatrixMockServer::new().await;
    let ban = json!({
        "type": "m.room.member",
        "state_key": "@spam:localhost",
        "sender": "@me:localhost",
        "event_id": "$ban",
        "room_id": "!room:localhost",
        "origin_server_ts": 1,
        "content": { "membership": "ban", "reason": "spam" }
    });
    let room = room_to_moderate(
        &server,
        ResponseTemplate::new(200).set_body_json(json!({ "chunk": [ban] })),
    )
    .await;
    let people = super::banned(&room).await.expect("the bans");
    assert_eq!(people.len(), 1);
    assert_eq!(people[0].reason.as_deref(), Some("spam"));
    let asked = server
        .server()
        .received_requests()
        .await
        .unwrap_or_default();
    assert!(
        asked
            .iter()
            .any(|request| request.url.path().ends_with("/members")
                && request
                    .url
                    .query()
                    .is_some_and(|query| query.contains("membership=ban"))),
        "the request names the bans"
    );
}

// Megolm session IDs of the encrypted messages sent so far, in order.
async fn sent_sessions(server: &MatrixMockServer) -> Vec<String> {
    let asked = server.server().received_requests().await;
    asked
        .unwrap_or_default()
        .iter()
        .filter(|request| request.url.path().contains("/send/m.room.encrypted/"))
        .filter_map(|request| {
            let body: serde_json::Value = serde_json::from_slice(&request.body).ok()?;
            Some(body["session_id"].as_str()?.to_owned())
        })
        .collect()
}

/// Our own kick rotates the room key so the kicked member can't read what follows (SDK #7411; 0.19
/// kept the session). Alice has no devices, so a recipient change can't rotate the key. Only the
/// kick handler does.
#[async_test]
async fn test_own_kick_rotates_room_key() {
    use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
    use matrix_sdk::ruma::{owned_device_id, owned_user_id};

    let server = MatrixMockServer::new().await;
    server.mock_crypto_endpoints_preset().await;
    let me = owned_user_id!("@me:localhost");
    let alice = user_id!("@alice:localhost");
    let client = server
        .client_builder_for_crypto_end_to_end(&me, &owned_device_id!("BREVE"))
        .build()
        .await;
    let id = room_id!("!secret:localhost");
    let f = EventFactory::new().room(id).sender(&me);
    let members = [f.member(&me).into_raw(), f.member(alice).into_raw()];
    server.mock_get_members().ok(members.to_vec()).mount().await;
    server
        .mock_room_send()
        .ok(owned_event_id!("$sent"))
        .mount()
        .await;
    let mut joined = JoinedRoomBuilder::new(id).add_state_event(f.room_encryption());
    for member in [f.member(&me), f.member(alice)] {
        joined = joined.add_state_event(member);
    }
    let room = server.sync_room(&client, joined).await;

    room.send(RoomMessageEventContent::text_plain("before"))
        .await
        .expect("the first send");
    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(id).add_timeline_event(f.member(&me).kicked(alice)),
        )
        .await;
    room.send(RoomMessageEventContent::text_plain("after"))
        .await
        .expect("the second send");

    let sessions = sent_sessions(&server).await;
    assert_eq!(sessions.len(), 2, "two encrypted sends: {sessions:?}");
    assert_ne!(sessions[0], sessions[1], "kick kept room key");
}

const FAST: Pacing = Pacing {
    tries: 3,
    base: std::time::Duration::from_millis(1),
    most: std::time::Duration::from_millis(5),
};

fn kicks(users: &[&str]) -> Vec<Request> {
    users
        .iter()
        .map(|user| Request {
            action: Action::Kick,
            user_id: matrix_sdk::ruma::OwnedUserId::try_from(*user).expect("a user id"),
            reason: None,
            redact: false,
        })
        .collect()
}

// A homeserver whose answer to each kick comes from `answer`, given the user and the attempt.
async fn kick_server(
    server: &MatrixMockServer,
    answer: impl Fn(&str, usize) -> ResponseTemplate + Send + Sync + 'static,
) -> Arc<Mutex<Vec<String>>> {
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let log = seen.clone();
    Mock::given(method("POST"))
        .and(path_regex(r"/rooms/.*/kick"))
        .respond_with(move |request: &Received| {
            let body: serde_json::Value =
                serde_json::from_slice(&request.body).expect("a JSON body");
            let user = body["user_id"].as_str().expect("a user").to_owned();
            let mut log = log.lock().expect("the lock");
            log.push(user.clone());
            answer(&user, log.iter().filter(|seen| **seen == user).count())
        })
        .mount(server.server())
        .await;
    seen
}

async fn one_try_room(server: &MatrixMockServer) -> Room {
    let client = server
        .client_builder()
        .on_builder(|builder| builder.request_config(RequestConfig::new().retry_limit(1)))
        .build()
        .await;
    crate::matrix::set_session_active(true);
    server
        .sync_joined_room(&client, room_id!("!mod:localhost"))
        .await
}

#[async_test]
async fn test_refusal_skips_only_that_person() {
    let server = MatrixMockServer::new().await;
    let room = one_try_room(&server).await;
    let seen = kick_server(&server, |user, _| {
        if user == BO {
            ResponseTemplate::new(403)
                .set_body_json(json!({"errcode": "M_FORBIDDEN", "error": "No"}))
        } else {
            ResponseTemplate::new(200).set_body_json(json!({}))
        }
    })
    .await;

    let results = apply_many(
        &room,
        &kicks(&[ALICE, BO, "@carol:localhost"]),
        FAST,
        &GO_ON,
    )
    .await;

    let worked: Vec<bool> = results.iter().map(Result::is_ok).collect();
    assert_eq!(worked, [true, false, true]);
    assert_eq!(
        *seen.lock().expect("the lock"),
        [ALICE, BO, "@carol:localhost"]
    );
}

#[async_test]
async fn test_rate_limit_retries_one_person() {
    let server = MatrixMockServer::new().await;
    let room = one_try_room(&server).await;
    let seen = kick_server(&server, |user, attempt| {
        if user == BO && attempt == 1 {
            ResponseTemplate::new(429).set_body_json(json!({
                "errcode": "M_LIMIT_EXCEEDED", "error": "Slow down", "retry_after_ms": 1
            }))
        } else {
            ResponseTemplate::new(200).set_body_json(json!({}))
        }
    })
    .await;

    let results = apply_many(&room, &kicks(&[ALICE, BO]), FAST, &GO_ON).await;

    assert!(results.iter().all(Result::is_ok), "{results:?}");
    assert_eq!(*seen.lock().expect("the lock"), [ALICE, BO, BO]);
}

// A kick behind a failed gateway may have worked.
#[async_test]
async fn test_lost_answer_sends_one_kick() {
    let server = MatrixMockServer::new().await;
    let room = one_try_room(&server).await;
    let seen = kick_server(&server, |_, _| ResponseTemplate::new(504)).await;

    let results = apply_many(&room, &kicks(&[BO]), FAST, &GO_ON).await;

    assert!(results[0].is_err());
    assert_eq!(*seen.lock().expect("the lock"), [BO]);
}

#[async_test]
async fn test_sign_out_stops_group() {
    let server = MatrixMockServer::new().await;
    let room = one_try_room(&server).await;
    let seen = kick_server(&server, |_, _| {
        crate::matrix::retire_session_generation();
        ResponseTemplate::new(200).set_body_json(json!({}))
    })
    .await;

    let results = apply_many(&room, &kicks(&[ALICE, BO]), FAST, &GO_ON).await;

    assert_eq!(results.len(), 1, "second kick not sent");
    assert_eq!(*seen.lock().expect("the lock"), [ALICE]);
}

#[async_test]
async fn test_stop_ends_group_after_person() {
    static STOP: AtomicBool = AtomicBool::new(false);
    let server = MatrixMockServer::new().await;
    let room = one_try_room(&server).await;
    let seen = kick_server(&server, |_, _| {
        STOP.store(true, SeqCst);
        ResponseTemplate::new(200).set_body_json(json!({}))
    })
    .await;

    let results = apply_many(&room, &kicks(&[ALICE, BO]), FAST, &STOP).await;

    assert_eq!(results.len(), 1, "second kick not sent");
    assert!(results[0].is_ok(), "{results:?}");
    assert_eq!(*seen.lock().expect("the lock"), [ALICE]);
}

// A person whose kick the homeserver held back got no answer, so they count as not reached.
#[async_test]
async fn test_stop_ends_rate_limit_wait() {
    static STOP: AtomicBool = AtomicBool::new(false);
    let server = MatrixMockServer::new().await;
    let room = one_try_room(&server).await;
    let seen = kick_server(&server, |_, _| {
        STOP.store(true, SeqCst);
        ResponseTemplate::new(429).set_body_json(json!({
            "errcode": "M_LIMIT_EXCEEDED", "error": "Slow down", "retry_after_ms": 1
        }))
    })
    .await;

    let results = apply_many(&room, &kicks(&[ALICE, BO]), FAST, &STOP).await;

    assert!(results.is_empty(), "{results:?}");
    assert_eq!(*seen.lock().expect("the lock"), [ALICE]);
}
