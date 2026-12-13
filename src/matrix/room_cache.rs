//! The SDK event cache of one room. matrix-sdk 0.20 has no `Room::event_cache`, and
//! `Client::event_cache` is `None` on a client built without it.

use std::sync::Arc;

use matrix_sdk::event_cache::{EventCacheDropHandles, RoomEventCache};
use matrix_sdk::Room;

/// `None` with no event cache or when it fails to open.
pub(crate) async fn of(room: &Room) -> Option<(RoomEventCache, Arc<EventCacheDropHandles>)> {
    room.client().event_cache()?.room(room.room_id()).await.ok()
}
