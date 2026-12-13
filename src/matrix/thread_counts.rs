//! Unread counts per thread root, with one cache subscription for each root.
//! `CacheStateLock::read` admits only one caller at a time.

use std::collections::{HashMap, HashSet};

use futures_util::StreamExt;
use matrix_sdk::ruma::{OwnedEventId, OwnedRoomId};
use matrix_sdk::Client;
use tokio::sync::mpsc;

pub(crate) const MAX_WATCHED_THREADS: usize = 64;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ThreadCounts {
    pub unread: u32,
    pub mentions: u32,
    pub notifications: u32,
}

#[derive(Debug, Clone)]
pub(crate) struct ThreadCountUpdate {
    pub root_event_id: String,
    pub counts: ThreadCounts,
}

pub(crate) type ThreadCountReceiver = mpsc::UnboundedReceiver<ThreadCountUpdate>;

pub(crate) type RootsSender = mpsc::UnboundedSender<Vec<OwnedEventId>>;

// `GObject` properties are `u32`, so the counts saturate instead of wrapping.
fn counts_from(unread: u64, notifications: u64, mentions: u64) -> ThreadCounts {
    ThreadCounts {
        unread: u32::try_from(unread).unwrap_or(u32::MAX),
        mentions: u32::try_from(mentions).unwrap_or(u32::MAX),
        notifications: u32::try_from(notifications).unwrap_or(u32::MAX),
    }
}

// Returns the watched roots that left the newest `cap` of `roots` (newest first) and the newest
// roots not yet watched.
fn plan_watch(
    roots: &[OwnedEventId],
    watched: &HashSet<&OwnedEventId>,
    cap: usize,
) -> (Vec<OwnedEventId>, Vec<OwnedEventId>) {
    let newest: HashSet<&OwnedEventId> = roots.iter().take(cap).collect();
    let stop = watched
        .iter()
        .filter(|root| !newest.contains(**root))
        .map(|root| (*root).clone())
        .collect();
    let start = roots
        .iter()
        .take(cap)
        .filter(|root| !watched.contains(root))
        .cloned()
        .collect();
    (stop, start)
}

struct Watched {
    stop: futures_util::stream::AbortHandle,
    _cache: std::sync::Arc<matrix_sdk::event_cache::EventCacheDropHandles>,
}

/// Ends when either end of the channel closes.
pub(crate) async fn watch_counts(
    client: Client,
    room_id: OwnedRoomId,
    mut roots_rx: mpsc::UnboundedReceiver<Vec<OwnedEventId>>,
    tx: mpsc::UnboundedSender<ThreadCountUpdate>,
) {
    // Each root holds its own cache drop handle, and dropping it frees that root's cache.
    let mut watched: HashMap<OwnedEventId, Watched> = HashMap::new();
    let mut updates = futures_util::stream::SelectAll::new();

    loop {
        tokio::select! {
            roots = roots_rx.recv() => {
                let Some(roots) = roots else { return };
                let (stop, start) =
                    plan_watch(&roots, &watched.keys().collect(), MAX_WATCHED_THREADS);
                for root in stop {
                    if let Some(old) = watched.remove(&root) {
                        old.stop.abort();
                    }
                }
                for root in start {
                    let Some((stream, cache)) = subscribe_one(&client, &room_id, &root, &tx).await
                    else {
                        continue;
                    };
                    // A natural end yields `Err(root)`, freeing the root to be watched again.
                    // An abort yields nothing.
                    let ended = root.clone();
                    let stream = stream
                        .map(Ok)
                        .chain(futures_util::stream::once(async move { Err(ended) }))
                        .boxed();
                    let (stream, stop) = futures_util::stream::abortable(stream);
                    updates.push(stream);
                    watched.insert(root, Watched { stop, _cache: cache });
                }
            }
            Some(item) = updates.next(), if !updates.is_empty() => match item {
                Ok(update) => {
                    if tx.send(update).is_err() {
                        return;
                    }
                }
                Err(root) => {
                    watched.remove(&root);
                }
            },
        }
    }
}

/// [`watch_counts`] for the single thread `root`, as a thread tab's badge needs.
pub(crate) async fn watch_one(
    client: Client,
    room_id: OwnedRoomId,
    root: OwnedEventId,
    tx: mpsc::UnboundedSender<ThreadCountUpdate>,
) {
    // The sender stays alive here: `watch_counts` ends when its roots channel closes.
    let (roots_tx, roots_rx) = mpsc::unbounded_channel();
    if roots_tx.send(vec![root]).is_err() {
        return;
    }
    watch_counts(client, room_id, roots_rx, tx).await;
    drop(roots_tx);
}

// `None` with no thread cache (the event cache isn't subscribed, or the store refused).
async fn subscribe_one(
    client: &Client,
    room_id: &OwnedRoomId,
    root: &OwnedEventId,
    tx: &mpsc::UnboundedSender<ThreadCountUpdate>,
) -> Option<(
    futures_util::stream::BoxStream<'static, ThreadCountUpdate>,
    std::sync::Arc<matrix_sdk::event_cache::EventCacheDropHandles>,
)> {
    let Some(event_cache) = client.event_cache() else {
        tracing::info!("no event cache to count from");
        return None;
    };
    let (cache, drop_handles) = match event_cache.thread(room_id, root).await {
        Ok(pair) => pair,
        Err(error) => {
            tracing::info!(%error, "no thread cache to count from");
            return None;
        }
    };
    send_counts_now(&cache, root, tx).await?;
    Some((counts_stream(&cache, root).await?, drop_handles))
}

// `None` if the requesting list has closed. The caller stops.
async fn send_counts_now(
    cache: &matrix_sdk::event_cache::ThreadEventCache,
    root: &OwnedEventId,
    tx: &mpsc::UnboundedSender<ThreadCountUpdate>,
) -> Option<()> {
    match cache.read_receipts().await {
        Ok(receipts) => {
            let update = ThreadCountUpdate {
                root_event_id: root.to_string(),
                counts: counts_from(
                    receipts.num_unread,
                    receipts.num_notifications,
                    receipts.num_mentions,
                ),
            };
            tx.send(update).ok()
        }
        Err(error) => {
            tracing::info!(%error, "failed to read thread counts");
            Some(())
        }
    }
}

async fn counts_stream(
    cache: &matrix_sdk::event_cache::ThreadEventCache,
    root: &OwnedEventId,
) -> Option<futures_util::stream::BoxStream<'static, ThreadCountUpdate>> {
    let id = root.to_string();
    match cache.subscribe_to_thread_info().await {
        Ok(subscriber) => Some(
            subscriber
                .map(move |info| ThreadCountUpdate {
                    root_event_id: id.clone(),
                    counts: counts_from(
                        info.read_receipts.num_unread,
                        info.read_receipts.num_notifications,
                        info.read_receipts.num_mentions,
                    ),
                })
                .boxed(),
        ),
        Err(error) => {
            tracing::info!(%error, "failed to watch thread counts");
            None
        }
    }
}

#[cfg(test)]
mod sdk_tests {
    use std::collections::HashSet;

    use matrix_sdk::ruma::{event_id, room_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;
    use tokio::sync::mpsc;

    use super::watch_counts;

    #[async_test]
    async fn test_unloaded_thread_reports_no_unread() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room_id = room_id!("!room:localhost");
        server.sync_joined_room(&client, room_id).await;

        let (cache, _handles) = client
            .event_cache()
            .expect("the event cache")
            .thread(room_id, event_id!("$root:localhost"))
            .await
            .expect("a thread cache");

        let receipts = cache.read_receipts().await.expect("the counts");
        assert_eq!(receipts.num_unread, 0);
        assert_eq!(receipts.num_mentions, 0);
    }

    #[async_test]
    async fn test_watcher_answers_each_root() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room_id = room_id!("!room:localhost");
        server.sync_joined_room(&client, room_id).await;

        let (roots_tx, roots_rx) = mpsc::unbounded_channel();
        let (counts_tx, mut counts_rx) = mpsc::unbounded_channel();
        let watcher = tokio::spawn(watch_counts(
            client,
            room_id.to_owned(),
            roots_rx,
            counts_tx,
        ));

        let first = event_id!("$one:localhost").to_owned();
        let second = event_id!("$two:localhost").to_owned();
        roots_tx
            .send(vec![first.clone(), second.clone()])
            .expect("the watcher takes the roots");

        let mut seen = HashSet::new();
        for _ in 0..2 {
            let update = counts_rx.recv().await.expect("a count for each root");
            seen.insert(update.root_event_id);
        }
        assert_eq!(
            seen,
            [first.to_string(), second.to_string()]
                .into_iter()
                .collect()
        );

        drop(roots_tx);
        drop(counts_rx);
        tokio::time::timeout(std::time::Duration::from_secs(5), watcher)
            .await
            .expect("the watcher ends")
            .expect("the watcher did not panic");
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::{owned_event_id, OwnedEventId};

    use super::{counts_from, plan_watch, ThreadCounts, MAX_WATCHED_THREADS};
    use std::collections::HashSet;

    #[test]
    fn count_wider_than_property_saturates() {
        assert_eq!(
            counts_from(u64::MAX, u64::MAX, u64::MAX),
            ThreadCounts {
                unread: u32::MAX,
                mentions: u32::MAX,
                notifications: u32::MAX,
            }
        );
        assert_eq!(
            counts_from(3, 2, 1),
            ThreadCounts {
                unread: 3,
                notifications: 2,
                mentions: 1,
            }
        );
    }

    fn ids(range: std::ops::Range<usize>) -> Vec<OwnedEventId> {
        range
            .map(|n| OwnedEventId::try_from(format!("${n}:example.org")).expect("an event id"))
            .collect()
    }

    #[test]
    fn watched_root_not_rewatched() {
        let first = owned_event_id!("$one:example.org");
        let second = owned_event_id!("$two:example.org");
        let watched: HashSet<&OwnedEventId> = [&first].into_iter().collect();

        let (stop, start) = plan_watch(
            &[first.clone(), second.clone()],
            &watched,
            MAX_WATCHED_THREADS,
        );

        assert!(stop.is_empty());
        assert_eq!(start, vec![second]);
    }

    #[test]
    fn watched_roots_bounded() {
        let (_, start) = plan_watch(&ids(0..200), &HashSet::new(), MAX_WATCHED_THREADS);

        assert_eq!(start.len(), MAX_WATCHED_THREADS);
    }

    #[test]
    fn new_thread_replaces_oldest() {
        let old = ids(0..2);
        let watched: HashSet<&OwnedEventId> = old.iter().collect();
        let mut roots = vec![owned_event_id!("$new:example.org")];
        roots.extend(old.iter().cloned());

        let (stop, start) = plan_watch(&roots, &watched, 2);

        assert_eq!(stop, vec![old[1].clone()]);
        assert_eq!(start, vec![roots[0].clone()]);
    }
}
