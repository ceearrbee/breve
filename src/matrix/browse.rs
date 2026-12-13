//! Pages one room's `/messages` backward for Search and History with no search word. Loads are
//! bounded for the rate limit, and member-search loads pause between requests.

use std::collections::HashSet;

use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::ruma::api::client::filter::RoomEventFilter;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::Room;

use super::archive::{
    collapse, group_deleted, listed_of, room_events_of, ArchiveEntry, Listed, RoomEventEntry,
};
use super::history::page_back;
use super::search::{classify, SearchError};

const REQUEST_LIMIT: u32 = 100;

const WANTED: usize = 50;

const MAX_REQUESTS: u16 = 4;

// Request cap for a member-event search load. The homeserver returns only member events, which
// makes each request read far back. The next load starts on its own
// (`search_history::session`), and Stop keeps earlier loads.
const MEMBER_MAX_REQUESTS: u16 = 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Who {
    Anyone,
    Sender(OwnedUserId),
    /// Messages the user sent plus each room event about them, whoever sent it (such as a
    /// moderator's removal). `members_only` limits it to member events.
    Involving {
        user: OwnedUserId,
        members_only: bool,
    },
}

impl Who {
    fn user(&self) -> Option<&str> {
        match self {
            Self::Anyone => None,
            Self::Sender(user) | Self::Involving { user, .. } => Some(user.as_str()),
        }
    }
}

fn request_cap(who: &Who) -> u16 {
    match who {
        Who::Involving {
            members_only: true, ..
        } => MEMBER_MAX_REQUESTS,
        _ => MAX_REQUESTS,
    }
}

fn stops_at_wanted(who: &Who) -> bool {
    !matches!(
        who,
        Who::Involving {
            members_only: true,
            ..
        }
    )
}

/// A message and its edit can arrive in separate requests, so each load collapses everything again.
#[derive(Clone, Debug, Default)]
pub(crate) struct BrowseRead {
    listed: Vec<Listed>,
    events: Vec<RoomEventEntry>,
    listed_ids: HashSet<String>,
    event_ids: HashSet<String>,
}

impl BrowseRead {
    #[cfg(test)]
    fn keep(&mut self, sender: Option<&str>, chunk: &[TimelineEvent]) {
        let who = match sender.and_then(|id| OwnedUserId::try_from(id).ok()) {
            Some(user) => Who::Sender(user),
            None => Who::Anyone,
        };
        self.keep_for(&who, chunk);
    }

    // Reruns the sender filter, which a homeserver may ignore.
    fn keep_for(&mut self, who: &Who, chunk: &[TimelineEvent]) {
        let user = who.user();
        let of_sender = |id: &str| user.is_none_or(|user| user == id);
        let about = |event: &RoomEventEntry| {
            of_sender(&event.sender)
                || (matches!(who, Who::Involving { .. }) && user == Some(event.state_key.as_str()))
        };
        for listed in chunk.iter().filter_map(|event| listed_of(event.raw())) {
            if of_sender(listed.sender()) && self.listed_ids.insert(listed.event_id().to_owned()) {
                self.listed.push(listed);
            }
        }
        for event in room_events_of(chunk.iter().map(TimelineEvent::raw)) {
            if about(&event) && self.event_ids.insert(event.event_id.clone()) {
                self.events.push(event);
            }
        }
    }

    fn rows(&self, relations_kept: bool) -> (Vec<ArchiveEntry>, Vec<RoomEventEntry>) {
        (
            group_deleted(collapse(self.listed.iter().cloned()), relations_kept),
            self.events.clone(),
        )
    }
}

#[derive(Debug, Default)]
pub(crate) struct BrowsePage {
    /// Every message loaded so far. Each load replaces it. A later request can bring an edit.
    pub entries: Vec<ArchiveEntry>,
    pub events: Vec<RoomEventEntry>,
    pub next: Option<String>,
    pub read: BrowseRead,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DateStart {
    /// Token before the first event at or after the date; `None` means the newest.
    pub token: Option<String>,
    /// The homeserver couldn't find the date (no endpoint, or the request failed). The load
    /// starts at the newest.
    pub missed: bool,
}

pub(crate) async fn token_before(room: &Room, until_ms: u64) -> DateStart {
    let missed = DateStart {
        token: None,
        missed: true,
    };
    let id = match super::event_at(room, until_ms).await {
        super::JumpResult::Event(id) => id,
        super::JumpResult::NoEvent => return DateStart::default(),
        super::JumpResult::Unsupported | super::JumpResult::Failed => return missed,
    };
    let Ok(id) = matrix_sdk::ruma::OwnedEventId::try_from(id) else {
        return missed;
    };
    let context = room
        // Lazy-load members. Only the token is needed.
        .event_with_context(&id, true, matrix_sdk::ruma::UInt::MIN, None)
        .await;
    match context {
        Ok(context) if context.prev_batch_token.is_some() => DateStart {
            token: context.prev_batch_token,
            missed: false,
        },
        Ok(_) => missed,
        Err(error) => {
            tracing::debug!(%error, "starting history load at newest event");
            missed
        }
    }
}

// Whether the newest event of `chunk` is older than `since_ms`, which means the load is past
// the From date. `/messages` is in graph order, so one old-dated event doesn't end it.
fn reaches_before(chunk: &[TimelineEvent], since_ms: u64) -> bool {
    chunk
        .iter()
        .filter_map(|event| {
            event
                .raw()
                .get_field::<u64>("origin_server_ts")
                .ok()
                .flatten()
        })
        .max()
        .is_some_and(|newest| newest < since_ms)
}

/// Loads history of `room` older than token `from` (the newest if none), filtered by `who`,
/// stopping at `since_ms`. Runs on the SDK runtime.
pub(crate) async fn browse(
    room: &Room,
    who: Who,
    from: Option<String>,
    mut read: BrowseRead,
    since_ms: Option<u64>,
    scan: &super::search_progress::ScanProgress,
) -> Result<BrowsePage, SearchError> {
    let mut next = from;
    let before = row_count(&read);
    for request in 0..request_cap(&who) {
        let history = match page_back(room, next.clone(), REQUEST_LIMIT, filter_of(&who)).await {
            Ok(history) => history,
            // Requests already loaded stay, and the next load retries from the failed token.
            Err(error) if request > 0 => {
                tracing::warn!(%error, "failed to load history page");
                break;
            }
            Err(matrix_sdk::Error::Http(http)) => return Err(classify(&http)),
            Err(_) => {
                return Err(SearchError {
                    no_answer: false,
                    code: None,
                })
            }
        };
        read.keep_for(&who, &history.chunk);
        scan.note(&chunk_times(&history.chunk));
        if history.next.is_none() {
            scan.reached_start();
        }
        next = history.next;
        if since_ms.is_some_and(|since| reaches_before(&history.chunk, since)) {
            next = None;
        }
        if next.is_none() || (stops_at_wanted(&who) && row_count(&read) >= before + WANTED) {
            break;
        }
    }
    let (entries, events) = read.rows(super::redaction::relations_kept(room.version().as_ref()));
    Ok(BrowsePage {
        entries,
        events,
        next,
        read,
    })
}

fn chunk_times(chunk: &[TimelineEvent]) -> Vec<u64> {
    chunk
        .iter()
        .map(|event| {
            event
                .raw()
                .get_field::<u64>("origin_server_ts")
                .ok()
                .flatten()
                .unwrap_or(0)
        })
        .collect()
}

fn row_count(read: &BrowseRead) -> usize {
    read.listed.len() + read.events.len()
}

#[cfg(test)]
fn filter(sender: Option<&OwnedUserId>) -> RoomEventFilter {
    filter_of(&sender.map_or(Who::Anyone, |sender| Who::Sender(sender.clone())))
}

// A removal's sender is the moderator, and a search about a user sets no sender filter.
fn filter_of(who: &Who) -> RoomEventFilter {
    let mut filter = RoomEventFilter::default();
    match who {
        Who::Anyone => {}
        Who::Sender(user) => filter.senders = Some(vec![user.clone()]),
        Who::Involving { members_only, .. } => {
            if *members_only {
                filter.types = Some(vec!["m.room.member".to_owned()]);
            }
        }
    }
    filter
}

#[cfg(test)]
mod tests {
    use crate::support::test_users::{ALICE, BOB};
    use matrix_sdk::ruma::room_id;
    use matrix_sdk::test_utils::mocks::{MatrixMockServer, RoomMessagesResponseTemplate};
    use matrix_sdk_test::async_test;
    use matrix_sdk_test::event_factory::EventFactory;

    use super::*;

    #[test]
    fn member_search_filters_member_events() {
        let ana = BOB.to_owned();
        let members = filter_of(&Who::Involving {
            user: ana.clone(),
            members_only: true,
        });
        assert_eq!(members.senders, None);
        assert_eq!(members.types, Some(vec!["m.room.member".to_owned()]));
        let all = filter_of(&Who::Involving {
            user: ana.clone(),
            members_only: false,
        });
        assert_eq!(all.senders, None);
        assert_eq!(all.types, None);
        assert_eq!(
            filter_of(&Who::Sender(ana.clone())).senders,
            Some(vec![ana])
        );
        assert_eq!(filter_of(&Who::Anyone).senders, None);
    }

    #[test]
    fn member_search_reads_far_back() {
        let ana = BOB.to_owned();
        let members = Who::Involving {
            user: ana.clone(),
            members_only: true,
        };
        // Member-search loads are short; Stop keeps earlier loads.
        assert_eq!(request_cap(&members), MEMBER_MAX_REQUESTS);
        assert!(request_cap(&members) > MAX_REQUESTS);
        assert!(!stops_at_wanted(&members));
        assert_eq!(request_cap(&Who::Sender(ana)), MAX_REQUESTS);
        assert!(stops_at_wanted(&Who::Anyone));
    }

    #[test]
    fn involving_search_collects_person_events() {
        use matrix_sdk::ruma::events::room::member::MembershipState;
        let f = EventFactory::new().room(room_id!("!room:localhost"));
        let chunk = vec![
            f.member(*BOB)
                .sender(*ALICE)
                .membership(MembershipState::Leave)
                .previous(MembershipState::Join)
                .event_id(matrix_sdk::ruma::event_id!("$kick"))
                .into_event(),
            f.member(*ALICE)
                .membership(MembershipState::Join)
                .event_id(matrix_sdk::ruma::event_id!("$join"))
                .into_event(),
            f.text_msg("of bob")
                .sender(*BOB)
                .event_id(matrix_sdk::ruma::event_id!("$msg"))
                .into_event(),
        ];
        let mut read = BrowseRead::default();
        read.keep_for(
            &Who::Involving {
                user: BOB.to_owned(),
                members_only: false,
            },
            &chunk,
        );
        let ids: Vec<&str> = read.events.iter().map(|e| e.event_id.as_str()).collect();
        assert_eq!(ids, ["$kick"]);
        assert_eq!(read.listed.len(), 1, "own message kept");
    }

    #[test]
    fn filter_names_person_or_nobody() {
        assert_eq!(filter(None).senders, None);
        assert_eq!(
            filter(Some(&BOB.to_owned())).senders,
            Some(vec![BOB.to_owned()])
        );
        assert_eq!(filter(None).types, None, "room events come too");
    }

    #[test]
    fn load_past_date_ends_history() {
        let f = EventFactory::new().room(room_id!("!room:localhost"));
        let at = |ts: u64| {
            f.text_msg("x")
                .sender(*BOB)
                .server_ts(matrix_sdk::ruma::MilliSecondsSinceUnixEpoch(
                    matrix_sdk::ruma::UInt::new(ts).expect("a time"),
                ))
                .into_event()
        };
        let chunk = vec![at(3_000), at(2_000)];
        assert!(!reaches_before(&chunk, 3_000), "the From day passes");
        assert!(reaches_before(&chunk, 3_001));
        assert!(!reaches_before(&[], 5_000));
    }

    #[test]
    fn old_event_does_not_end_loading() {
        let f = EventFactory::new().room(room_id!("!room:localhost"));
        let at = |ts: u64| {
            f.text_msg("x")
                .sender(*BOB)
                .server_ts(matrix_sdk::ruma::MilliSecondsSinceUnixEpoch(
                    matrix_sdk::ruma::UInt::new(ts).expect("a time"),
                ))
                .into_event()
        };
        let chunk = vec![at(9_000), at(1_000), at(8_000)];
        assert!(!reaches_before(&chunk, 5_000), "newest after From");
        assert!(reaches_before(&chunk, 9_001), "chunk all older");
    }

    #[async_test]
    async fn test_load_starts_at_to_date() {
        use wiremock::matchers::{method, path_regex};
        use wiremock::{Mock, ResponseTemplate};
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id!("!to:localhost")).await;
        Mock::given(method("GET"))
            .and(path_regex(r"/timestamp_to_event$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "event_id": "$at:localhost",
                "origin_server_ts": 5_000,
            })))
            .mount(server.server())
            .await;
        Mock::given(method("GET"))
            .and(path_regex(r"/context/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "start": "t-before",
                "end": "t-after",
                "events_before": [],
                "events_after": [],
                "state": [],
            })))
            .mount(server.server())
            .await;
        let start = token_before(&room, 5_000).await;
        assert_eq!(start.token.as_deref(), Some("t-before"));
        assert!(!start.missed);
    }

    async fn start_when(status: u16, errcode: &str) -> DateStart {
        use wiremock::matchers::{method, path_regex};
        use wiremock::{Mock, ResponseTemplate};
        let server = MatrixMockServer::new().await;
        let room =
            crate::test_support::mock_joined_room(&server, room_id!("!none:localhost")).await;
        Mock::given(method("GET"))
            .and(path_regex(r"/timestamp_to_event$"))
            .respond_with(
                ResponseTemplate::new(status).set_body_json(serde_json::json!({
                    "errcode": errcode,
                    "error": "x",
                })),
            )
            .mount(server.server())
            .await;
        token_before(&room, 5_000).await
    }

    #[async_test]
    async fn test_missing_to_date_starts_newest() {
        let start = start_when(404, "M_NOT_FOUND").await;
        assert_eq!(start.token, None);
        assert!(!start.missed, "all before To");
    }

    #[async_test]
    async fn test_unreachable_to_date_is_missed() {
        let unsupported = start_when(400, "M_UNRECOGNIZED").await;
        assert_eq!(unsupported.token, None);
        assert!(unsupported.missed);
        let failed = start_when(500, "M_UNKNOWN").await;
        assert_eq!(failed.token, None);
        assert!(failed.missed);
    }

    #[test]
    fn event_read_twice_held_once() {
        let f = EventFactory::new().room(room_id!("!room:localhost"));
        let chunk = vec![
            f.text_msg("one")
                .sender(*BOB)
                .event_id(matrix_sdk::ruma::event_id!("$1"))
                .into_event(),
            f.text_msg("two")
                .sender(*ALICE)
                .event_id(matrix_sdk::ruma::event_id!("$2"))
                .into_event(),
        ];
        let mut read = BrowseRead::default();
        read.keep(None, &chunk);
        read.keep(None, &chunk);
        assert_eq!(row_count(&read), 2);
        let mut bob = BrowseRead::default();
        bob.keep(Some(BOB.as_str()), &chunk);
        assert_eq!(row_count(&bob), 1);
        bob.keep(None, &chunk);
        assert_eq!(row_count(&bob), 2);
    }

    #[async_test]
    async fn test_browse_filters_to_sender() {
        let room_id = room_id!("!room:localhost");
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id).await;
        let f = EventFactory::new().room(room_id);
        let chunk = vec![
            f.text_msg("of bob").sender(*BOB).into_raw_timeline(),
            f.text_msg("of alice").sender(*ALICE).into_raw_timeline(),
        ];
        server
            .mock_room_messages()
            .ok(RoomMessagesResponseTemplate::default().events(chunk))
            .mount()
            .await;

        let page = browse(
            &room,
            Who::Sender(BOB.to_owned()),
            None,
            BrowseRead::default(),
            None,
            &crate::matrix::search_progress::ScanProgress::default(),
        )
        .await
        .expect("a page");
        let bodies: Vec<&str> = page.entries.iter().map(|e| e.body.as_str()).collect();
        assert_eq!(bodies, ["of bob"]);
        assert!(page.next.is_none());
    }

    #[async_test]
    async fn test_load_records_progress() {
        let room_id = room_id!("!far:localhost");
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id).await;
        let f = EventFactory::new().room(room_id);
        let at = |ts: u64| {
            f.text_msg("x")
                .sender(*BOB)
                .server_ts(matrix_sdk::ruma::MilliSecondsSinceUnixEpoch(
                    matrix_sdk::ruma::UInt::new(ts).expect("a time"),
                ))
                .into_raw_timeline()
        };
        server
            .mock_room_messages()
            .ok(RoomMessagesResponseTemplate::default().events(vec![at(9_000), at(4_000)]))
            .mount()
            .await;
        let scan = crate::matrix::search_progress::ScanProgress::default();
        browse(&room, Who::Anyone, None, BrowseRead::default(), None, &scan)
            .await
            .expect("a page");
        let reach = scan.snapshot().expect("a reach");
        assert_eq!(reach.oldest_ms, 4_000);
        assert_eq!(reach.events, 2);
        assert!(reach.at_start, "no end token: start");
    }

    #[async_test]
    async fn test_failed_request_returns_loaded_page() {
        let room_id = room_id!("!room:localhost");
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id).await;
        let f = EventFactory::new().room(room_id);
        server
            .mock_room_messages()
            .match_from("older")
            .error500()
            .mount()
            .await;
        server
            .mock_room_messages()
            .ok(RoomMessagesResponseTemplate::default()
                .events(vec![f.text_msg("kept").sender(*BOB).into_raw_timeline()])
                .end_token("older"))
            .mount()
            .await;

        let page = browse(
            &room,
            Who::Anyone,
            None,
            BrowseRead::default(),
            None,
            &crate::matrix::search_progress::ScanProgress::default(),
        )
        .await
        .expect("the page that loaded");
        let bodies: Vec<&str> = page.entries.iter().map(|e| e.body.as_str()).collect();
        assert_eq!(bodies, ["kept"]);
        assert_eq!(page.next.as_deref(), Some("older"));
    }
}
