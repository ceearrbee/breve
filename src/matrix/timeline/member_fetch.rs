//! Fetches members for senders that lazy loading left nameless, at most once an hour per room.
//! A full fetch makes the SDK rotate the room key, and a limited sync marks the list missing.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use matrix_sdk::ruma::{OwnedRoomId, RoomId};
use matrix_sdk::Room;

// Larger rooms skip the fetch, so their senders keep the names lazy loading brings.
const LIMIT: u64 = 5_000;
const GAP: Duration = Duration::from_hours(1);

static FETCHED: crate::support::session_scope::Scoped<HashMap<OwnedRoomId, Instant>> =
    crate::support::session_scope::Scoped::new(HashMap::new);

/// Whether to fetch `room`'s member list on this open. A `true` records the fetch.
pub(super) fn claim(room: &Room) -> bool {
    let mut fetched = FETCHED.lock();
    claim_in(
        &mut fetched,
        room.room_id().to_owned(),
        room.are_members_synced(),
        room.joined_members_count(),
        Instant::now(),
    )
}

// On drop, releases the room's claim if no member list arrived (the SDK swallows `sync_members`
// failures and a close aborts the fetch). The next open then retries. A late drop spares the
// next session.
struct Settle {
    room: Room,
    generation: u64,
}

impl Drop for Settle {
    fn drop(&mut self) {
        if let Some(mut fetched) = FETCHED.lock_in(self.generation) {
            settle_in(
                &mut fetched,
                self.room.room_id(),
                self.room.are_members_synced(),
            );
        }
    }
}

/// The guard is created before the first poll. Aborting a task that never ran still settles the
/// claim.
pub(super) fn settled(
    room: Room,
    fetch: impl std::future::Future<Output = ()> + Send + 'static,
) -> impl std::future::Future<Output = ()> + Send + 'static {
    let settle = Settle {
        room,
        generation: crate::support::session_scope::generation(),
    };
    async move {
        fetch.await;
        drop(settle);
    }
}

fn settle_in(fetched: &mut HashMap<OwnedRoomId, Instant>, room: &RoomId, synced: bool) {
    if !synced {
        fetched.remove(room);
    }
}

// A count of 0 means the room's summary hasn't arrived and the size is unknown.
fn claim_in(
    fetched: &mut HashMap<OwnedRoomId, Instant>,
    room: OwnedRoomId,
    synced: bool,
    joined: u64,
    now: Instant,
) -> bool {
    let recent = fetched
        .get(&room)
        .is_some_and(|at| now.duration_since(*at) < GAP);
    let due = !synced && !recent && (1..=LIMIT).contains(&joined);
    if due {
        fetched.insert(room, now);
    }
    due
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::ruma::owned_room_id;
    use matrix_sdk_test::async_test;

    #[test]
    fn only_sized_room_fetches_members() {
        let now = Instant::now();
        let mut fetched = HashMap::new();
        let mut claim = |n: u8, synced, joined| {
            let room = OwnedRoomId::try_from(format!("!r{n}:hs")).expect("a room ID");
            claim_in(&mut fetched, room, synced, joined, now)
        };
        assert!(!claim(0, false, 0));
        assert!(claim(1, false, 1));
        assert!(claim(2, false, LIMIT));
        assert!(!claim(3, false, LIMIT + 1));
        assert!(!claim(4, true, 2));
    }

    #[test]
    fn member_fetch_once_per_hour() {
        let start = Instant::now();
        let mut fetched = HashMap::new();
        let room = owned_room_id!("!r:example.org");
        assert!(claim_in(&mut fetched, room.clone(), false, 10, start));
        let soon = start + Duration::from_secs(60);
        assert!(
            !claim_in(&mut fetched, room.clone(), false, 10, soon),
            "a second open"
        );
        let later = start + GAP + Duration::from_secs(1);
        assert!(claim_in(&mut fetched, room, false, 10, later));
    }

    #[test]
    fn empty_member_fetch_can_rerun() {
        let now = Instant::now();
        let mut fetched = HashMap::new();
        let room = owned_room_id!("!r:example.org");
        assert!(claim_in(&mut fetched, room.clone(), false, 10, now));
        settle_in(&mut fetched, &room, false);
        assert!(claim_in(&mut fetched, room.clone(), false, 10, now));
        settle_in(&mut fetched, &room, true);
        assert!(
            !claim_in(&mut fetched, room, false, 10, now),
            "list fetch counts"
        );
    }

    #[async_test]
    async fn test_late_drop_spares_next_claim() {
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let id = owned_room_id!("!late:localhost");
        let room = server.sync_joined_room(&client, &id).await;
        let old = settled(room, std::future::pending());
        crate::support::session_scope::advance();
        FETCHED.lock().insert(id.clone(), Instant::now());
        drop(old);
        assert!(FETCHED.lock().contains_key(&id), "new claim kept");
    }

    #[async_test]
    async fn test_unrun_fetch_drop_ends_claim() {
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let id = owned_room_id!("!members:localhost");
        let room = server.sync_joined_room(&client, &id).await;
        assert!(!room.are_members_synced());
        FETCHED.lock().insert(id.clone(), Instant::now());

        drop(settled(room, std::future::pending()));
        assert!(!FETCHED.lock().contains_key(&id), "claim lasts an hour");
    }
}
