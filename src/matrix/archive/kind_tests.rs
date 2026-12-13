//! Row kinds for the Kind filter of Search and History.

use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::serde::Raw;

use super::{entries_of, ArchiveEntry};
use crate::domain::message_kind::Kind;

fn message(id: &str, ts: u64, content: &serde_json::Value) -> Raw<AnySyncTimelineEvent> {
    Raw::new(&serde_json::json!({
        "type": "m.room.message",
        "event_id": id,
        "sender": "@alice:example.org",
        "origin_server_ts": ts,
        "content": content,
    }))
    .expect("raw json")
    .cast_unchecked()
}

fn kinds(entries: &[ArchiveEntry]) -> Vec<Kind> {
    entries.iter().map(|entry| entry.kind).collect()
}

#[test]
fn each_message_type_has_kind() {
    let entries = entries_of(&[
        message(
            "$t",
            1,
            &serde_json::json!({"msgtype": "m.text", "body": "hi"}),
        ),
        message(
            "$l",
            2,
            &serde_json::json!({"msgtype": "m.text", "body": "see https://example.org"}),
        ),
        message(
            "$i",
            3,
            &serde_json::json!({"msgtype": "m.image", "body": "a.png", "url": "mxc://hs/a"}),
        ),
        message(
            "$v",
            4,
            &serde_json::json!({"msgtype": "m.video", "body": "a.mp4", "url": "mxc://hs/v"}),
        ),
        message(
            "$f",
            5,
            &serde_json::json!({"msgtype": "m.file", "body": "a.pdf", "url": "mxc://hs/f"}),
        ),
        message(
            "$a",
            6,
            &serde_json::json!({"msgtype": "m.audio", "body": "a.ogg", "url": "mxc://hs/s"}),
        ),
    ]);
    assert_eq!(
        kinds(&entries),
        [
            Kind::Message,
            Kind::Link,
            Kind::Media,
            Kind::Media,
            Kind::File,
            Kind::File
        ]
    );
}

#[test]
fn edit_brings_its_kind() {
    let entries = entries_of(&[
        message(
            "$m",
            1,
            &serde_json::json!({"msgtype": "m.text", "body": "soon"}),
        ),
        message(
            "$e",
            2,
            &serde_json::json!({
                "msgtype": "m.text",
                "body": "* https://example.org",
                "m.new_content": {"msgtype": "m.text", "body": "https://example.org"},
                "m.relates_to": {"rel_type": "m.replace", "event_id": "$m"},
            }),
        ),
    ]);
    assert_eq!(kinds(&entries), [Kind::Link]);
}

#[test]
fn unknown_type_is_message() {
    let sealed: Raw<AnySyncTimelineEvent> = Raw::new(&serde_json::json!({
        "type": "m.room.encrypted",
        "event_id": "$utd",
        "sender": "@alice:example.org",
        "origin_server_ts": 100,
        "content": {
            "algorithm": "m.megolm.v1.aes-sha2",
            "ciphertext": "AwgAEpABhetEzzZzyYrxtEVUtQ",
            "sender_key": "sender-key",
            "device_id": "DEVICE",
            "session_id": "session"
        }
    }))
    .expect("raw json")
    .cast_unchecked();
    assert_eq!(kinds(&entries_of(&[sealed])), [Kind::Message]);
}
