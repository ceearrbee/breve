//! Repairs a stale room event cache. Memory can hold a linked chunk the database lacks, which
//! fails every write (`FOREIGN KEY constraint failed`). Resetting the room's cache fixes both.

use matrix_sdk::event_cache::EventCacheError;
use matrix_sdk_ui::timeline::{Error as TimelineError, PaginationError};
use matrix_sdk_ui::Timeline;

use tokio::sync::mpsc::UnboundedSender;

use super::timeline::TimelineStatus;

/// Network and permission errors don't count. A reset would only remove history.
pub(super) fn is_stale_cache(error: &TimelineError) -> bool {
    match error {
        TimelineError::EventCacheError(cache) => is_stale_storage(cache),
        TimelineError::PaginationError(PaginationError::EventCache(cache)) => {
            is_stale_storage(cache)
        }
        _ => false,
    }
}

// True when the linked chunk differs between memory and database. A full disk, locked database or
// wrong key doesn't count.
fn is_stale_storage(error: &EventCacheError) -> bool {
    use matrix_sdk_base::event_cache::store::EventCacheStoreError as Store;
    match error {
        EventCacheError::LinkedChunkLoader(_)
        | EventCacheError::InvalidLinkedChunkMetadata { .. }
        | EventCacheError::Storage(Store::Codec(_) | Store::Serialization(_)) => true,
        EventCacheError::Storage(Store::Backend(backend)) => {
            backend.to_string().contains("constraint failed")
        }
        _ => false,
    }
}

/// Empties the room's event cache, losing its local history, and returns whether the reset ran.
/// The caller must rebuild the timeline: `forget_room` drops the room from the caches, and
/// subscribers of the old cache get no update from the new one.
pub(super) async fn reset_room_cache(timeline: &Timeline) -> bool {
    let room = timeline.room();
    // The room cache has no `clear`, so ask the event cache to forget this room instead.
    let client = room.client();
    let Some(cache) = client.event_cache() else {
        return false;
    };
    match cache.forget_room(room.room_id()).await {
        Ok(()) => {
            tracing::warn!(
                room = crate::logging::scoped(room.room_id()),
                "room event cache stale; emptied, reloading"
            );
            true
        }
        Err(error) => {
            tracing::warn!(%error, "failed to empty room event cache");
            false
        }
    }
}

/// Like [`super::timeline::paginate_to`], but repairs a stale cache once and retries. The
/// `repaired` latch lasts the timeline's life, which keeps a full disk from emptying the room
/// each time. A repair reports [`TimelineStatus::Restarted`]. See [`reset_room_cache`].
pub(super) async fn paginate_repairing(
    timeline: &Timeline,
    target_total: usize,
    page_budget: u16,
    repaired: &mut bool,
    status_tx: &UnboundedSender<TimelineStatus>,
) -> super::timeline::Paginated {
    let run = super::timeline::paginate_to(timeline, target_total, page_budget).await;
    if !run.stalled_on_cache || *repaired {
        return run;
    }
    *repaired = true;
    if !reset_room_cache(timeline).await {
        return run;
    }
    let _ = status_tx.send(TimelineStatus::Restarted);
    // The reset also drops the older-history token, and sync supplies a new one.
    super::timeline::paginate_to(timeline, target_total, page_budget).await
}

/// Status after the first fill. A stale cache a reset didn't repair is a failure. Anything else is
/// idle. A short fill waits for a scroll up, and Loading would stay on in a quiet room.
pub(super) fn fill_status(run: &super::timeline::Paginated, items: usize) -> TimelineStatus {
    if run.stalled_on_cache && items == 0 {
        TimelineStatus::Failed
    } else {
        TimelineStatus::Idle
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_broken_constraint_is_stale() {
        use matrix_sdk_base::event_cache::store::EventCacheStoreError as Store;
        let backend = |message: &str| {
            EventCacheError::Storage(Store::Backend(std::sync::Arc::new(std::io::Error::other(
                message.to_owned(),
            ))))
        };
        assert!(is_stale_storage(&backend("FOREIGN KEY constraint failed")));
        assert!(!is_stale_storage(&backend("database or disk is full")));
        assert!(!is_stale_storage(&backend("database is locked")));
        assert!(!is_stale_storage(&EventCacheError::Storage(Store::Locked)));
    }

    fn run(stalled_on_cache: bool) -> super::super::timeline::Paginated {
        super::super::timeline::Paginated {
            reached_start: false,
            pages: 0,
            stalled_on_cache,
            failed: stalled_on_cache,
        }
    }

    #[test]
    fn stale_empty_cache_fails() {
        assert_eq!(fill_status(&run(true), 0), TimelineStatus::Failed);
    }

    #[test]
    fn stale_cache_with_messages_idle() {
        assert_eq!(fill_status(&run(true), 12), TimelineStatus::Idle);
    }

    #[test]
    fn empty_filled_room_is_idle() {
        assert_eq!(fill_status(&run(false), 0), TimelineStatus::Idle);
    }

    #[test]
    fn short_fill_rests_idle() {
        assert_eq!(fill_status(&run(false), 12), TimelineStatus::Idle);
    }

    #[test]
    fn stale_metadata_is_repairable() {
        let error = TimelineError::EventCacheError(EventCacheError::InvalidLinkedChunkMetadata {
            details: "chunk 4 is absent".to_owned(),
        });
        assert!(is_stale_cache(&error));
    }

    #[test]
    fn pagination_stale_metadata_repairable() {
        let error = TimelineError::PaginationError(PaginationError::EventCache(
            EventCacheError::InvalidLinkedChunkMetadata {
                details: "chunk 4 is absent".to_owned(),
            },
        ));
        assert!(is_stale_cache(&error));
    }

    #[test]
    fn absent_room_not_repairable() {
        let error = TimelineError::EventCacheError(EventCacheError::RoomNotFound {
            room_id: matrix_sdk::ruma::owned_room_id!("!a:example.org"),
        });
        assert!(!is_stale_cache(&error));
    }

    #[test]
    fn unsupported_event_is_not_repairable() {
        assert!(!is_stale_cache(&TimelineError::UnsupportedEvent));
    }
}
