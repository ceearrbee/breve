use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation;
use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevelsEventContent;
use matrix_sdk::ruma::room_version_rules::AuthorizationRules;
use matrix_sdk::ruma::{event_id, owned_event_id, room_id, user_id, RoomId};
use matrix_sdk::test_utils::mocks::{MatrixMockServer, RoomRelationsResponseTemplate};
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_test::{async_test, JoinedRoomBuilder};

use super::*;

async fn room(server: &MatrixMockServer) -> Room {
    crate::test_support::mock_plain_room(server, room_id!("!pins:localhost")).await
}

#[test]
fn undo_restores_pin_position() {
    let ids = |list: &[&str]| list.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
    let before = ids(&["$a", "$b", "$c"]);
    assert_eq!(restored_order(&before, &ids(&["$a", "$c"]), "$b"), before);
    assert_eq!(
        restored_order(&before, &ids(&["$b", "$c"]), "$a"),
        ids(&["$a", "$b", "$c"]),
        "the first stays first"
    );
    assert_eq!(
        restored_order(&before, &ids(&["$c", "$d"]), "$b"),
        ids(&["$b", "$c", "$d"])
    );
    assert_eq!(
        restored_order(&before, &ids(&["$a", "$c", "$d"]), "$b"),
        ids(&["$a", "$b", "$c", "$d"])
    );
    // The store can still hold the pin, but it must not appear twice.
    assert_eq!(restored_order(&before, &before, "$b"), before);
    assert_eq!(restored_order(&[], &[], "$x"), ids(&["$x"]));
}

#[async_test]
async fn test_undo_writes_whole_list() {
    use matrix_sdk_test::JoinedRoomBuilder;
    use wiremock::matchers::{body_json, method, path_regex};
    use wiremock::{Mock, ResponseTemplate};
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server.mock_room_state_encryption().plain().mount().await;
    let id = room_id!("!pins:localhost");
    let pinned = EventFactory::new()
        .room(id)
        .sender(user_id!("@alice:localhost"))
        .room_pinned_events(vec![
            owned_event_id!("$a:example.org"),
            owned_event_id!("$c:example.org"),
        ]);
    let room = server
        .sync_room(&client, JoinedRoomBuilder::new(id).add_state_event(pinned))
        .await;
    holds_pins(&server, &["$a:example.org", "$c:example.org"]).await;
    Mock::given(method("PUT"))
        .and(path_regex(r"/state/m\.room\.pinned_events/"))
        .and(body_json(serde_json::json!({
            "pinned": ["$a:example.org", "$b:example.org", "$c:example.org"],
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "event_id": "$pins",
        })))
        .expect(1)
        .mount(server.server())
        .await;
    let before = vec![
        "$a:example.org".to_owned(),
        "$b:example.org".to_owned(),
        "$c:example.org".to_owned(),
    ];
    assert_eq!(pin(&room, "$b:example.org", &before).await, Ok(()));
    assert_eq!(
        pin(&room, "not-an-id", &before).await,
        Err(Failure::text("invalid event id"))
    );
}

async fn holds_pins(server: &MatrixMockServer, pinned: &[&str]) {
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    Mock::given(method("GET"))
        .and(path_regex(r"/state/m\.room\.pinned_events"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "pinned": pinned })),
        )
        .mount(server.server())
        .await;
}

#[async_test]
async fn test_refused_unpin_reports_forbidden() {
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    holds_pins(&server, &["$b:example.org"]).await;
    Mock::given(method("PUT"))
        .and(path_regex(r"/state/m\.room\.pinned_events/"))
        .respond_with(ResponseTemplate::new(403).set_body_json(serde_json::json!({
            "errcode": "M_FORBIDDEN",
            "error": "not allowed",
        })))
        .mount(server.server())
        .await;
    let failure = unpin(&room, "$b:example.org")
        .await
        .expect_err("the homeserver refuses");
    assert_eq!(
        failure.reason,
        Some(crate::domain::error_text::Reason::Forbidden)
    );
    assert!(failure
        .after("The message is still pinned")
        .starts_with("The message is still pinned. "));
}

#[async_test]
async fn test_redacted_pins_pass_bad_fails() {
    use wiremock::matchers::{body_json, method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    let read = Mock::given(method("GET"))
        .and(path_regex(r"/state/m\.room\.pinned_events"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
        .mount_as_scoped(server.server())
        .await;
    Mock::given(method("PUT"))
        .and(path_regex(r"/state/m\.room\.pinned_events/"))
        .and(body_json(
            serde_json::json!({ "pinned": ["$a:example.org"] }),
        ))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "event_id": "$p" })),
        )
        .expect(1)
        .mount(server.server())
        .await;
    assert_eq!(pin_last(&room, "$a:example.org").await, Ok(()));
    drop(read);

    Mock::given(method("GET"))
        .and(path_regex(r"/state/m\.room\.pinned_events"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "pinned": "M_X" })),
        )
        .mount(server.server())
        .await;
    let failure = pin_last(&room, "$b:example.org")
        .await
        .expect_err("no parse");
    assert!(!failure.text.contains("M_X"), "text has no content");
    assert_eq!(failure.words(), None);
}

#[async_test]
async fn test_refused_pin_read_reports_forbidden() {
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    Mock::given(method("GET"))
        .and(path_regex(r"/state/m\.room\.pinned_events"))
        .respond_with(ResponseTemplate::new(403).set_body_json(serde_json::json!({
            "errcode": "M_FORBIDDEN",
            "error": "not allowed",
        })))
        .mount(server.server())
        .await;
    let failure = unpin(&room, "$b:example.org")
        .await
        .expect_err("the read is refused");
    assert_eq!(
        failure.reason,
        Some(crate::domain::error_text::Reason::Forbidden)
    );
}

#[async_test]
async fn test_unpin_starts_from_homeserver() {
    use wiremock::matchers::{body_json, method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let id = room_id!("!pins:localhost");
    let stale = EventFactory::new()
        .room(id)
        .sender(user_id!("@alice:localhost"))
        .room_pinned_events(vec![
            owned_event_id!("$a:example.org"),
            owned_event_id!("$b:example.org"),
            owned_event_id!("$c:example.org"),
        ]);
    let room = server
        .sync_room(&client, JoinedRoomBuilder::new(id).add_state_event(stale))
        .await;
    holds_pins(&server, &["$b:example.org", "$c:example.org"]).await;
    Mock::given(method("PUT"))
        .and(path_regex(r"/state/m\.room\.pinned_events/"))
        .and(body_json(
            serde_json::json!({ "pinned": ["$c:example.org"] }),
        ))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "event_id": "$p" })),
        )
        .expect(1)
        .mount(server.server())
        .await;
    assert_eq!(unpin(&room, "$b:example.org").await, Ok(()));
}

async fn writes_pins(server: &MatrixMockServer, pinned: &[&str], times: u64) {
    use wiremock::matchers::{body_json, method, path_regex};
    use wiremock::{Mock, ResponseTemplate};
    Mock::given(method("PUT"))
        .and(path_regex(r"/state/m\.room\.pinned_events/"))
        .and(body_json(serde_json::json!({ "pinned": pinned })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "event_id": "$p" })),
        )
        .expect(times)
        .mount(server.server())
        .await;
}

async fn stale_room(server: &MatrixMockServer, stale: &[&str]) -> Room {
    let client = server.client_builder().build().await;
    let id = room_id!("!pins:localhost");
    let event = EventFactory::new()
        .room(id)
        .sender(user_id!("@alice:localhost"))
        .room_pinned_events(
            stale
                .iter()
                .map(|pin| OwnedEventId::try_from(*pin).expect("an id"))
                .collect(),
        );
    server
        .sync_room(&client, JoinedRoomBuilder::new(id).add_state_event(event))
        .await
}

#[async_test]
async fn test_pin_starts_from_homeserver() {
    let server = MatrixMockServer::new().await;
    let room = stale_room(&server, &["$a:example.org", "$b:example.org"]).await;
    holds_pins(&server, &["$a:example.org"]).await;
    writes_pins(&server, &["$a:example.org", "$c:example.org"], 1).await;
    assert_eq!(pin_last(&room, "$c:example.org").await, Ok(()));
}

#[async_test]
async fn test_recent_unpin_pins_again() {
    let server = MatrixMockServer::new().await;
    let room = stale_room(&server, &["$x:example.org"]).await;
    holds_pins(&server, &[]).await;
    writes_pins(&server, &["$x:example.org"], 1).await;
    assert_eq!(pin_last(&room, "$x:example.org").await, Ok(()));
}

#[async_test]
async fn test_pinned_message_sends_nothing() {
    let server = MatrixMockServer::new().await;
    let room = stale_room(&server, &[]).await;
    holds_pins(&server, &["$a:example.org"]).await;
    writes_pins(&server, &["$a:example.org"], 0).await;
    assert_eq!(pin_last(&room, "$a:example.org").await, Ok(()));
}

#[async_test]
async fn test_two_pins_both_land() {
    use std::sync::{Arc, Mutex};
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, Request, ResponseTemplate};

    let server = MatrixMockServer::new().await;
    let room = stale_room(&server, &[]).await;
    let held: Arc<Mutex<serde_json::Value>> = Arc::new(Mutex::new(serde_json::json!([])));
    let read = Arc::clone(&held);
    Mock::given(method("GET"))
        .and(path_regex(r"/state/m\.room\.pinned_events"))
        .respond_with(move |_: &Request| {
            let pinned = read.lock().expect("the list").clone();
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "pinned": pinned }))
        })
        .mount(server.server())
        .await;
    let write = Arc::clone(&held);
    Mock::given(method("PUT"))
        .and(path_regex(r"/state/m\.room\.pinned_events/"))
        .respond_with(move |request: &Request| {
            let body: serde_json::Value = serde_json::from_slice(&request.body).expect("json");
            *write.lock().expect("the list") = body["pinned"].clone();
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({ "event_id": "$p" }))
                .set_delay(std::time::Duration::from_millis(50))
        })
        .mount(server.server())
        .await;
    let (a, b) = futures_util::future::join(
        pin_last(&room, "$a:example.org"),
        pin_last(&room, "$b:example.org"),
    )
    .await;
    assert_eq!((a, b), (Ok(()), Ok(())));
    let pinned = held.lock().expect("the list").clone();
    assert_eq!(
        pinned,
        serde_json::json!(["$a:example.org", "$b:example.org"])
    );
}

#[async_test]
async fn test_unpin_bad_id_no_request() {
    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    server
        .mock_set_room_pinned_events()
        .ok(matrix_sdk::ruma::owned_event_id!("$pins"))
        .never()
        .mount()
        .await;

    assert_eq!(
        unpin(&room, "not-an-id").await,
        Err(Failure::text("invalid event id"))
    );
}

#[async_test]
async fn test_pin_line_holds_plain_text() {
    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    let event = EventFactory::new()
        .room(room.room_id())
        .sender(user_id!("@alice:localhost"))
        .text_msg("the **plan**\nis set")
        .event_id(event_id!("$pin"))
        .into_event();
    server.mock_room_event().ok(event).mount().await;

    let line = preview_of(&room, event_id!("$pin")).await.expect("a line");
    assert_eq!(line, "the plan is set");
}

#[async_test]
async fn test_pinned_action_reads_as_action() {
    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    let event = EventFactory::new()
        .room(room.room_id())
        .sender(user_id!("@alice:localhost"))
        .emote("waves")
        .event_id(event_id!("$pin"))
        .into_event();
    server.mock_room_event().ok(event).mount().await;

    let line = preview_of(&room, event_id!("$pin")).await.expect("a line");
    assert_eq!(line, "* @alice:localhost waves", "no member is known");
    assert_eq!(
        preview_of(&room, event_id!("$pin")).await.as_deref(),
        Some("* @alice:localhost waves")
    );
}

#[async_test]
async fn test_edited_pin_shows_newest_text() {
    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    let factory = EventFactory::new()
        .room(room.room_id())
        .sender(user_id!("@alice:localhost"));
    let original = factory
        .text_msg("first draft")
        .event_id(event_id!("$pin"))
        .into_event();
    server.mock_room_event().ok(original).mount().await;
    let edit = factory
        .text_msg("* final draft")
        .edit(
            event_id!("$pin"),
            RoomMessageEventContentWithoutRelation::text_plain("final draft"),
        )
        .event_id(event_id!("$edit"))
        .into_raw_timeline();
    server
        .mock_room_relations()
        .ok(RoomRelationsResponseTemplate::default().events(vec![edit]))
        .mount()
        .await;

    let line = preview_of(&room, event_id!("$pin")).await.expect("a line");
    assert_eq!(line, "final draft");
}

#[async_test]
async fn test_edited_pinned_action_stays_action() {
    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    let factory = EventFactory::new()
        .room(room.room_id())
        .sender(user_id!("@alice:localhost"));
    let original = factory
        .emote("waves")
        .event_id(event_id!("$pin"))
        .into_event();
    server.mock_room_event().ok(original).mount().await;
    let edit = factory
        .emote("* bows")
        .edit(
            event_id!("$pin"),
            RoomMessageEventContentWithoutRelation::emote_plain("bows"),
        )
        .event_id(event_id!("$edit"))
        .into_raw_timeline();
    server
        .mock_room_relations()
        .ok(RoomRelationsResponseTemplate::default().events(vec![edit]))
        .mount()
        .await;

    let line = preview_of(&room, event_id!("$pin")).await.expect("a line");
    assert_eq!(line, "* @alice:localhost bows");
}

#[test]
fn shown_action_line_names_sender() {
    assert_eq!(shown_line("A&B", "waves", true), "* A&B waves");
    assert_eq!(shown_line("Ana", "hello", false), "hello");
}

#[async_test]
async fn test_gone_pin_has_no_line() {
    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    assert!(preview_of(&room, event_id!("$gone")).await.is_none());
}

#[async_test]
async fn test_new_pin_reaches_watch() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let id = room_id!("!pins:localhost");
    let f = EventFactory::new().sender(client.user_id().expect("signed in"));
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(id)
                .add_state_event(f.room_pinned_events(vec![owned_event_id!("$a")])),
        )
        .await;
    let mut ids = watch_pinned_ids(room);
    let first = tokio::time::timeout(std::time::Duration::from_secs(5), ids.recv())
        .await
        .expect("in time")
        .expect("the first ids");
    assert_eq!(first, ["$a"]);

    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(id).add_state_event(
                f.room_pinned_events(vec![owned_event_id!("$a"), owned_event_id!("$b")]),
            ),
        )
        .await;
    let next = tokio::time::timeout(std::time::Duration::from_secs(5), ids.recv())
        .await
        .expect("in time")
        .expect("the new ids");
    assert_eq!(next, ["$a", "$b"], "oldest first");
}

#[test]
fn pins_wait_follows_what_loaded() {
    use super::{quiet_for, PIN_FIRST_QUIET, PIN_LOAD_LIMIT, PIN_LOAD_QUIET};
    assert_eq!(quiet_for(false, false), PIN_LOAD_LIMIT);
    assert_eq!(
        quiet_for(true, false),
        PIN_LOAD_LIMIT,
        "change without load"
    );
    assert_eq!(quiet_for(false, true), PIN_FIRST_QUIET);
    assert_eq!(quiet_for(true, true), PIN_LOAD_QUIET);
}

#[test]
fn file_names_its_kind() {
    use matrix_sdk::ruma::events::room::message::{
        FileMessageEventContent, ImageMessageEventContent,
    };
    let mxc = matrix_sdk::ruma::owned_mxc_uri!("mxc://hs/a");
    let mut image = ImageMessageEventContent::plain("a caption".to_owned(), mxc.clone());
    image.filename = Some("photo.jpg".to_owned());
    assert_eq!(
        file_of(&MessageType::Image(image)),
        Some(("photo.jpg".to_owned(), PinFile::Picture))
    );
    let file = FileMessageEventContent::plain("notes.pdf".to_owned(), mxc);
    assert_eq!(
        file_of(&MessageType::File(file)),
        Some(("notes.pdf".to_owned(), PinFile::File))
    );
    assert_eq!(file_of(&MessageType::text_plain("hi")), None);
}

#[async_test]
async fn test_pin_text_is_verbatim() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server.mock_room_state_encryption().plain().mount().await;
    let id = room_id!("!pins:localhost");
    let f = EventFactory::new()
        .room(id)
        .sender(user_id!("@alice:localhost"));
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(id)
                .add_state_event(f.room_pinned_events(vec![owned_event_id!("$pin")])),
        )
        .await;
    let words = "[Join the call](https://meet.example/x)\nat __init__.py";
    let event = f.text_msg(words).event_id(event_id!("$pin")).into_event();
    server.mock_room_event().ok(event).mount().await;
    server
        .mock_room_relations()
        .ok(RoomRelationsResponseTemplate::default())
        .mount()
        .await;

    let pins = pinned(&room).await.expect("the pins");
    assert_eq!(pins.len(), 1);
    assert_eq!(pins[0].text, words);
}

#[async_test]
async fn test_pinless_room_lists_none() {
    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    assert!(pinned(&room).await.expect("the pins").is_empty());
}

// An upgraded room with the pin `$new` and its earlier room with the pin `$old`. Only the room in
// `writable` lets this account change pins.
async fn pinned_pair(server: &MatrixMockServer, target: &RoomId, writable: &RoomId) -> Room {
    let room = crate::test_support::mock_continued_room(server, Some(target)).await;
    server.mock_room_state_encryption().plain().mount().await;
    server
        .mock_room_relations()
        .ok(RoomRelationsResponseTemplate::default())
        .mount()
        .await;
    let client = room.client();
    let own = client.user_id().expect("signed in");
    for (id, pin) in [
        (room_id!("!old:localhost"), owned_event_id!("$old")),
        (room_id!("!next:localhost"), owned_event_id!("$new")),
    ] {
        let f = EventFactory::new().room(id).sender(own);
        let mut content = RoomPowerLevelsEventContent::new(&AuthorizationRules::V1);
        if id == writable {
            content.users.insert(own.to_owned(), 100.into());
        }
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(id)
                    .add_state_event(f.event(content).state_key(""))
                    .add_state_event(f.room_pinned_events(vec![pin.clone()])),
            )
            .await;
        server
            .mock_room_event()
            .room(id)
            .match_event_id()
            .ok(f.text_msg("pinned").event_id(&pin).into_event())
            .mount()
            .await;
    }
    room
}

#[async_test]
async fn test_earlier_pins_keep_own_rights() {
    let next = room_id!("!next:localhost");
    for writable in [room_id!("!old:localhost"), next] {
        let server = MatrixMockServer::new().await;
        let room = pinned_pair(&server, next, writable).await;
        let pins = pinned_with_earlier(&room).await.expect("the pins");
        let found: Vec<_> = pins
            .iter()
            .map(|pin| {
                (
                    pin.event_id.as_str(),
                    pin.earlier_room.as_deref(),
                    pin.can_unpin,
                )
            })
            .collect();
        assert_eq!(
            found,
            [
                ("$old", Some("!old:localhost"), writable != next),
                ("$new", None, writable == next),
            ]
        );
    }
}

#[async_test]
async fn test_unverified_or_left_room_pins_absent() {
    let next = room_id!("!next:localhost");
    let server = MatrixMockServer::new().await;
    let forged = pinned_pair(&server, room_id!("!elsewhere:far.org"), next).await;
    let ids =
        |pins: Vec<PinnedMessage>| pins.into_iter().map(|pin| pin.event_id).collect::<Vec<_>>();
    assert_eq!(
        ids(pinned_with_earlier(&forged).await.expect("pins")),
        ["$new"]
    );

    let server = MatrixMockServer::new().await;
    let room = pinned_pair(&server, next, next).await;
    server
        .sync_room(
            &room.client(),
            matrix_sdk_test::LeftRoomBuilder::new(room_id!("!old:localhost")),
        )
        .await;
    assert_eq!(
        ids(pinned_with_earlier(&room).await.expect("pins")),
        ["$new"]
    );
}

#[async_test]
async fn test_watch_follows_earlier_pins() {
    let next = room_id!("!next:localhost");
    let server = MatrixMockServer::new().await;
    let room = pinned_pair(&server, next, next).await;
    let client = room.client();
    let mut ids = watch_pinned_ids(room);
    let limit = std::time::Duration::from_secs(5);
    for shown in [&["$new"][..], &["$old", "$new"]] {
        let now = tokio::time::timeout(limit, ids.recv())
            .await
            .expect("in time");
        assert_eq!(now.expect("ids"), shown, "own pins come first");
    }

    let old = room_id!("!old:localhost");
    let f = EventFactory::new()
        .room(old)
        .sender(user_id!("@alice:localhost"));
    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(old).add_state_event(f.room_pinned_events(Vec::new())),
        )
        .await;
    let then = tokio::time::timeout(limit, ids.recv())
        .await
        .expect("in time");
    assert_eq!(then.expect("ids"), ["$new"], "unpinned in earlier room");
}
