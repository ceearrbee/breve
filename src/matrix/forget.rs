//! Declines an invite with the raw leave request and forgets a left room. `Room::leave` turns a 403
//! into success, but the caller needs the raw 403 or 404 to drop a stale invite.

use matrix_sdk::ruma::api::client::membership::leave_room;
use matrix_sdk::Room;

/// The caller decides which error means the invite is gone.
pub(crate) async fn decline_invite(room: &Room) -> Result<(), matrix_sdk::Error> {
    let request = leave_room::v3::Request::new(room.room_id().to_owned());
    room.client().send(request).await?;
    Ok(())
}

/// Forgets on the homeserver, in `m.direct`, the store and the event cache.
/// SDK 0.20 clears only this room's cache (#7467).
pub(crate) async fn forget_left_room(room: &Room) -> Result<(), matrix_sdk::Error> {
    forgotten(room.forget().await)
}

// `Room::forget` clears the event cache last. A cache error leaves the forget in effect, and the
// stale cache clears later.
fn forgotten(result: Result<(), matrix_sdk::Error>) -> Result<(), matrix_sdk::Error> {
    match result {
        Err(matrix_sdk::Error::EventCache(error)) => {
            tracing::warn!(%error, "forgotten room's events stay in cache");
            Ok(())
        }
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use crate::support::test_users::ALICE;
    use matrix_sdk::ruma::{event_id, room_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::{InvitedRoomBuilder, JoinedRoomBuilder, LeftRoomBuilder};

    use crate::test_support::on_app_runtime;

    #[test]
    fn failed_cache_clear_is_forgotten() {
        use matrix_sdk::event_cache::EventCacheError;
        let cache = matrix_sdk::Error::EventCache(Box::new(EventCacheError::ClientDropped));
        assert!(super::forgotten(Err(cache)).is_ok());
        assert!(super::forgotten(Err(matrix_sdk::Error::InsufficientData)).is_err());
        assert!(super::forgotten(Ok(())).is_ok());
    }

    async fn cached_room(
        server: &MatrixMockServer,
        client: &matrix_sdk::Client,
    ) -> matrix_sdk::event_cache::RoomEventCache {
        let kept = room_id!("!kept:localhost");
        let message = EventFactory::new()
            .text_msg("hello")
            .sender(*ALICE)
            .event_id(event_id!("$hello"))
            .room(kept);
        let joined = server
            .sync_room(
                client,
                JoinedRoomBuilder::new(kept).add_timeline_event(message),
            )
            .await;
        let (cache, handles) = crate::matrix::room_cache::of(&joined)
            .await
            .expect("the cache");
        std::mem::forget(handles);
        for _ in 0..200 {
            if !cache.events().await.expect("events").is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(cache.events().await.expect("events").len(), 1);
        cache
    }

    #[test]
    fn decline_leaves_other_cache_alone() {
        on_app_runtime(async {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            let cache = cached_room(&server, &client).await;
            let invited = server
                .sync_room(
                    &client,
                    InvitedRoomBuilder::new(room_id!("!invite:localhost")),
                )
                .await;
            server
                .mock_room_leave()
                .ok(invited.room_id())
                .mock_once()
                .mount()
                .await;
            server.mock_room_forget().ok().expect(0).mount().await;

            super::decline_invite(&invited).await.expect("a decline");
            assert_eq!(cache.events().await.expect("events").len(), 1);
        });
    }

    #[test]
    fn forget_removes_only_that_room() {
        on_app_runtime(async {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            let cache = cached_room(&server, &client).await;
            let gone = room_id!("!gone:localhost");
            let left = server.sync_room(&client, LeftRoomBuilder::new(gone)).await;
            server.mock_room_forget().ok().mock_once().mount().await;

            super::forget_left_room(&left).await.expect("a forget");
            assert_eq!(cache.events().await.expect("events").len(), 1);
            let infos = client
                .state_store()
                .get_room_infos(&matrix_sdk::store::RoomLoadSettings::default())
                .await
                .expect("the room infos");
            assert!(infos.iter().all(|info| info.room_id() != gone));
        });
    }

    #[test]
    fn refused_forget_is_error() {
        on_app_runtime(async {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            let left = server
                .sync_room(&client, LeftRoomBuilder::new(room_id!("!gone:localhost")))
                .await;
            server
                .mock_room_forget()
                .error500()
                .mock_once()
                .mount()
                .await;
            assert!(super::forget_left_room(&left).await.is_err());
            let infos = client
                .state_store()
                .get_room_infos(&matrix_sdk::store::RoomLoadSettings::default())
                .await
                .expect("the room infos");
            assert!(infos.iter().any(|info| info.room_id() == left.room_id()));
        });
    }

    // matrix-sdk 0.19.1 reset the cache of every loaded room on a forget.
    #[test]
    fn sdk_forget_spares_other_caches() {
        on_app_runtime(async {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            let cache = cached_room(&server, &client).await;
            client
                .event_cache()
                .expect("the event cache")
                .forget_room(room_id!("!other:localhost"))
                .await
                .expect("a forget");
            assert_eq!(cache.events().await.expect("events").len(), 1);
        });
    }

    #[test]
    fn refused_decline_is_error() {
        on_app_runtime(async {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            let room = server
                .sync_room(&client, InvitedRoomBuilder::new(room_id!("!a:localhost")))
                .await;
            server
                .mock_room_leave()
                .error500()
                .mock_once()
                .mount()
                .await;
            assert!(super::decline_invite(&room).await.is_err());
            server
                .mock_room_leave()
                .forbidden()
                .mock_once()
                .mount()
                .await;
            assert!(super::decline_invite(&room).await.is_err());
        });
    }
}
