//! Fetches the `m.reference` relations of a stable poll from `/relations`. matrix-sdk-ui 0.19.1
//! shows no unstable vote or end on a stable start (Element sends them), so this reads them.

use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::room::{IncludeRelations, RelationsOptions};
use matrix_sdk::ruma::api::Direction;
use matrix_sdk::ruma::events::relation::RelationType;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedEventId, OwnedUserId, UInt};
use matrix_sdk::Room;

use crate::matrix::support::{self, Endpoint, Verdict};

const PAGE_LIMIT: u32 = 100;
// Page cap per poll. A poll with more votes counts the newest.
const MAX_PAGES: usize = 5;

#[derive(Debug, Clone)]
pub(crate) struct FetchedRelation {
    pub raw: Raw<AnySyncTimelineEvent>,
    pub encrypted: bool,
    /// The sender can redact others' events in the room, which lets them end a poll.
    pub may_redact: bool,
}

/// Oldest first, at most [`MAX_PAGES`] pages. A missing endpoint or failed request returns what
/// was read.
pub(crate) async fn fetch(room: &Room, poll_id: OwnedEventId) -> Vec<FetchedRelation> {
    let homeserver = room.client().homeserver().to_string();
    if support::not_served(&homeserver, Endpoint::Relations) {
        return Vec::new();
    }
    let mut events: Vec<TimelineEvent> = Vec::new();
    let mut from = None;
    for _ in 0..MAX_PAGES {
        let options = RelationsOptions {
            from: from.take(),
            dir: Direction::Backward,
            limit: Some(UInt::from(PAGE_LIMIT)),
            include_relations: IncludeRelations::RelationsOfType(RelationType::Reference),
            recurse: false,
        };
        match room.relations(poll_id.clone(), options).await {
            Ok(page) => {
                support::record(&homeserver, Endpoint::Relations, Verdict::Served);
                events.extend(page.chunk);
                // The response's `end` token continues in the direction of travel.
                match page.next_batch_token {
                    Some(token) => from = Some(token),
                    None => break,
                }
            }
            Err(matrix_sdk::Error::Http(error)) if support::is_unrecognized(&error) => {
                support::record(&homeserver, Endpoint::Relations, Verdict::NotServed);
                break;
            }
            Err(error) => {
                tracing::warn!(%error, "failed to load poll relations");
                break;
            }
        }
    }
    // Pages come newest first. The tally keeps the later of two votes in one millisecond.
    events.reverse();
    let power = room.power_levels().await.ok();
    mark(events, |sender| {
        power
            .as_ref()
            .is_some_and(|power| power.user_can_redact_event_of_other(sender))
    })
}

fn mark(
    events: Vec<TimelineEvent>,
    may_redact: impl Fn(&OwnedUserId) -> bool,
) -> Vec<FetchedRelation> {
    events
        .into_iter()
        .map(|event| {
            let encrypted = event.encryption_info().is_some();
            let raw = event.into_raw();
            let may_redact = raw
                .get_field::<OwnedUserId>("sender")
                .ok()
                .flatten()
                .is_some_and(|sender| may_redact(&sender));
            FetchedRelation {
                raw,
                encrypted,
                may_redact,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::test_users::{ALICE, BOB};
    use matrix_sdk::test_utils::mocks::{MatrixMockServer, RoomRelationsResponseTemplate};
    use matrix_sdk_test::async_test;
    use matrix_sdk_test::event_factory::EventFactory;

    const ROOM: &str = "!poll:localhost";

    async fn room(server: &MatrixMockServer) -> Room {
        let client = server.client_builder().build().await;
        let room_id = matrix_sdk::ruma::RoomId::parse(ROOM).unwrap();
        server.sync_joined_room(&client, &room_id).await
    }

    fn poll_id() -> OwnedEventId {
        OwnedEventId::try_from("$poll:localhost").unwrap()
    }

    #[async_test]
    async fn test_vote_returns_with_sender() {
        let server = MatrixMockServer::new().await;
        let room = room(&server).await;
        let vote = EventFactory::new()
            .room(matrix_sdk::ruma::RoomId::parse(ROOM).unwrap())
            .poll_response(vec!["yes"], poll_id())
            .sender(*BOB)
            .event_id(matrix_sdk::ruma::event_id!("$vote:localhost"));
        server
            .mock_room_relations()
            .match_target_event(poll_id())
            .ok(RoomRelationsResponseTemplate::default().events(vec![vote]))
            .mock_once()
            .mount()
            .await;
        let fetched = fetch(&room, poll_id()).await;
        assert_eq!(fetched.len(), 1);
        assert!(!fetched[0].encrypted);
        assert!(!fetched[0].may_redact, "no power levels");
        let sender: Option<String> = fetched[0].raw.get_field("sender").unwrap();
        assert_eq!(sender.as_deref(), Some(BOB.as_str()));
    }

    #[async_test]
    async fn test_second_page_votes_oldest_first() {
        let server = MatrixMockServer::new().await;
        let room = room(&server).await;
        let vote = |id: &str| {
            EventFactory::new()
                .room(matrix_sdk::ruma::RoomId::parse(ROOM).unwrap())
                .poll_response(vec!["yes"], poll_id())
                .sender(*BOB)
                .event_id(OwnedEventId::try_from(id).unwrap())
        };
        server
            .mock_room_relations()
            .match_target_event(poll_id())
            .match_from("page2")
            .ok(RoomRelationsResponseTemplate::default().events(vec![vote("$old:localhost")]))
            .mock_once()
            .mount()
            .await;
        server
            .mock_room_relations()
            .match_target_event(poll_id())
            .ok(RoomRelationsResponseTemplate::default()
                .events(vec![vote("$new:localhost")])
                .next_batch("page2"))
            .mock_once()
            .mount()
            .await;
        let fetched = fetch(&room, poll_id()).await;
        let ids: Vec<Option<String>> = fetched
            .iter()
            .map(|relation| relation.raw.get_field("event_id").unwrap())
            .collect();
        assert_eq!(
            ids,
            [
                Some("$old:localhost".to_owned()),
                Some("$new:localhost".to_owned())
            ]
        );
    }

    #[async_test]
    async fn test_no_relations_endpoint_asked_once() {
        let server = MatrixMockServer::new().await;
        let room = room(&server).await;
        server
            .mock_room_relations()
            .error_unrecognized()
            .expect(1)
            .mount()
            .await;
        assert!(fetch(&room, poll_id()).await.is_empty());
        assert!(
            fetch(&room, poll_id()).await.is_empty(),
            "second call sends nothing"
        );
    }

    #[async_test]
    async fn test_failed_request_gives_nothing() {
        let server = MatrixMockServer::new().await;
        let room = room(&server).await;
        server.mock_room_relations().error500().mount().await;
        assert!(fetch(&room, poll_id()).await.is_empty());
    }

    #[test]
    fn mark_checks_power_per_sender() {
        let event = |sender: &str| {
            let raw = Raw::new(&serde_json::json!({
                "type": "org.matrix.msc3381.poll.end",
                "event_id": "$e",
                "sender": sender,
                "origin_server_ts": 1,
                "content": {}
            }))
            .unwrap()
            .cast_unchecked();
            TimelineEvent::from_plaintext(raw)
        };
        let marked = mark(vec![event(ALICE.as_str()), event(BOB.as_str())], |sender| {
            sender.as_str() == ALICE.as_str()
        });
        assert!(marked[0].may_redact);
        assert!(!marked[1].may_redact);
    }
}
