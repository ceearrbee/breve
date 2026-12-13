//! Handles the retries of one media request and the host gate in front of it. A turn at the gate
//! covers one attempt. It does not cover the retries.

use super::*;

/// The host was deferred while the image waited at the gate. No request went out and there was
/// no refusal.
#[derive(Debug, thiserror::Error)]
#[error("origin server was deferred while this image waited")]
pub(super) struct DeferredWhileQueued;

pub(super) fn queued_deferral(error: &matrix_sdk::Error) -> bool {
    matches!(error, matrix_sdk::Error::UnknownError(inner)
        if inner.downcast_ref::<DeferredWhileQueued>().is_some())
}

/// One image's turn at its origin server's gate, per attempt. The gate is FIFO. A retry goes
/// to the back and a slow image doesn't hold up the host's other images.
#[derive(Default)]
pub(super) struct HostTurn {
    pub(super) uri: Option<OwnedMxcUri>,
    pub(super) gate: Option<std::sync::Arc<tokio::sync::Mutex<()>>>,
}

impl HostTurn {
    pub(super) fn for_uri(uri: &MxcUri) -> Self {
        Self {
            uri: Some(uri.to_owned()),
            gate: server_gate(uri),
        }
    }

    /// Stops without sending if another image's refusal deferred the host during the wait.
    pub(super) async fn take(
        &self,
    ) -> Result<Option<tokio::sync::MutexGuard<'_, ()>>, matrix_sdk::Error> {
        let held = match self.gate.as_ref() {
            Some(gate) => Some(gate.lock().await),
            None => None,
        };
        if self.uri.as_deref().and_then(deferred_for).is_some() {
            return Err(matrix_sdk::Error::UnknownError(Box::new(
                DeferredWhileQueued,
            )));
        }
        Ok(held)
    }
}

// Time limit of one full-file attempt. An inline image or GIF can be megabytes on a slow link.
const FILE_REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Patience {
    pub(super) timeout: Duration,
    pub(super) retry_timeout: bool,
    /// Keep the host turn until the attempt finishes. A full file releases it after starting.
    /// Slow is not a refusal.
    pub(super) hold_turn: bool,
}

/// Thumbnails are small and quick. A timeout is retried.
pub(super) const THUMBNAIL_PATIENCE: Patience = Patience {
    timeout: MEDIA_REQUEST_TIMEOUT,
    retry_timeout: true,
    hold_turn: true,
};

/// A full file's timeout isn't retried. A retry would take the same minutes again.
pub(super) const FILE_PATIENCE: Patience = Patience {
    timeout: FILE_REQUEST_TIMEOUT,
    retry_timeout: false,
    hold_turn: false,
};

pub(super) fn patience(format: &MediaFormat) -> Patience {
    match format {
        MediaFormat::Thumbnail(_) => THUMBNAIL_PATIENCE,
        MediaFormat::File => FILE_PATIENCE,
    }
}

#[derive(Debug, thiserror::Error)]
#[error("media request timed out")]
pub(super) struct TimedOut;

pub(super) fn timed_out(error: &matrix_sdk::Error) -> bool {
    matches!(error, matrix_sdk::Error::UnknownError(inner) if inner.is::<TimedOut>())
}

/// Holds the host turn and then a media permit for this attempt only. A queue at one host takes
/// none of the shared permits. A hung request times out with a transient error.
pub(super) async fn one_media_attempt<T, Fut>(
    turn: &HostTurn,
    patience: Patience,
    make: impl FnOnce() -> Fut,
) -> Result<T, matrix_sdk::Error>
where
    Fut: std::future::Future<Output = Result<T, matrix_sdk::Error>>,
{
    let mut held = turn.take().await?;
    if !patience.hold_turn {
        held.take();
    }
    let _held = held;
    // A rate limit can start while this attempt queues for a permit. It gives the permit back
    // for the wait. A caller that refuses during a cooldown isn't held.
    let mut permit = media_permit().await;
    for _ in 0..crate::matrix::media_limiter::MEDIA_PACED_ROUNDS {
        let Some(wait) = crate::matrix::media_limiter::cooldown_remaining() else {
            break;
        };
        drop(permit);
        tokio::time::sleep(wait).await;
        permit = media_permit().await;
    }
    if crate::matrix::media_limiter::media_in_cooldown() {
        return Err(gave_up("the media cooldown never cleared"));
    }
    let _permit = permit;
    // The turn and the permit can outlast the session. A dead token gets a 401.
    if !crate::matrix::session_active() {
        return Err(gave_up("session ended"));
    }
    match tokio::time::timeout(patience.timeout, make()).await {
        Ok(result) => result,
        Err(_) => Err(matrix_sdk::Error::UnknownError(Box::new(TimedOut))),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum RetryStep {
    Stop,
    CoolDown,
    Retry(Duration),
}

/// Only a failure that says nothing about the file is retried. Gate deferrals and remote
/// refusals are answers. The caller defers them.
pub(super) fn retry_step(error: &matrix_sdk::Error, retries: u8, rounds: u8) -> RetryStep {
    if queued_deferral(error) || remote_rate_limit(error) || missing_from_store(error) {
        return RetryStep::Stop;
    }
    if rate_limit(error).is_some() {
        return if rounds < MEDIA_RATE_LIMIT_ROUNDS {
            RetryStep::CoolDown
        } else {
            RetryStep::Stop
        };
    }
    if retries < MEDIA_RETRIES && !definitive_server_error(error) {
        return RetryStep::Retry(Duration::from_millis(u64::from(retries + 1) * 300));
    }
    RetryStep::Stop
}

// An immediate retry would read the same store row. This is not retried.
fn missing_from_store(error: &matrix_sdk::Error) -> bool {
    matches!(
        error,
        matrix_sdk::Error::MediaStore(inner)
            if matches!(**inner, matrix_sdk::media::store::MediaStoreError::InvalidData { .. })
    )
}

/// Runs a download under the host turn and the shared concurrency limit. Transient failures retry
/// after a short backoff. A rate limit starts the shared cooldown that each attempt waits out.
pub(super) async fn with_media_permit_retry<T, Fut, F>(
    turn: &HostTurn,
    patience: Patience,
    mut make: F,
) -> Result<T, matrix_sdk::Error>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, matrix_sdk::Error>>,
{
    // Each attempt holds a permit. The fetcher must not ask for a second one inside it.
    // See `with_limiter_marked`.
    with_limiter_marked(retry_rounds(turn, patience, &mut make)).await
}

async fn retry_rounds<T, Fut, F>(
    turn: &HostTurn,
    patience: Patience,
    make: &mut F,
) -> Result<T, matrix_sdk::Error>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, matrix_sdk::Error>>,
{
    let mut attempt = 0u8;
    let mut rate_limited_rounds = 0u8;
    loop {
        // Waits can outlast the session. Check each round, or every queued
        // download gets a 401 from a dead token.
        if !crate::matrix::session_active() {
            return Err(gave_up("session ended"));
        }
        // An image in view waits out the whole cooldown. The wait counts its turns and still
        // ends if other traffic keeps moving the deadline.
        wait_for_window(WaitLimit::Patient).await?;
        match one_media_attempt(turn, patience, &mut *make).await {
            Ok(value) => {
                note_media_ok();
                return Ok(value);
            }
            Err(error) => {
                if timed_out(&error) && !patience.retry_timeout {
                    return Err(error);
                }
                if let Some(backoff) =
                    step_after_error(error, &mut attempt, &mut rate_limited_rounds)?
                {
                    tokio::time::sleep(backoff).await;
                }
            }
        }
    }
}

/// `Err` stops, `Ok(Some(wait))` retries after a backoff, and `Ok(None)` loops at once.
/// The cooldown wait is at the top of the loop.
pub(super) fn step_after_error(
    error: matrix_sdk::Error,
    attempt: &mut u8,
    rate_limited_rounds: &mut u8,
) -> Result<Option<Duration>, matrix_sdk::Error> {
    if let Some(limit) = rate_limit(&error) {
        note_rate_limited(limit.retry_after);
    }
    match retry_step(&error, *attempt, *rate_limited_rounds) {
        RetryStep::Stop => Err(error),
        RetryStep::CoolDown => {
            *rate_limited_rounds += 1;
            tracing::warn!(
                %error,
                round = *rate_limited_rounds,
                "media request rate-limited; cooling down"
            );
            Ok(None)
        }
        RetryStep::Retry(backoff) => {
            *attempt += 1;
            tracing::warn!(%error, attempt = *attempt, "media request failed; retrying");
            Ok(Some(backoff))
        }
    }
}

/// Cache only, no network. A store error counts as a miss.
pub(super) async fn cached_media(
    client: &Client,
    request: &MediaRequestParameters,
) -> Option<Vec<u8>> {
    let store = client.media_store().lock().await.ok()?;
    store.get_media_content(request).await.ok().flatten()
}

/// Only a cache miss goes to the network, under the shared limit and the retries.
pub(super) async fn fetch_media_content(
    client: &Client,
    request: &MediaRequestParameters,
    turn: &HostTurn,
) -> Result<Vec<u8>, matrix_sdk::Error> {
    if let Some(bytes) = cached_media(client, request).await {
        return Ok(bytes);
    }
    // Bind the `Media` handle so the per-attempt futures don't borrow a temporary.
    let media = client.media();
    with_media_permit_retry(turn, patience(&request.format), || {
        media.get_media_content(request, true)
    })
    .await
}

/// Full-file request for a failed thumbnail; `None` if the request already asked for the file.
pub(crate) fn full_file_fallback(
    request: &MediaRequestParameters,
) -> Option<MediaRequestParameters> {
    matches!(request.format, MediaFormat::Thumbnail(_)).then(|| MediaRequestParameters {
        source: request.source.clone(),
        format: MediaFormat::File,
    })
}
