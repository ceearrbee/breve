//! Finds the thread of the message a lone edit (`m.replace`) changes. An edit has no thread
//! relation. Reads the event cache (no request), then the homeserver under a short bound.

use std::time::Duration;

use matrix_sdk::config::RequestConfig;
use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::EventId;
use matrix_sdk::Room;
use serde::Deserialize;

const LOOKUP_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reach {
    /// Reads the event cache only, sends no request, and works offline.
    Cache,
    Homeserver,
}

/// Only a lone edit with no known thread root needs a lookup. An edit doesn't carry its message's
/// thread.
pub(crate) fn needs_lookup(lone_edit: bool, thread_root: Option<&str>) -> bool {
    lone_edit && thread_root.is_none()
}

#[derive(Deserialize)]
struct Content {
    #[serde(rename = "m.relates_to")]
    relates_to: Option<Relation>,
}

#[derive(Deserialize)]
struct Relation {
    rel_type: Option<String>,
    event_id: Option<String>,
}

/// `None` if `event` isn't a thread reply (an edit, a plain reply, a deleted event). Reads the
/// relation as JSON so stickers, polls and encrypted events with a clear relation work like
/// messages.
pub(crate) fn thread_root_of(event: &Raw<AnySyncTimelineEvent>) -> Option<String> {
    let relation = event.get_field::<Content>("content").ok()??.relates_to?;
    if relation.rel_type.as_deref() != Some("m.thread") {
        return None;
    }
    let root = EventId::parse(relation.event_id?).ok()?;
    Some(root.to_string())
}

/// `None` if the message isn't a thread reply or isn't found. The caller keeps its default.
pub(crate) async fn message_thread(room: &Room, event_id: &str, reach: Reach) -> Option<String> {
    message_thread_within(room, event_id, reach, LOOKUP_TIMEOUT).await
}

async fn message_thread_within(
    room: &Room,
    event_id: &str,
    reach: Reach,
    timeout: Duration,
) -> Option<String> {
    let id = EventId::parse(event_id).ok()?;
    let event = match reach {
        Reach::Cache => cached(room, &id).await?,
        Reach::Homeserver => fetched(room, &id, timeout).await?,
    };
    thread_root_of(event.raw())
}

async fn cached(room: &Room, id: &EventId) -> Option<TimelineEvent> {
    let (cache, _drop_handles) = super::room_cache::of(room).await?;
    cache.find_event(id).await.ok()?
}

// Event cache first, then the homeserver. The bound covers the whole read, and the request isn't
// retried beyond the first attempt.
async fn fetched(room: &Room, id: &EventId, timeout: Duration) -> Option<TimelineEvent> {
    let config = RequestConfig::new().timeout(timeout).retry_limit(1);
    match tokio::time::timeout(timeout, room.load_or_fetch_event(id, Some(config))).await {
        Ok(Ok(event)) => Some(event),
        Ok(Err(error)) => {
            tracing::debug!(%error, "failed to read edit event");
            None
        }
        Err(_) => {
            tracing::debug!("reading edit event took too long");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::{event_id, room_id, user_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::{async_test, JoinedRoomBuilder};

    use super::*;
    use crate::matrix::HitTarget;

    fn factory() -> EventFactory {
        EventFactory::new()
            .room(room_id!("!threads:localhost"))
            .sender(user_id!("@alice:localhost"))
    }

    fn reply_in_thread() -> matrix_sdk::deserialized_responses::TimelineEvent {
        factory()
            .text_msg("a reply")
            .event_id(event_id!("$reply"))
            .in_thread(event_id!("$root"), event_id!("$root"))
            .into_event()
    }

    #[test]
    fn edit_without_root_needs_lookup() {
        assert!(needs_lookup(true, None));
        assert!(!needs_lookup(true, Some("$root")), "the thread is known");
        assert!(!needs_lookup(false, None), "own thread");
        assert!(!needs_lookup(false, Some("$root")));
    }

    #[test]
    fn thread_reply_names_root() {
        let event = factory()
            .text_msg("a reply")
            .in_thread(event_id!("$root"), event_id!("$last"))
            .into_raw_sync();
        assert_eq!(thread_root_of(&event).as_deref(), Some("$root"));
    }

    #[test]
    fn plain_reply_edit_no_thread() {
        use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation as Body;

        let f = factory();
        let plain = f.text_msg("plain").into_raw_sync();
        let reply = f
            .text_msg("reply")
            .reply_to(event_id!("$other"))
            .into_raw_sync();
        let edit = f
            .text_msg("* new")
            .edit(event_id!("$reply"), Body::text_plain("new"))
            .into_raw_sync();
        for event in [plain, reply, edit] {
            assert_eq!(thread_root_of(&event), None);
        }
    }

    #[test]
    fn thread_relation_names_root() {
        let raw = |event: serde_json::Value| -> Raw<AnySyncTimelineEvent> {
            Raw::new(&event).expect("raw json").cast_unchecked()
        };
        let thread = |kind: &str, root: &str| {
            raw(serde_json::json!({
                "type": kind, "event_id": "$a", "sender": "@alice:example.org", "origin_server_ts": 1,
                "content": {"m.relates_to": {"rel_type": "m.thread", "event_id": root}}
            }))
        };
        for kind in ["m.sticker", "m.room.encrypted", "m.poll.start"] {
            assert_eq!(
                thread_root_of(&thread(kind, "$root")).as_deref(),
                Some("$root")
            );
        }
        assert_eq!(thread_root_of(&thread("m.room.message", "not an id")), None);
        let deleted = raw(serde_json::json!({
            "type": "m.room.message", "event_id": "$a", "sender": "@alice:example.org",
            "origin_server_ts": 1, "content": {}
        }));
        assert_eq!(thread_root_of(&deleted), None, "deleted: no relation");
    }

    #[test]
    fn original_decides_lone_edit_thread() {
        let reply = factory()
            .text_msg("a reply")
            .in_thread(event_id!("$root"), event_id!("$root"))
            .into_raw_sync();
        let found = thread_root_of(&reply);
        assert_eq!(
            HitTarget::of("!r:example.org", "$reply", found.as_deref()),
            HitTarget::Thread {
                room_id: "!r:example.org",
                root: "$root"
            }
        );
        let plain = factory().text_msg("plain").into_raw_sync();
        let found = thread_root_of(&plain);
        assert_eq!(
            HitTarget::of("!r:example.org", "$plain", found.as_deref()),
            HitTarget::Message {
                room_id: "!r:example.org",
                event_id: "$plain"
            }
        );
    }

    async fn room_of(server: &MatrixMockServer) -> Room {
        let client = server.client_builder().build().await;
        server.mock_room_state_encryption().plain().mount().await;
        server
            .sync_joined_room(&client, room_id!("!threads:localhost"))
            .await
    }

    #[async_test]
    async fn test_homeserver_gives_thread_of_message() {
        let server = MatrixMockServer::new().await;
        let room = room_of(&server).await;
        server
            .mock_room_event()
            .ok(reply_in_thread())
            .expect(1)
            .mount()
            .await;

        let found = message_thread(&room, "$reply", Reach::Homeserver).await;
        assert_eq!(found.as_deref(), Some("$root"));
    }

    #[async_test]
    async fn test_no_thread_gives_none() {
        let server = MatrixMockServer::new().await;
        let room = room_of(&server).await;
        let plain = factory()
            .text_msg("plain")
            .event_id(event_id!("$plain"))
            .into_event();
        server.mock_room_event().ok(plain).mount().await;
        assert_eq!(
            message_thread(&room, "$plain", Reach::Homeserver).await,
            None
        );

        let refused = MatrixMockServer::new().await;
        let room = room_of(&refused).await;
        refused.mock_room_event().error_unrecognized().mount().await;
        assert_eq!(
            message_thread(&room, "$gone", Reach::Homeserver).await,
            None
        );
        assert_eq!(
            message_thread(&room, "not an id", Reach::Homeserver).await,
            None
        );
    }

    #[async_test]
    async fn test_slow_homeserver_not_awaited() {
        let server = MatrixMockServer::new().await;
        let room = room_of(&server).await;
        server
            .mock_room_event()
            .respond_with(wiremock::ResponseTemplate::new(200).set_delay(Duration::from_secs(30)))
            .mount()
            .await;

        let started = std::time::Instant::now();
        let found = message_thread_within(
            &room,
            "$reply",
            Reach::Homeserver,
            Duration::from_millis(150),
        )
        .await;
        assert_eq!(found, None);
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "{:?}",
            started.elapsed()
        );
    }

    #[async_test]
    async fn test_cache_gives_thread_offline() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server.mock_room_state_encryption().plain().mount().await;
        let id = room_id!("!threads:localhost");
        server
            .mock_room_event()
            .ok(reply_in_thread())
            .never()
            .mount()
            .await;
        let room = server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(id).add_timeline_event(
                    factory()
                        .text_msg("a reply")
                        .event_id(event_id!("$reply"))
                        .in_thread(event_id!("$root"), event_id!("$root")),
                ),
            )
            .await;

        let mut found = None;
        for _ in 0..200 {
            found = message_thread(&room, "$reply", Reach::Cache).await;
            if found.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(found.as_deref(), Some("$root"));
        assert_eq!(message_thread(&room, "$absent", Reach::Cache).await, None);
    }
}
