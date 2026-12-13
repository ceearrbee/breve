//! One user's messages in a room, paged backward with an envelope sender filter (works in
//! encrypted rooms). Homeservers can ignore it, so each event is rechecked. Loads are bounded.

use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::ruma::api::client::filter::RoomEventFilter;
use matrix_sdk::ruma::{RoomId, UserId};
use matrix_sdk::Room;

use super::archive::{collapse, listed_of, Listed};
use super::history::page_back;
use super::search::{classify, SearchError, SearchHit};

const REQUEST_LIMIT: u32 = 50;

// Target messages per load. The user asks for the next load.
const WANTED: usize = 20;

// Requests per load. A cap keeps one load inside the homeserver's rate limits.
const MAX_REQUESTS: u8 = 4;

/// Events read across the loads of one list. A message and its edit can arrive in separate
/// requests, so each load re-collapses all of them.
#[derive(Clone, Debug, Default)]
pub(crate) struct UserEvents(Vec<Listed>);

impl UserEvents {
    fn keep(&mut self, user: &UserId, chunk: &[TimelineEvent]) {
        for listed in chunk.iter().filter_map(|event| listed_of(event.raw())) {
            let held = self
                .0
                .iter()
                .any(|kept| kept.event_id() == listed.event_id());
            if listed.sender() == user.as_str() && !held {
                self.0.push(listed);
            }
        }
    }

    fn hits(&self, room_id: &RoomId) -> Vec<SearchHit> {
        collapse(self.0.iter().cloned())
            .into_iter()
            .filter(|entry| {
                entry.body_state == super::archive::BodyState::Readable && !entry.body.is_empty()
            })
            .map(|entry| SearchHit {
                room_id: room_id.to_string(),
                event_id: entry.event_id,
                sender: entry.sender,
                body: entry.body,
                timestamp_ms: entry.timestamp_ms,
                edited_ms: entry.edited_ms,
                action: entry.action,
                thread_root: entry.thread_root,
                lone_edit: entry.lone_edit,
                kind: entry.kind,
                ..SearchHit::default()
            })
            .collect()
    }
}

#[derive(Debug, Default)]
pub(crate) struct UserMessagePage {
    /// All messages loaded so far, newest first. Replaces the previous list: a later request can
    /// bring an edit or redaction.
    pub hits: Vec<SearchHit>,
    pub next: Option<String>,
    pub read: UserEvents,
}

pub(crate) async fn load(
    room: &Room,
    user: &UserId,
    from: Option<String>,
    mut read: UserEvents,
) -> Result<UserMessagePage, SearchError> {
    let mut next = from;
    let mut hits = read.hits(room.room_id());
    let before = hits.len();
    for _ in 0..MAX_REQUESTS {
        let history = page_back(room, next.take(), REQUEST_LIMIT, sender_filter(user))
            .await
            .map_err(|error| match error {
                matrix_sdk::Error::Http(http) => classify(&http),
                _ => SearchError {
                    no_answer: false,
                    code: None,
                },
            })?;
        read.keep(user, &history.chunk);
        hits = read.hits(room.room_id());
        next = history.next;
        if next.is_none() || hits.len() >= before + WANTED {
            break;
        }
    }
    Ok(UserMessagePage { hits, next, read })
}

fn sender_filter(user: &UserId) -> RoomEventFilter {
    let mut filter = RoomEventFilter::default();
    filter.senders = Some(vec![user.to_owned()]);
    filter.types = Some(vec![
        "m.room.message".to_owned(),
        "m.room.encrypted".to_owned(),
    ]);
    filter
}

#[cfg(test)]
mod tests {
    use crate::support::test_users::{ALICE, BOB};
    use matrix_sdk::ruma::{room_id, user_id};
    use matrix_sdk::test_utils::mocks::{MatrixMockServer, RoomMessagesResponseTemplate};
    use matrix_sdk_test::async_test;
    use matrix_sdk_test::event_factory::EventFactory;

    use super::*;

    fn events(
        room: &RoomId,
    ) -> (
        Vec<matrix_sdk::ruma::serde::Raw<matrix_sdk::ruma::events::AnyTimelineEvent>>,
        EventFactory,
    ) {
        let f = EventFactory::new().room(room);
        let chunk = vec![
            f.text_msg("newest of bob")
                .sender(*BOB)
                .event_id(matrix_sdk::ruma::event_id!("$b2"))
                .into_raw_timeline(),
            f.text_msg("of alice")
                .sender(*ALICE)
                .event_id(matrix_sdk::ruma::event_id!("$a1"))
                .into_raw_timeline(),
            f.text_msg("oldest of bob")
                .sender(*BOB)
                .event_id(matrix_sdk::ruma::event_id!("$b1"))
                .into_raw_timeline(),
        ];
        (chunk, f)
    }

    #[test]
    fn sender_filter_has_user_types() {
        let filter = sender_filter(user_id!("@bob:example.org"));
        assert_eq!(
            filter.senders,
            Some(vec![user_id!("@bob:example.org").to_owned()])
        );
        let types = filter.types.expect("types");
        assert!(types.contains(&"m.room.message".to_owned()));
        assert!(types.contains(&"m.room.encrypted".to_owned()));
    }

    #[async_test]
    async fn test_load_marks_action() {
        let room_id = room_id!("!room:localhost");
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id).await;
        let f = EventFactory::new().room(room_id).sender(*BOB);
        let chunk = vec![
            f.emote("waves").into_raw_timeline(),
            f.text_msg("hello").into_raw_timeline(),
        ];
        server
            .mock_room_messages()
            .ok(RoomMessagesResponseTemplate::default().events(chunk))
            .mount()
            .await;

        let page = load(&room, &BOB, None, UserEvents::default())
            .await
            .expect("a page");
        let actions: Vec<bool> = page.hits.iter().map(|hit| hit.action).collect();
        assert_eq!(actions, [true, false]);
    }

    #[async_test]
    async fn test_load_collapses_edit_into_message() {
        use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation;

        let room_id = room_id!("!room:localhost");
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id).await;
        let f = EventFactory::new().room(room_id).sender(*BOB);
        // `/messages` returns newest first when paging backward.
        let chunk = vec![
            f.text_msg("* new words")
                .edit(
                    matrix_sdk::ruma::event_id!("$b1"),
                    RoomMessageEventContentWithoutRelation::text_plain("new words"),
                )
                .server_ts(200u64)
                .into_raw_timeline(),
            f.text_msg("old words")
                .event_id(matrix_sdk::ruma::event_id!("$b1"))
                .server_ts(100u64)
                .into_raw_timeline(),
        ];
        server
            .mock_room_messages()
            .ok(RoomMessagesResponseTemplate::default().events(chunk))
            .mount()
            .await;

        let page = load(&room, &BOB, None, UserEvents::default())
            .await
            .expect("a page");
        assert_eq!(page.hits.len(), 1, "{:?}", page.hits);
        assert_eq!(page.hits[0].event_id, "$b1");
        assert_eq!(page.hits[0].body, "new words");
        assert_eq!(page.hits[0].timestamp_ms, 100);
    }

    // An edit whose message is on an older page keeps a row under its message's event ID.
    #[async_test]
    async fn test_orphan_edit_listed_alone() {
        use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation;

        let room_id = room_id!("!room:localhost");
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id).await;
        let f = EventFactory::new().room(room_id).sender(*BOB);
        let chunk = vec![f
            .text_msg("* new words")
            .edit(
                matrix_sdk::ruma::event_id!("$older"),
                RoomMessageEventContentWithoutRelation::text_plain("new words"),
            )
            .event_id(matrix_sdk::ruma::event_id!("$fix"))
            .server_ts(200u64)
            .into_raw_timeline()];
        server
            .mock_room_messages()
            .ok(RoomMessagesResponseTemplate::default().events(chunk))
            .mount()
            .await;

        let page = load(&room, &BOB, None, UserEvents::default())
            .await
            .expect("a page");
        assert_eq!(page.hits.len(), 1, "{:?}", page.hits);
        assert_eq!(page.hits[0].event_id, "$older");
        assert_eq!(page.hits[0].body, "new words");
        assert_eq!(page.hits[0].timestamp_ms, 200);
        assert!(page.hits[0].lone_edit, "lone edit flagged");
    }

    async fn mount_two_answers(server: &MatrixMockServer, first: Vec<Raw>, second: Vec<Raw>) {
        // The first matching mock answers. The narrow one comes first.
        server
            .mock_room_messages()
            .match_from("t1")
            .ok(RoomMessagesResponseTemplate::default().events(second))
            .mount()
            .await;
        server
            .mock_room_messages()
            .ok(RoomMessagesResponseTemplate::default()
                .end_token("t1")
                .events(first))
            .mount()
            .await;
    }

    type Raw = matrix_sdk::ruma::serde::Raw<matrix_sdk::ruma::events::AnyTimelineEvent>;

    // Enough messages to fill one load's quota. It stops after one request.
    fn filler(f: &EventFactory) -> Vec<Raw> {
        (0..WANTED)
            .map(|n| {
                f.text_msg(format!("filler {n}"))
                    .server_ts(1_000 + n as u64)
                    .into_raw_timeline()
            })
            .collect()
    }

    #[async_test]
    async fn test_edit_message_across_pages_merge() {
        use matrix_sdk::ruma::event_id;
        use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation as Content;

        let room_id = room_id!("!room:localhost");
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id).await;
        let f = EventFactory::new().room(room_id).sender(*BOB);
        let edit = |words: &str, id: &matrix_sdk::ruma::EventId, ts: u64| {
            f.text_msg(format!("* {words}"))
                .edit(event_id!("$m"), Content::text_plain(words))
                .event_id(id)
                .server_ts(ts)
                .into_raw_timeline()
        };
        let original = f
            .text_msg("old")
            .event_id(event_id!("$m"))
            .server_ts(100u64)
            .into_raw_timeline();
        mount_two_answers(
            &server,
            vec![edit("newest", event_id!("$e2"), 300)],
            vec![edit("middle", event_id!("$e1"), 200), original],
        )
        .await;

        let page = load(&room, &BOB, None, UserEvents::default())
            .await
            .expect("a page");
        assert_eq!(page.hits.len(), 1, "{:?}", page.hits);
        assert_eq!(page.hits[0].event_id, "$m");
        assert_eq!(page.hits[0].body, "newest");
        assert_eq!(page.hits[0].timestamp_ms, 100);
        assert!(!page.hits[0].lone_edit, "message present, not lone");
        assert_eq!(page.next, None);
    }

    // After a later load brings the message, its row replaces the edit's row.
    #[async_test]
    async fn test_older_load_merges_prior_rows() {
        use matrix_sdk::ruma::event_id;
        use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation as Content;

        let room_id = room_id!("!room:localhost");
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id).await;
        let f = EventFactory::new().room(room_id).sender(*BOB);
        let edit = f
            .text_msg("* newest")
            .edit(event_id!("$m"), Content::text_plain("newest"))
            .event_id(event_id!("$e"))
            .server_ts(300u64)
            .into_raw_timeline();
        let original = f
            .text_msg("old")
            .event_id(event_id!("$m"))
            .server_ts(100u64)
            .into_raw_timeline();
        let mut first = filler(&f);
        first.insert(0, edit);
        mount_two_answers(&server, first, vec![original]).await;

        let before = load(&room, &BOB, None, UserEvents::default())
            .await
            .expect("a page");
        assert_eq!(before.next.as_deref(), Some("t1"));
        let row = before.hits.iter().find(|hit| hit.event_id == "$m");
        assert_eq!(
            row.map(|hit| hit.timestamp_ms),
            Some(300),
            "the edit, so far"
        );

        let after = load(&room, &BOB, before.next, before.read)
            .await
            .expect("a page");
        assert_eq!(after.hits.len(), WANTED + 1, "no duplicate row");
        let rows: Vec<_> = after
            .hits
            .iter()
            .filter(|hit| hit.event_id == "$m")
            .collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (rows[0].body.as_str(), rows[0].timestamp_ms),
            ("newest", 100)
        );
    }

    // A message redacted in a later request stays empty. An earlier edit doesn't restore it, and
    // its row goes.
    #[async_test]
    async fn test_redacted_older_message_hides_edit() {
        use matrix_sdk::ruma::event_id;
        use matrix_sdk::ruma::events::room::message::{
            RedactedRoomMessageEventContent, RoomMessageEventContentWithoutRelation as Content,
        };

        let room_id = room_id!("!room:localhost");
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id).await;
        let f = EventFactory::new().room(room_id).sender(*BOB);
        let edit = f
            .text_msg("* secret")
            .edit(event_id!("$gone"), Content::text_plain("secret"))
            .event_id(event_id!("$e"))
            .server_ts(300u64)
            .into_raw_timeline();
        let gone = f
            .redacted(*BOB, RedactedRoomMessageEventContent::new())
            .event_id(event_id!("$gone"))
            .server_ts(100u64)
            .into_raw_timeline();
        let mut first = filler(&f);
        first.insert(0, edit);
        mount_two_answers(&server, first, vec![gone]).await;

        let before = load(&room, &BOB, None, UserEvents::default())
            .await
            .expect("a page");
        assert!(before.hits.iter().any(|hit| hit.body == "secret"));

        let after = load(&room, &BOB, before.next, before.read)
            .await
            .expect("a page");
        assert_eq!(after.hits.len(), WANTED);
        assert!(after.hits.iter().all(|hit| hit.body != "secret"));
    }

    #[async_test]
    async fn test_load_names_thread_of_reply() {
        use crate::matrix::search::HitTarget;
        use matrix_sdk::ruma::event_id;

        let room_id = room_id!("!room:localhost");
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id).await;
        let f = EventFactory::new().room(room_id).sender(*BOB);
        let chunk = vec![
            f.text_msg("in the thread")
                .in_thread(event_id!("$root"), event_id!("$root"))
                .event_id(event_id!("$reply"))
                .into_raw_timeline(),
            f.text_msg("in the room")
                .event_id(event_id!("$plain"))
                .into_raw_timeline(),
        ];
        server
            .mock_room_messages()
            .ok(RoomMessagesResponseTemplate::default().events(chunk))
            .mount()
            .await;

        let page = load(&room, &BOB, None, UserEvents::default())
            .await
            .expect("a page");
        assert_eq!(page.hits.len(), 2, "{:?}", page.hits);
        assert_eq!(
            page.hits[0].opens(),
            HitTarget::Thread {
                room_id: "!room:localhost",
                root: "$root"
            }
        );
        assert!(matches!(page.hits[1].opens(), HitTarget::Message { .. }));
    }

    #[async_test]
    async fn test_load_lists_person_newest_first() {
        let room_id = room_id!("!room:localhost");
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id).await;
        let (chunk, _) = events(room_id);
        server
            .mock_room_messages()
            .ok(RoomMessagesResponseTemplate::default().events(chunk))
            .mount()
            .await;

        let page = load(&room, &BOB, None, UserEvents::default())
            .await
            .expect("a page");
        let ids: Vec<&str> = page.hits.iter().map(|hit| hit.event_id.as_str()).collect();
        assert_eq!(ids, ["$b2", "$b1"]);
        assert!(page.hits.iter().all(|hit| hit.sender == BOB.as_str()));
        assert_eq!(page.hits[0].body, "newest of bob");
        assert_eq!(page.hits[0].room_id, "!room:localhost");
        assert_eq!(page.next, None, "no older history");
    }

    #[async_test]
    async fn test_full_load_returns_older_token() {
        let room_id = room_id!("!room:localhost");
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id).await;
        let f = EventFactory::new().room(room_id);
        let chunk: Vec<_> = (0..WANTED + 5)
            .map(|n| {
                f.text_msg(format!("message {n}"))
                    .sender(*BOB)
                    .into_raw_timeline()
            })
            .collect();
        server
            .mock_room_messages()
            .ok(RoomMessagesResponseTemplate::default()
                .end_token("older")
                .events(chunk))
            .expect(1)
            .mount()
            .await;

        let page = load(&room, &BOB, None, UserEvents::default())
            .await
            .expect("a page");
        assert_eq!(page.hits.len(), WANTED + 5);
        assert_eq!(page.next.as_deref(), Some("older"));
    }

    #[async_test]
    async fn test_stuck_token_stops_load() {
        let room_id = room_id!("!room:localhost");
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id).await;
        let (chunk, _) = events(room_id);
        server
            .mock_room_messages()
            .ok(RoomMessagesResponseTemplate::default()
                .end_token("stuck")
                .events(chunk))
            .expect(2)
            .mount()
            .await;

        let page = load(&room, &BOB, None, UserEvents::default())
            .await
            .expect("a page");
        assert_eq!(page.next, None);
        assert_eq!(page.hits.len(), 2, "no duplicate row");
    }

    #[async_test]
    async fn test_homeserver_that_refuses_is_error() {
        let room_id = room_id!("!room:localhost");
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id).await;
        // No mock is mounted, so the homeserver answers 404.
        let error = load(&room, &BOB, None, UserEvents::default())
            .await
            .expect_err("no page");
        assert!(!error.no_answer);
    }
}
