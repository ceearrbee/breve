//! Repairs a sync that fails on a stale room event cache, where a linked chunk differs from SQLite.
//! The room then fails every sync. Offline mode only logs it, and a tracing layer watches for it.

use std::time::{Duration, Instant};

use matrix_sdk::Client;
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::filter::Targets;
use tracing_subscriber::layer::{Context, Layer};

const SYNC_TARGET: &str = "matrix_sdk_ui::sync_service";

// A stale log older than this at the next offline state asks for no repair.
const SEEN_FOR: Duration = Duration::from_mins(5);

#[derive(Default)]
struct Stale {
    seen: Option<Instant>,
    // A cache that goes stale again isn't repaired a second time.
    repaired: bool,
}

static STATE: crate::support::session_scope::Scoped<Stale> =
    crate::support::session_scope::Scoped::new(Stale::default);

pub(crate) fn layer<S>() -> impl Layer<S>
where
    S: Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>,
{
    StaleSyncLayer.with_filter(Targets::new().with_target(SYNC_TARGET, Level::ERROR))
}

struct StaleSyncLayer;

impl<S: Subscriber> Layer<S> for StaleSyncLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let mut found = Found(false);
        event.record(&mut found);
        // An error of a sync that ended with its session marks nothing for the next one.
        if found.0 && crate::matrix::session_active() {
            STATE.lock().seen = Some(Instant::now());
        }
    }
}

// Matches the text of each field, and nothing is kept.
struct Found(bool);

impl Visit for Found {
    fn record_debug(&mut self, _field: &Field, value: &dyn std::fmt::Debug) {
        self.0 |= is_stale_text(&format!("{value:?}"));
    }

    fn record_str(&mut self, _field: &Field, value: &str) {
        self.0 |= is_stale_text(value);
    }
}

// A room-list error from the event cache that `cache_repair::is_stale_storage` counts as stale;
// state and crypto store errors don't match.
fn is_stale_text(text: &str) -> bool {
    text.contains("processing room list")
        && text.contains("EventCache(")
        && [
            "constraint failed",
            "LinkedChunkLoader",
            "InvalidLinkedChunkMetadata",
        ]
        .iter()
        .any(|word| text.contains(word))
}

// Whether the session of `generation` should empty the caches at `now`. It clears the stale mark.
fn take_at(generation: u64, now: Instant) -> bool {
    let Some(mut state) = STATE.lock_in(generation) else {
        return false;
    };
    let asked = state
        .seen
        .take()
        .is_some_and(|at| now.saturating_duration_since(at) < SEEN_FOR);
    let spent = state.repaired;
    drop(state);
    if asked && spent {
        tracing::warn!("sync still fails on stale event cache emptied this session");
    }
    asked && !spent
}

fn spend_at(generation: u64) {
    if let Some(mut state) = STATE.lock_in(generation) {
        state.repaired = true;
    }
}

/// Runs once per session of `generation`. A failed attempt leaves the repair for the next stale
/// sync. Returns whether the caches were emptied.
pub(super) async fn repair(client: &Client, generation: u64) -> bool {
    if !take_at(generation, Instant::now()) {
        return false;
    }
    let Some(cache) = client.event_cache() else {
        return false;
    };
    match cache.clear_all_rooms().await {
        Ok(()) => {
            spend_at(generation);
            tracing::warn!("sync failed on stale event cache; every room cache emptied");
            true
        }
        Err(error) => {
            tracing::warn!(%error, "failed to empty stale event cache");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::test_users::ALICE;
    use matrix_sdk::ruma::{event_id, room_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::JoinedRoomBuilder;
    use tracing_subscriber::prelude::*;

    const ROOM_LIST: &str = "Error while processing room list in sync service";
    const ENCRYPTION: &str = "Error while processing encryption in sync service";

    fn active_generation() -> u64 {
        crate::matrix::set_session_active(true);
        crate::support::session_scope::generation()
    }

    fn logged(target_is_sync: bool, level: Level, text: &str) {
        crate::matrix::set_session_active(true);
        logged_by(target_is_sync, level, ROOM_LIST, text);
    }

    #[test]
    fn stale_error_without_session_noop() {
        crate::matrix::set_session_active(false);
        logged_by(true, Level::ERROR, ROOM_LIST, STALE);
        assert!(!seen());
    }

    fn logged_by(target_is_sync: bool, level: Level, task: &str, text: &str) {
        let subscriber = tracing_subscriber::registry().with(layer());
        tracing::subscriber::with_default(subscriber, || match (target_is_sync, level) {
            (true, Level::ERROR) => {
                tracing::error!(target: "matrix_sdk_ui::sync_service", "{task}: {text}");
            }
            (true, _) => tracing::warn!(target: "matrix_sdk_ui::sync_service", "{task}: {text}"),
            (false, _) => tracing::error!(target: "matrix_sdk_ui::room_list", "{task}: {text}"),
        });
    }

    fn seen() -> bool {
        STATE.lock().seen.is_some()
    }

    const STALE: &str =
        "EventCache(Storage(Backend(SqliteFailure(.., Some(\"FOREIGN KEY constraint failed\")))))";

    #[test]
    fn sdk_stale_error_counts() {
        use matrix_sdk::event_cache::EventCacheError;
        let error = matrix_sdk_ui::room_list_service::Error::EventCache(
            EventCacheError::InvalidLinkedChunkMetadata {
                details: "a chunk without a previous".to_owned(),
            },
        );
        // The format of `matrix_sdk_ui::sync_service` for a room list error.
        assert!(is_stale_text(&format!("{ROOM_LIST}: {:#?}", Some(error))));
    }

    #[test]
    fn only_stale_room_errors_count() {
        let room_list = |text: &str| format!("{ROOM_LIST}: {text}");
        assert!(is_stale_text(&room_list(STALE)));
        assert!(is_stale_text(&room_list(
            "EventCache(LinkedChunkLoader(..))"
        )));
        assert!(is_stale_text(&room_list(
            "EventCache(InvalidLinkedChunkMetadata { .. })"
        )));
        assert!(!is_stale_text(&room_list("database or disk is full")));
        assert!(!is_stale_text(&room_list("database is locked")));
        assert!(!is_stale_text(&format!("{ENCRYPTION}: {STALE}")));
        assert!(!is_stale_text(&room_list(
            "StateStore(Backend(SqliteFailure(.., Some(\"UNIQUE constraint failed\"))))"
        )));
    }

    #[test]
    fn session_empties_caches_once() {
        let generation = active_generation();
        let start = Instant::now();
        logged(true, Level::ERROR, STALE);
        assert!(take_at(generation, start));
        spend_at(generation);
        logged(true, Level::ERROR, STALE);
        assert!(!take_at(generation, Instant::now()));
    }

    #[test]
    fn old_stale_log_is_forgotten() {
        let generation = active_generation();
        logged(true, Level::ERROR, STALE);
        assert!(!take_at(
            generation,
            Instant::now() + Duration::from_mins(10)
        ));
    }

    #[test]
    fn crypto_constraint_failure_marks_nothing() {
        logged_by(true, Level::ERROR, ENCRYPTION, STALE);
        assert!(!seen());
    }

    #[test]
    fn failed_repair_frees_next_one() {
        let generation = active_generation();
        logged(true, Level::ERROR, STALE);
        let now = Instant::now();
        assert!(take_at(generation, now), "stale log requests repair");
        logged(true, Level::ERROR, STALE);
        assert!(take_at(generation, now), "repair not spent");
        spend_at(generation);
        logged(true, Level::ERROR, STALE);
        assert!(!take_at(generation, now), "one repair a session");
    }

    #[test]
    fn session_end_forgets_stale_log() {
        logged(true, Level::ERROR, STALE);
        let old = active_generation();
        crate::support::session_scope::end();
        assert!(!seen());
        assert!(!take_at(old, Instant::now()), "old session repairs nothing");
        logged(true, Level::ERROR, STALE);
        assert!(take_at(active_generation(), Instant::now()));
    }

    #[test]
    fn sync_error_marks_stale_cache() {
        logged(true, Level::ERROR, STALE);
        assert!(seen());
    }

    #[test]
    fn other_target_marks_nothing() {
        logged(false, Level::ERROR, STALE);
        logged(true, Level::WARN, STALE);
        logged(true, Level::ERROR, "database is locked");
        assert!(!seen());
    }

    #[test]
    fn stale_sync_empties_caches_once() {
        crate::test_support::on_app_runtime(async {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            let kept = room_id!("!kept:localhost");
            let message = EventFactory::new()
                .text_msg("hello")
                .sender(*ALICE)
                .event_id(event_id!("$hello"))
                .room(kept);
            let room = server
                .sync_room(
                    &client,
                    JoinedRoomBuilder::new(kept).add_timeline_event(message),
                )
                .await;
            let (cache, handles) = crate::matrix::room_cache::of(&room)
                .await
                .expect("the cache");
            std::mem::forget(handles);
            for _ in 0..200 {
                if !cache.events().await.expect("events").is_empty() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }

            let generation = active_generation();
            assert!(!repair(&client, generation).await, "no log, no repair");
            assert_eq!(cache.events().await.expect("events").len(), 1);

            STATE.lock().seen = Some(Instant::now());
            assert!(repair(&client, generation).await);
            assert!(cache.events().await.expect("events").is_empty());

            STATE.lock().seen = Some(Instant::now());
            assert!(!repair(&client, generation).await, "one repair a session");
        });
    }
}
