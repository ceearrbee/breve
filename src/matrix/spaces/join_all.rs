//! Joins the unjoined rooms of a space one at a time, paced by `bulk`, reporting a count per step.
//! It also leaves a space's joined rooms for Leave Space ([`leave_all`]).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use matrix_sdk::ruma::{OwnedRoomId, OwnedServerName};
use matrix_sdk::Room;
use tokio::sync::mpsc::UnboundedSender;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct JoinCount {
    pub joined: usize,
    pub failed: usize,
    pub total: usize,
}

pub(crate) type ChildJoin = (OwnedRoomId, Vec<OwnedServerName>);

/// Sends the count on `progress` after each join, and a set `stop` ends the walk.
pub(crate) async fn join_all(
    space: Room,
    rooms: Vec<ChildJoin>,
    progress: UnboundedSender<JoinCount>,
    stop: Arc<AtomicBool>,
) -> JoinCount {
    let mut count = JoinCount {
        total: rooms.len(),
        ..JoinCount::default()
    };
    for room in rooms {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let space = space.clone();
        let mut join = |(room, via): ChildJoin| {
            let space = space.clone();
            async move {
                super::join_space_child(&space, &room, &via)
                    .await
                    .map_err(|error| super::super::bulk::Retry::of(&error))
            }
        };
        // A stop ends a retry wait (up to 30 s) but never a join in progress, which the homeserver
        // can still complete.
        let Some(worked) =
            super::super::bulk::paced_one(room, super::super::bulk::PACING, &mut join, Some(&stop))
                .await
        else {
            break;
        };
        if worked {
            count.joined += 1;
        } else {
            count.failed += 1;
        }
        let _ = progress.send(count);
    }
    count
}

pub(crate) async fn leave_all(rooms: Vec<Room>) -> Vec<OwnedRoomId> {
    let ids: Vec<OwnedRoomId> = rooms.iter().map(|room| room.room_id().to_owned()).collect();
    let outcomes =
        super::super::bulk::paced_outcomes(rooms, super::super::bulk::PACING, |room| async move {
            room.leave()
                .await
                .map_err(|error| super::super::bulk::Retry::of(&error))
        })
        .await;
    ids.into_iter()
        .zip(outcomes)
        .filter_map(|(id, went)| went.then_some(id))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[matrix_sdk_test::async_test]
    async fn test_hierarchy_servers_reach_join() {
        use wiremock::matchers::{method, path_regex};
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        let space = crate::test_support::mock_joined_room(
            &server,
            matrix_sdk::ruma::room_id!("!space:localhost"),
        )
        .await;
        wiremock::Mock::given(method("POST"))
            .and(path_regex("/join/"))
            .and(|request: &wiremock::Request| request.url.as_str().contains("remote.org"))
            .respond_with(
                wiremock::ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"room_id": "!a:localhost"})),
            )
            .expect(1)
            .mount(server.server())
            .await;
        let (progress, _rx) = tokio::sync::mpsc::unbounded_channel();
        let via = vec![matrix_sdk::ruma::owned_server_name!("remote.org")];
        let rooms = vec![(matrix_sdk::ruma::owned_room_id!("!a:localhost"), via)];
        let count = join_all(space, rooms, progress, Arc::default()).await;
        assert_eq!(count.joined, 1);
    }

    #[matrix_sdk_test::async_test]
    async fn test_stop_ends_walk() {
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        let space = crate::test_support::mock_joined_room(
            &server,
            matrix_sdk::ruma::room_id!("!space:localhost"),
        )
        .await;
        let (progress, _rx) = tokio::sync::mpsc::unbounded_channel();
        let stop = Arc::new(AtomicBool::new(true));
        let rooms = vec![(matrix_sdk::ruma::owned_room_id!("!a:localhost"), Vec::new())];
        let count = join_all(space, rooms, progress, stop).await;
        assert_eq!(
            count,
            JoinCount {
                joined: 0,
                failed: 0,
                total: 1
            }
        );
    }

    #[matrix_sdk_test::async_test]
    async fn test_stop_ends_wait_of_retry() {
        use wiremock::matchers::{method, path_regex};
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        let space = crate::test_support::mock_joined_room(
            &server,
            matrix_sdk::ruma::room_id!("!space:localhost"),
        )
        .await;
        wiremock::Mock::given(method("POST"))
            .and(path_regex("/join/"))
            .respond_with(wiremock::ResponseTemplate::new(429).set_body_json(
                serde_json::json!({"errcode": "M_LIMIT_EXCEEDED", "retry_after_ms": 30_000}),
            ))
            .mount(server.server())
            .await;
        let (progress, _rx) = tokio::sync::mpsc::unbounded_channel();
        let stop = Arc::new(AtomicBool::new(false));
        let later = stop.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            later.store(true, Ordering::Relaxed);
        });
        let rooms = vec![(matrix_sdk::ruma::owned_room_id!("!a:localhost"), Vec::new())];
        let count = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            join_all(space, rooms, progress, stop),
        )
        .await
        .expect("the stop ends the wait");
        assert_eq!(count.joined + count.failed, 0);
    }

    #[matrix_sdk_test::async_test]
    async fn test_stop_lets_running_join_finish() {
        use wiremock::matchers::{method, path_regex};
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        let space = crate::test_support::mock_joined_room(
            &server,
            matrix_sdk::ruma::room_id!("!space:localhost"),
        )
        .await;
        wiremock::Mock::given(method("POST"))
            .and(path_regex("/join/"))
            .respond_with(
                wiremock::ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"room_id": "!a:localhost"}))
                    .set_delay(std::time::Duration::from_millis(600)),
            )
            .mount(server.server())
            .await;
        let (progress, _rx) = tokio::sync::mpsc::unbounded_channel();
        let stop = Arc::new(AtomicBool::new(false));
        let later = stop.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            later.store(true, Ordering::Relaxed);
        });
        let rooms = vec![
            (matrix_sdk::ruma::owned_room_id!("!a:localhost"), Vec::new()),
            (matrix_sdk::ruma::owned_room_id!("!b:localhost"), Vec::new()),
        ];
        let count = join_all(space, rooms, progress, stop).await;
        assert_eq!(count.joined, 1, "in-flight join counted");
        assert_eq!(count.failed, 0, "next room skipped");
    }
}
