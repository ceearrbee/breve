use crate::support::test_users::{ALICE, BOB};
use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation;
use matrix_sdk::ruma::{event_id, room_id, TransactionId};
use matrix_sdk::test_utils::mocks::{MatrixMockServer, RoomRelationsResponseTemplate};
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_test::{async_test, LeftRoomBuilder};
use serde_json::{json, Value};
use wiremock::ResponseTemplate;

use super::*;

fn event_json(event_id: &str, sender: &str, ts: u64, content: Value) -> Value {
    let mut event = json!({
        "type": "m.room.message",
        "event_id": event_id,
        "sender": sender,
        "origin_server_ts": ts,
    });
    event["content"] = content;
    event
}

fn message(event_id: &str, sender: &str, ts: u64, content: Value) -> OriginalSyncRoomMessageEvent {
    serde_json::from_value(event_json(event_id, sender, ts, content)).expect("a message event")
}

fn text(event_id: &str, sender: &str, body: &str) -> OriginalSyncRoomMessageEvent {
    message(
        event_id,
        sender,
        1,
        json!({ "msgtype": "m.text", "body": body }),
    )
}

fn edit(
    event_id: &str,
    target: &str,
    sender: &str,
    ts: u64,
    body: &str,
) -> OriginalSyncRoomMessageEvent {
    message(
        event_id,
        sender,
        ts,
        json!({
            "msgtype": "m.text",
            "body": format!("* {body}"),
            "m.new_content": { "msgtype": "m.text", "body": body },
            "m.relates_to": { "rel_type": "m.replace", "event_id": target },
        }),
    )
}

const ME: &str = "@alice:localhost";

fn ids<const N: usize>(rooms: [&str; N]) -> Vec<(String, OwnedTransactionId)> {
    rooms
        .iter()
        .map(|room| ((*room).to_owned(), TransactionId::new()))
        .collect()
}

// The author name is escaped in the HTML body.
#[test]
fn action_forwards_text_with_author() {
    let original = message(
        "$a",
        ME,
        1,
        json!({ "msgtype": "m.emote", "body": "waves" }),
    );
    let content = forward_content(&original, &[]);
    assert!(matches!(content.msgtype, MessageType::Emote(_)));
    let MessageType::Text(text) = named_action(content.msgtype, "Ana") else {
        panic!("the action goes as text");
    };
    assert_eq!(text.body, "* Ana waves");
    assert!(text.formatted.is_none());
}

#[test]
fn formatted_action_gets_same_lead() {
    let original = message(
        "$a",
        ME,
        1,
        json!({
            "msgtype": "m.emote",
            "body": "runs",
            "format": "org.matrix.custom.html",
            "formatted_body": "<b>runs</b>",
        }),
    );
    let content = forward_content(&original, &[]);
    let MessageType::Text(text) = named_action(content.msgtype, "A&B <i>") else {
        panic!("the action goes as text");
    };
    assert_eq!(text.body, "* A&B <i> runs");
    let html = text.formatted.expect("html").body;
    assert_eq!(html, "* A&amp;B &lt;i&gt; <b>runs</b>");
}

#[test]
fn edited_action_forwards_new_words() {
    let original = message(
        "$a",
        ME,
        1,
        json!({ "msgtype": "m.emote", "body": "waves" }),
    );
    let edits = [message(
        "$e",
        ME,
        5,
        json!({
            "msgtype": "m.emote",
            "body": "* bows",
            "m.new_content": { "msgtype": "m.emote", "body": "bows" },
            "m.relates_to": { "rel_type": "m.replace", "event_id": "$a" },
        }),
    )];
    let content = forward_content(&original, &edits);
    let MessageType::Text(text) = named_action(content.msgtype, "Ana") else {
        panic!("the action goes as text");
    };
    assert_eq!(text.body, "* Ana bows");
}

#[test]
fn plain_text_and_notice_unchanged() {
    let text = named_action(MessageType::text_plain("hello"), "Ana");
    assert!(matches!(&text, MessageType::Text(t) if t.body == "hello"));
    let notice = named_action(MessageType::notice_plain("hello"), "Ana");
    assert!(matches!(&notice, MessageType::Notice(n) if n.body == "hello"));
}

#[test]
fn unedited_message_forwards_own_text() {
    let content = forward_content(&text("$a", ME, "hello"), &[]);
    assert_eq!(content.body(), "hello");
    assert!(content.relates_to.is_none());
}

#[test]
fn forward_sends_text_after_edit() {
    let original = text("$a", ME, "first draft");
    let edits = [
        edit("$e1", "$a", ME, 10, "second draft"),
        edit("$e2", "$a", ME, 30, "[removed]"),
        edit("$e0", "$a", ME, 20, "third draft"),
    ];
    let content = forward_content(&original, &edits);
    assert_eq!(content.body(), "[removed]");
    assert!(content.relates_to.is_none(), "edit relation dropped");
}

#[test]
fn tied_edits_take_larger_id() {
    let original = text("$a", ME, "one");
    let edits = [
        edit("$b", "$a", ME, 10, "second"),
        edit("$c", "$a", ME, 10, "third"),
        edit("$a1", "$a", ME, 10, "first"),
    ];
    assert_eq!(forward_content(&original, &edits).body(), "third");
}

#[test]
fn forged_edit_not_forwarded() {
    let original = text("$a", ME, "mine");
    let edits = [edit("$e", "$a", "@bob:localhost", 10, "forged")];
    assert_eq!(forward_content(&original, &edits).body(), "mine");
}

#[test]
fn edit_of_other_message_ignored() {
    let original = text("$a", ME, "mine");
    let edits = [edit("$e", "$other", ME, 10, "elsewhere")];
    assert_eq!(forward_content(&original, &edits).body(), "mine");
}

#[test]
fn type_changing_edit_counts() {
    let original = text("$a", ME, "mine");
    let edits = [message(
        "$e",
        ME,
        10,
        json!({
            "msgtype": "m.notice",
            "body": "* notice",
            "m.new_content": { "msgtype": "m.notice", "body": "notice" },
            "m.relates_to": { "rel_type": "m.replace", "event_id": "$a" },
        }),
    )];
    let content = forward_content(&original, &edits);
    assert_eq!(content.body(), "notice");
    assert!(matches!(content.msgtype, MessageType::Notice(_)));
}

#[test]
fn edit_that_homeserver_bundles_counts() {
    let mut value = event_json(
        "$a",
        ME,
        1,
        json!({ "msgtype": "m.text", "body": "before" }),
    );
    value["unsigned"] = json!({
        "m.relations": { "m.replace": event_json(
            "$e",
            ME,
            5,
            json!({
                "msgtype": "m.text",
                "body": "* after",
                "m.new_content": { "msgtype": "m.text", "body": "after" },
                "m.relates_to": { "rel_type": "m.replace", "event_id": "$a" },
            }),
        ) }
    });
    let original: OriginalSyncRoomMessageEvent = serde_json::from_value(value).expect("event");
    assert_eq!(forward_content(&original, &[]).body(), "after");
}

#[test]
fn forward_names_nobody() {
    let original = message(
        "$a",
        ME,
        1,
        json!({
            "msgtype": "m.text",
            "body": "hi @bob",
            "m.mentions": { "user_ids": ["@bob:localhost"], "room": true },
        }),
    );
    let content = forward_content(&original, &[]);
    let mentions = content.mentions.expect("an empty m.mentions stays");
    assert!(mentions.user_ids.is_empty());
    assert!(!mentions.room);
}

#[test]
fn reply_forward_drops_quoted_lines() {
    let original = message(
        "$a",
        ME,
        1,
        json!({
            "msgtype": "m.text",
            "body": "> <@bob:localhost> the question\n\nthe answer",
            "format": "org.matrix.custom.html",
            "formatted_body": "<mx-reply><blockquote>the question</blockquote></mx-reply>the answer",
            "m.relates_to": { "m.in_reply_to": { "event_id": "$q" } },
        }),
    );
    let content = forward_content(&original, &[]);
    assert_eq!(content.body(), "the answer");
    let MessageType::Text(text) = &content.msgtype else {
        panic!("a text message");
    };
    let html = text.formatted.as_ref().expect("html").body.clone();
    assert!(
        !html.contains("mx-reply") && !html.contains("question"),
        "{html}"
    );
    assert!(html.contains("the answer"));
}

#[test]
fn non_reply_quote_stays() {
    let original = text("$a", ME, "> <@bob:localhost> said so\n\nand I agree");
    assert!(forward_content(&original, &[])
        .body()
        .starts_with("> <@bob:localhost>"));
}

async fn forwarding_client(
    server: &MatrixMockServer,
) -> (Client, &'static RoomId, &'static RoomId) {
    let client = server.client_builder().build().await;
    server.mock_room_state_encryption().plain().mount().await;
    let (source, target) = (room_id!("!source:localhost"), room_id!("!target:localhost"));
    server.sync_joined_room(&client, source).await;
    server.sync_joined_room(&client, target).await;
    (client, source, target)
}

#[async_test]
async fn test_forward_sends_edited_text() {
    let server = MatrixMockServer::new().await;
    let (client, source, target) = forwarding_client(&server).await;
    let factory = EventFactory::new().room(source).sender(*ALICE);
    let original = factory
        .text_msg("first draft")
        .event_id(event_id!("$a"))
        .into_event();
    server.mock_room_event().ok(original).mount().await;
    let edit = factory
        .text_msg("* final draft")
        .edit(
            event_id!("$a"),
            RoomMessageEventContentWithoutRelation::text_plain("final draft"),
        )
        .event_id(event_id!("$e"))
        .into_raw_timeline();
    server
        .mock_room_relations()
        .ok(RoomRelationsResponseTemplate::default().events(vec![edit]))
        .mount()
        .await;
    server
        .mock_room_send()
        .ok(event_id!("$sent"))
        .mock_once()
        .mount()
        .await;

    assert_eq!(
        forward_message(&client, source.as_str(), "$a", &ids([target.as_str()])).await,
        Ok(vec![true])
    );

    let sent = server
        .server()
        .received_requests()
        .await
        .unwrap_or_default()
        .into_iter()
        .find(|request| request.url.path().contains("/send/"))
        .expect("a send");
    let body: Value = serde_json::from_slice(&sent.body).expect("json");
    assert_eq!(body["body"], "final draft");
    assert!(body.get("m.relates_to").is_none(), "{body}");
    assert!(sent.url.path().contains("!target"), "sent to target");
}

#[async_test]
async fn test_forward_sends_action_as_text() {
    let server = MatrixMockServer::new().await;
    let (client, source, target) = forwarding_client(&server).await;
    let original = EventFactory::new()
        .room(source)
        .sender(*ALICE)
        .emote("waves")
        .event_id(event_id!("$a"))
        .into_event();
    server.mock_room_event().ok(original).mount().await;
    server
        .mock_room_relations()
        .ok(RoomRelationsResponseTemplate::default())
        .mount()
        .await;
    server
        .mock_room_send()
        .ok(event_id!("$sent"))
        .mock_once()
        .mount()
        .await;

    assert_eq!(
        forward_message(&client, source.as_str(), "$a", &ids([target.as_str()])).await,
        Ok(vec![true])
    );

    let sent = server
        .server()
        .received_requests()
        .await
        .unwrap_or_default()
        .into_iter()
        .find(|request| request.url.path().contains("/send/"))
        .expect("a send");
    let body: Value = serde_json::from_slice(&sent.body).expect("json");
    assert_eq!(body["msgtype"], "m.text", "{body}");
    // The store holds no member. The author falls back to the source event's user ID (Alice).
    assert_eq!(
        body["body"],
        format!("* {} waves", ALICE.as_str()),
        "{body}"
    );
}

#[async_test]
async fn test_unreadable_edits_send_nothing() {
    let server = MatrixMockServer::new().await;
    let (client, source, target) = forwarding_client(&server).await;
    let factory = EventFactory::new().room(source).sender(*BOB);
    let original = factory
        .text_msg("first words")
        .event_id(event_id!("$a"))
        .into_event();
    server.mock_room_event().ok(original).mount().await;
    server.mock_room_relations().error500().mount().await;
    server
        .mock_room_send()
        .ok(event_id!("$sent"))
        .expect(0)
        .mount()
        .await;

    assert_eq!(
        forward_message(&client, source.as_str(), "$a", &ids([target.as_str()])).await,
        Err(Unreadable)
    );
}

#[async_test]
async fn test_forward_missing_room_fails_alone() {
    let server = MatrixMockServer::new().await;
    let (client, source, target) = forwarding_client(&server).await;
    let other = room_id!("!other:localhost");
    server.sync_joined_room(&client, other).await;
    let original = EventFactory::new()
        .room(source)
        .sender(*ALICE)
        .text_msg("to many")
        .event_id(event_id!("$a"))
        .into_event();
    server
        .mock_room_event()
        .ok(original)
        .expect(1)
        .mount()
        .await;
    server
        .mock_room_relations()
        .ok(RoomRelationsResponseTemplate::default())
        .expect(1)
        .mount()
        .await;
    server.mock_room_send().ok(event_id!("$sent")).mount().await;

    let targets = ids([target.as_str(), "!missing:localhost", other.as_str()]);
    let worked = forward_message(&client, source.as_str(), "$a", &targets).await;

    assert_eq!(worked, Ok(vec![true, false, true]));
    let sends: Vec<String> = server
        .server()
        .received_requests()
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|request| request.url.path().contains("/send/"))
        .map(|request| request.url.path().to_owned())
        .collect();
    assert_eq!(sends.len(), 2, "{sends:?}");
    assert!(
        sends.iter().any(|path| path.contains("!target")),
        "{sends:?}"
    );
    assert!(
        sends.iter().any(|path| path.contains("!other")),
        "{sends:?}"
    );
}

#[async_test]
async fn test_unreadable_message_fails_all_targets() {
    let server = MatrixMockServer::new().await;
    let (client, source, target) = forwarding_client(&server).await;
    server.mock_room_event().error500().mount().await;
    server
        .mock_room_send()
        .ok(event_id!("$sent"))
        .expect(0)
        .mount()
        .await;

    let targets = ids([target.as_str(), "!other:localhost"]);
    let worked = forward_message(&client, source.as_str(), "$a", &targets).await;

    assert_eq!(worked, Err(Unreadable));
}

async fn mount_source(server: &MatrixMockServer, source: &RoomId) {
    let original = EventFactory::new()
        .room(source)
        .sender(*ALICE)
        .text_msg("once")
        .event_id(event_id!("$a"))
        .into_event();
    server.mock_room_event().ok(original).mount().await;
    server
        .mock_room_relations()
        .ok(RoomRelationsResponseTemplate::default())
        .mount()
        .await;
}

async fn send_paths(server: &MatrixMockServer) -> Vec<String> {
    server
        .server()
        .received_requests()
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|request| request.url.path().contains("/send/"))
        .map(|request| request.url.path().to_owned())
        .collect()
}

// The first send reached the homeserver but its response was lost.
#[async_test]
async fn test_lost_response_retry_reuses_id() {
    let server = MatrixMockServer::new().await;
    let (client, source, target) = forwarding_client(&server).await;
    mount_source(&server, source).await;
    server
        .mock_room_send()
        .respond_with(ResponseTemplate::new(200).set_body_string("not json"))
        .mock_once()
        .mount()
        .await;
    server.mock_room_send().ok(event_id!("$sent")).mount().await;

    let worked = forward_message(&client, source.as_str(), "$a", &ids([target.as_str()])).await;

    assert_eq!(worked, Ok(vec![true]));
    let sends = send_paths(&server).await;
    assert!(sends.len() >= 2, "{sends:?}");
    assert!(sends.iter().all(|path| *path == sends[0]), "{sends:?}");
}

#[async_test]
async fn test_each_target_gets_its_own_id() {
    let server = MatrixMockServer::new().await;
    let (client, source, target) = forwarding_client(&server).await;
    let other = room_id!("!other:localhost");
    server.sync_joined_room(&client, other).await;
    mount_source(&server, source).await;
    server.mock_room_send().ok(event_id!("$sent")).mount().await;

    let targets = ids([target.as_str(), other.as_str()]);
    let worked = forward_message(&client, source.as_str(), "$a", &targets).await;

    assert_eq!(worked, Ok(vec![true, true]));
    let sends = send_paths(&server).await;
    assert_eq!(sends.len(), 2, "{sends:?}");
    for (room, txn) in &targets {
        let local = room.trim_start_matches('!').split(':').next().unwrap_or("");
        let path = sends
            .iter()
            .find(|path| path.split("/send/").next().unwrap_or("").contains(local))
            .expect("a send to the room");
        assert!(path.ends_with(txn.as_str()), "{path} {txn}");
    }
    assert_ne!(targets[0].1, targets[1].1);
}

#[async_test]
async fn test_repeat_reuses_id_fresh_list_differs() {
    let server = MatrixMockServer::new().await;
    let (client, source, target) = forwarding_client(&server).await;
    mount_source(&server, source).await;
    server.mock_room_send().ok(event_id!("$sent")).mount().await;

    let held = ids([target.as_str()]);
    for _ in 0..2 {
        let worked = forward_message(&client, source.as_str(), "$a", &held).await;
        assert_eq!(worked, Ok(vec![true]));
    }
    let fresh = ids([target.as_str()]);
    let worked = forward_message(&client, source.as_str(), "$a", &fresh).await;
    assert_eq!(worked, Ok(vec![true]));

    let sends = send_paths(&server).await;
    assert_eq!(sends.len(), 3, "{sends:?}");
    assert_eq!(sends[0], sends[1], "the same ID again");
    assert!(sends[0].ends_with(held[0].1.as_str()), "{sends:?}");
    assert_ne!(sends[1], sends[2], "new list, new ID");
    assert!(sends[2].ends_with(fresh[0].1.as_str()), "{sends:?}");
}

#[async_test]
async fn test_left_room_fails_at_once() {
    let server = MatrixMockServer::new().await;
    let (client, source, _target) = forwarding_client(&server).await;
    let left = room_id!("!left:localhost");
    server.sync_joined_room(&client, left).await;
    server.sync_room(&client, LeftRoomBuilder::new(left)).await;
    mount_source(&server, source).await;
    server
        .mock_room_send()
        .ok(event_id!("$sent"))
        .expect(0)
        .mount()
        .await;

    let worked = tokio::time::timeout(
        std::time::Duration::from_millis(900),
        forward_message(&client, source.as_str(), "$a", &ids([left.as_str()])),
    )
    .await
    .expect("no wait for another attempt");

    assert_eq!(worked, Ok(vec![false]));
}

#[async_test]
async fn test_no_target_sends_nothing() {
    let server = MatrixMockServer::new().await;
    let (client, source, _target) = forwarding_client(&server).await;
    let original = EventFactory::new()
        .room(source)
        .sender(*ALICE)
        .text_msg("to nobody")
        .event_id(event_id!("$a"))
        .into_event();
    server.mock_room_event().ok(original).mount().await;
    server
        .mock_room_relations()
        .ok(RoomRelationsResponseTemplate::default())
        .mount()
        .await;
    server
        .mock_room_send()
        .ok(event_id!("$sent"))
        .expect(0)
        .mount()
        .await;

    assert_eq!(
        forward_message(&client, source.as_str(), "$a", &[]).await,
        Ok(vec![])
    );
}
