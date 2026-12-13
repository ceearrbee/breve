//! Repairs image sends that stop after upload: a cached mxc copy breaks `replace_media_key`.
//! The SDK's `UNIQUE` rename fails, so the watch clears the copies and wakes the queue.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use matrix_sdk::ruma::events::room::MediaSource;
use matrix_sdk::ruma::{OwnedMxcUri, OwnedTransactionId};

/// The SDK queues the event right after the upload, so a send still waiting after this has
/// stalled.
pub(crate) const FINISH_WAIT: Duration = Duration::from_secs(4);

pub(crate) const MAX_REPAIRS: u8 = 3;

struct Pending {
    mxc_uris: Vec<OwnedMxcUri>,
    since: Instant,
    repairs: u8,
}

#[derive(Default)]
pub(crate) struct FinishWatch {
    pending: HashMap<OwnedTransactionId, Pending>,
}

impl FinishWatch {
    /// Records an upload of `txn` to `address` and resets its repair count.
    pub(crate) fn uploaded(&mut self, txn: OwnedTransactionId, address: OwnedMxcUri, now: Instant) {
        let pending = self.pending.entry(txn).or_insert_with(|| Pending {
            mxc_uris: Vec::new(),
            since: now,
            repairs: 0,
        });
        if !pending.mxc_uris.contains(&address) {
            pending.mxc_uris.push(address);
        }
        pending.since = now;
        pending.repairs = 0;
    }

    pub(crate) fn progressed(&mut self, txn: &OwnedTransactionId, now: Instant) {
        if let Some(pending) = self.pending.get_mut(txn) {
            pending.since = now;
        }
    }

    /// A user retry of `txn` resets its repairs and its wait.
    pub(crate) fn retried(&mut self, txn: &OwnedTransactionId, now: Instant) {
        if let Some(pending) = self.pending.get_mut(txn) {
            pending.repairs = 0;
            pending.since = now.checked_sub(FINISH_WAIT).unwrap_or(now);
        }
    }

    pub(crate) fn finished(&mut self, txn: &OwnedTransactionId) {
        self.pending.remove(txn);
    }

    /// Sends that waited [`FINISH_WAIT`] at `now`, with the URIs to clear. Capped at
    /// [`MAX_REPAIRS`] per send. The entry stays so a retry can repair again.
    pub(crate) fn due(&mut self, now: Instant) -> Vec<(OwnedTransactionId, Vec<OwnedMxcUri>)> {
        let mut due = Vec::new();
        for (txn, pending) in &mut self.pending {
            if pending.repairs >= MAX_REPAIRS
                || now.saturating_duration_since(pending.since) < FINISH_WAIT
            {
                continue;
            }
            pending.repairs += 1;
            pending.since = now;
            due.push((txn.clone(), pending.mxc_uris.clone()));
        }
        due
    }

    pub(crate) fn next_due(&self) -> Option<Instant> {
        self.pending
            .values()
            .filter(|pending| pending.repairs < MAX_REPAIRS)
            .map(|pending| pending.since + FINISH_WAIT)
            .min()
    }
}

pub(crate) fn mxc_uris_of(info: &matrix_sdk::store::SentMediaInfo) -> Vec<OwnedMxcUri> {
    std::iter::once(&info.file)
        .chain(info.thumbnail.as_ref())
        .map(mxc_uri_of)
        .collect()
}

/// Repairs stored sends whose upload finished but whose event is still queued and that no watch
/// saw (restart, or no open timeline). Returns the repair count. Only cached copies are dropped.
pub(crate) async fn repair_stored(room: &matrix_sdk::Room) -> usize {
    use matrix_sdk::store::{DependentQueuedRequestKind, SentRequestKey};

    let Ok(waiting) = room
        .client()
        .state_store()
        .load_dependent_queued_requests(room.room_id())
        .await
    else {
        return 0;
    };
    let mxc_uris: Vec<Vec<OwnedMxcUri>> = waiting
        .iter()
        .filter(|request| {
            matches!(
                request.kind,
                DependentQueuedRequestKind::FinishUpload { .. }
            )
        })
        .filter_map(|request| match &request.parent_key {
            Some(SentRequestKey::Media(info)) => Some(mxc_uris_of(info)),
            _ => None,
        })
        .collect();
    if mxc_uris.is_empty() {
        return 0;
    }
    let media = room.client().media_store().clone();
    for found in &mxc_uris {
        tracing::info!("send repair: upload waits for its event in store");
        clear_cached(&media, found).await;
    }
    mxc_uris.len()
}

pub(crate) fn mxc_uri_of(source: &MediaSource) -> OwnedMxcUri {
    match source {
        MediaSource::Plain(uri) => uri.clone(),
        MediaSource::Encrypted(file) => file.url.clone(),
    }
}

/// Drops cached copies of `mxc_uris`, while the send's local copy keeps its own key until the
/// next rename.
pub(crate) async fn clear_cached(
    media: &matrix_sdk::media::store::MediaStoreLock,
    mxc_uris: &[OwnedMxcUri],
) {
    let Ok(store) = media.lock().await else {
        tracing::warn!("send repair: failed to lock media store");
        return;
    };
    for uri in mxc_uris {
        if let Err(error) = store.remove_media_content_for_uri(uri).await {
            tracing::warn!(%error, "send repair: failed to remove cached copy");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn txn(id: &str) -> OwnedTransactionId {
        id.into()
    }

    fn mxc(id: &str) -> OwnedMxcUri {
        format!("mxc://example.org/{id}").into()
    }

    #[test]
    fn followed_send_needs_nothing() {
        let start = Instant::now();
        let mut watch = FinishWatch::default();
        watch.uploaded(txn("t1"), mxc("file"), start);
        watch.finished(&txn("t1"));
        assert!(watch.due(start + FINISH_WAIT * 2).is_empty());
        assert_eq!(watch.next_due(), None);
    }

    #[test]
    fn stopped_send_clears_upload_urls() {
        let start = Instant::now();
        let mut watch = FinishWatch::default();
        watch.uploaded(txn("t1"), mxc("thumb"), start);
        watch.uploaded(txn("t1"), mxc("file"), start);
        watch.uploaded(txn("t1"), mxc("file"), start);
        assert!(watch.due(start + FINISH_WAIT / 2).is_empty(), "too soon");
        assert_eq!(watch.next_due(), Some(start + FINISH_WAIT));

        let due = watch.due(start + FINISH_WAIT);
        assert_eq!(due, vec![(txn("t1"), vec![mxc("thumb"), mxc("file")])]);
        assert!(
            watch.due(start + FINISH_WAIT).is_empty(),
            "repair waits again"
        );
    }

    #[test]
    fn upload_in_progress_no_stop() {
        let start = Instant::now();
        let mut watch = FinishWatch::default();
        watch.uploaded(txn("t1"), mxc("thumb"), start);
        watch.progressed(&txn("t1"), start + FINISH_WAIT);
        assert!(watch.due(start + FINISH_WAIT).is_empty());
        watch.progressed(&txn("unknown"), start);
        assert_eq!(watch.next_due(), Some(start + FINISH_WAIT * 2));
    }

    #[test]
    fn repairs_stop_after_their_bound() {
        let start = Instant::now();
        let mut watch = FinishWatch::default();
        watch.uploaded(txn("t1"), mxc("file"), start);
        let mut now = start;
        for _ in 0..MAX_REPAIRS {
            now += FINISH_WAIT;
            assert_eq!(watch.due(now).len(), 1);
        }
        assert_eq!(watch.next_due(), None, "no wait left");
        assert!(watch.due(now + FINISH_WAIT).is_empty());
        watch.retried(&txn("t1"), now + FINISH_WAIT * 9);
        assert_eq!(
            watch.due(now + FINISH_WAIT * 9).len(),
            1,
            "spent send stays retryable"
        );
    }

    #[test]
    fn new_upload_restarts_repairs() {
        let start = Instant::now();
        let mut watch = FinishWatch::default();
        watch.uploaded(txn("t1"), mxc("thumb"), start);
        let mut now = start;
        for _ in 0..MAX_REPAIRS {
            now += FINISH_WAIT;
            watch.due(now);
        }
        watch.uploaded(txn("t1"), mxc("file"), now);
        assert_eq!(
            watch.due(now + FINISH_WAIT),
            vec![(txn("t1"), vec![mxc("thumb"), mxc("file")])]
        );
    }

    #[test]
    fn upload_yields_file_thumbnail_urls() {
        let info = matrix_sdk::store::SentMediaInfo {
            file: MediaSource::Plain(mxc("file")),
            thumbnail: Some(MediaSource::Plain(mxc("thumb"))),
        };
        assert_eq!(mxc_uris_of(&info), vec![mxc("file"), mxc("thumb")]);
    }

    #[test]
    fn retry_repairs_again_at_once() {
        let start = Instant::now();
        let mut watch = FinishWatch::default();
        watch.uploaded(txn("t1"), mxc("file"), start);
        let mut now = start;
        for _ in 0..MAX_REPAIRS {
            now += FINISH_WAIT;
            watch.due(now);
        }
        assert_eq!(watch.next_due(), None);
        watch.retried(&txn("t1"), now);
        assert_eq!(watch.due(now).len(), 1, "retry repairs now");
        watch.retried(&txn("unknown"), now);
    }

    #[test]
    fn encrypted_source_gives_its_address() {
        let plain = MediaSource::Plain(mxc("a"));
        assert_eq!(mxc_uri_of(&plain), mxc("a"));
    }
}
