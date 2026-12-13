//! Shared media rate limiter with one cooldown, one pacing window and the error classification.
//! The server limits per account, so the sync service shares it.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use tokio::sync::{Semaphore, SemaphorePermit};

use matrix_sdk::ruma::api::error::{ErrorKind, RetryAfter};
use matrix_sdk::ruma::exports::http::StatusCode;

// Minimum gap between request starts while pacing. Simultaneous starts after a cooldown trip a
// per-second limit again.
const MEDIA_START_INTERVAL: Duration = Duration::from_millis(150);
static NEXT_MEDIA_START: Mutex<Option<Instant>> = Mutex::new(None);

// How long starts stay paced after a trip. A server that never limits gets no pacing.
const PACING_WINDOW: Duration = Duration::from_secs(300);
static PACE_MEDIA_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);

const DEFAULT_RATE_LIMIT_COOLDOWN: Duration = Duration::from_secs(30);
// Ceiling for a server `Retry-After`. A bad value can't stop media for hours.
const MAX_RATE_LIMIT_COOLDOWN: Duration = Duration::from_secs(120);

// Deadline of the media pause after a rate limit. A retry into an active limit extends it. One
// cooldown therefore gates every fetch.
static RATE_LIMITED_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);

// Consecutive rate-limit trips with no `Retry-After` since the last media success. Each one
// lengthens the cooldown of `cooldown_for`.
static HINTLESS_TRIPS: Mutex<u32> = Mutex::new(0);

/// In-flight cap for all media requests. Bursts cause HTTP/2 stream resets and refusals. One pool
/// covers the account's single budget.
pub(crate) const MEDIA_CONCURRENCY: usize = 8;
static MEDIA_SEMAPHORE: Semaphore = Semaphore::const_new(MEDIA_CONCURRENCY);

#[expect(clippy::expect_used, reason = "build invariant")]
pub(crate) async fn media_permit() -> SemaphorePermit<'static> {
    MEDIA_SEMAPHORE
        .acquire()
        .await
        .expect("media semaphore is never closed")
}

#[cfg(test)]
pub(crate) fn free_media_permits() -> usize {
    MEDIA_SEMAPHORE.available_permits()
}

/// Pacing rounds a request waits before it releases the permit and the gate, which lets the
/// user retry.
pub(crate) const MEDIA_PACED_ROUNDS: u8 = 8;

fn paced_out(rounds: u8) -> bool {
    rounds > MEDIA_PACED_ROUNDS
}

/// The error of a request that stopped before the network. A retry treats it as final.
pub(crate) fn gave_up(reason: &'static str) -> matrix_sdk::Error {
    matrix_sdk::Error::UnknownError(Box::new(std::io::Error::other(reason)))
}

tokio::task_local! {
    static LIMITED: ();
}

/// Marks `work` as under the limiter. The SDK calls our [`MediaFetcher`] in the same task, and a
/// second permit there would deadlock on its caller's permit. The marker is task-local, so a
/// `tokio::spawn` child isn't marked.
///
/// [`MediaFetcher`]: matrix_sdk::media::MediaFetcher
pub(crate) async fn with_limiter_marked<F: std::future::Future>(work: F) -> F::Output {
    LIMITED.scope((), work).await
}

pub(crate) fn already_limited() -> bool {
    LIMITED.try_with(|()| ()).is_ok()
}

// Longest cooldown a `WaitLimit::Brief` request waits for. It holds one of the
// `MEDIA_CONCURRENCY` permits while sleeping.
const MAX_COOLDOWN_WAIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WaitLimit {
    Patient,
    /// Refuses at once if the cooldown exceeds [`MAX_COOLDOWN_WAIT`]. Used for SDK-started
    /// fetches, which hold a permit and can be asked again.
    Brief,
}

/// Waits for the cooldown, then a paced start after a recent refusal. Every round counts, cooldown
/// sleeps too: each trip moves the deadline. After [`MEDIA_PACED_ROUNDS`] rounds the request gives
/// back the permit.
pub(crate) async fn wait_for_window(limit: WaitLimit) -> Result<(), matrix_sdk::Error> {
    let mut rounds = 0u8;
    loop {
        if let Some(wait) = cooldown_remaining() {
            if limit == WaitLimit::Brief && wait > MAX_COOLDOWN_WAIT {
                return Err(gave_up("the media cooldown is longer than a fetch waits"));
            }
            rounds += 1;
            if paced_out(rounds) {
                tracing::warn!(rounds, "media request stopped waiting out cooldown");
                return Err(gave_up("the media cooldown never cleared"));
            }
            tokio::time::sleep(wait).await;
            continue;
        }
        if pacing_active() {
            tokio::time::sleep(reserve_media_start()).await;
            if media_in_cooldown() {
                rounds += 1;
                if paced_out(rounds) {
                    tracing::warn!(rounds, "media request stopped waiting for window");
                    return Err(gave_up("the media pacing window never opened"));
                }
                continue;
            }
        }
        return Ok(());
    }
}

/// Runs one request under the cooldown, paced start and permit. A rate limit in the answer trips
/// the cooldown. Retrying fetches use the parts directly so each attempt waits. Past
/// [`MEDIA_PACED_ROUNDS`] the permit goes back with [`gave_up`].
pub(crate) async fn under_media_limiter<T, Fut>(
    work: impl FnOnce() -> Fut,
) -> Result<T, matrix_sdk::Error>
where
    Fut: std::future::Future<Output = Result<T, matrix_sdk::Error>>,
{
    let _permit = media_permit().await;
    wait_for_window(WaitLimit::Brief).await?;
    match with_limiter_marked(work()).await {
        Ok(value) => {
            note_media_ok();
            Ok(value)
        }
        Err(error) => {
            if let Some(limit) = rate_limit(&error) {
                note_rate_limited(limit.retry_after);
            }
            Err(error)
        }
    }
}

fn pacing_active() -> bool {
    crate::support::locks::lock(&PACE_MEDIA_UNTIL).is_some_and(|until| Instant::now() < until)
}

fn reserve_media_start() -> Duration {
    let now = Instant::now();
    let mut slot = crate::support::locks::lock(&NEXT_MEDIA_START);
    let start = slot.map_or(now, |next| next.max(now));
    *slot = Some(start + MEDIA_START_INTERVAL);
    start.saturating_duration_since(now)
}

pub(crate) fn cooldown_remaining() -> Option<Duration> {
    let until = *crate::support::locks::lock(&RATE_LIMITED_UNTIL);
    until.and_then(|deadline| deadline.checked_duration_since(Instant::now()))
}

/// Lets callers skip an avatar attempt that would fail.
pub(crate) fn media_in_cooldown() -> bool {
    cooldown_remaining().is_some()
}

fn extend_cooldown(now: Instant, deadline: Instant) {
    let mut slot = crate::support::locks::lock(&RATE_LIMITED_UNTIL);
    if !slot.is_some_and(|existing| existing >= deadline) {
        *slot = Some(deadline);
    }
    drop(slot);
    let pace_until = now + PACING_WINDOW;
    let mut pace = crate::support::locks::lock(&PACE_MEDIA_UNTIL);
    if !pace.is_some_and(|existing| existing >= pace_until) {
        *pace = Some(pace_until);
    }
}

pub(crate) fn note_rate_limited(retry_after: Option<Duration>) {
    let trips = {
        let mut trips = crate::support::locks::lock(&HINTLESS_TRIPS);
        if retry_after.is_none() {
            *trips = trips.saturating_add(1);
        }
        *trips
    };
    let now = Instant::now();
    extend_cooldown(now, now + cooldown_for(retry_after, trips.max(1)));
}

/// Pauses all media for `pause`. The pause is uncapped here, and the sync service bounds it after
/// an account rate limit.
pub(crate) fn pause_all(pause: Duration) {
    let now = Instant::now();
    extend_cooldown(now, now + pause);
}

pub(crate) fn note_media_ok() {
    *crate::support::locks::lock(&HINTLESS_TRIPS) = 0;
}

// A server `Retry-After` is capped. With none, the default doubles per consecutive trip, up to
// the same cap.
fn cooldown_for(retry_after: Option<Duration>, consecutive_trips: u32) -> Duration {
    match retry_after {
        Some(hint) => hint.min(MAX_RATE_LIMIT_COOLDOWN),
        None => DEFAULT_RATE_LIMIT_COOLDOWN
            .saturating_mul(2u32.saturating_pow(consecutive_trips.saturating_sub(1).min(8)))
            .min(MAX_RATE_LIMIT_COOLDOWN),
    }
}

pub(crate) struct RateLimited {
    pub(crate) retry_after: Option<Duration>,
}

/// `M_LIMIT_EXCEEDED` or any bare 429 (an account block can answer 429 with a non-standard
/// errcode). `M_LIMIT_EXCEEDED` in a 5xx is a remote refusal of one federated file. See
/// [`remote_rate_limit`].
pub(crate) fn rate_limit(error: &matrix_sdk::Error) -> Option<RateLimited> {
    let server_fault = error
        .as_client_api_error()
        .is_some_and(|api| api.status_code.is_server_error());
    if let Some(ErrorKind::LimitExceeded(data)) = error.client_api_error_kind() {
        if server_fault {
            return None;
        }
        return Some(RateLimited {
            retry_after: match data.retry_after {
                Some(RetryAfter::Delay(delay)) => Some(delay),
                Some(RetryAfter::DateTime(at)) => {
                    at.duration_since(std::time::SystemTime::now()).ok()
                }
                None => None,
            },
        });
    }
    let api = error.as_client_api_error()?;
    (api.status_code == StatusCode::TOO_MANY_REQUESTS).then_some(RateLimited { retry_after: None })
}

/// An API error for this URI (404, 500) is definitive, so only transport failures retry. Rate
/// limits are never definitive.
pub(crate) fn definitive_server_error(error: &matrix_sdk::Error) -> bool {
    if is_local_media_miss(error) || malformed_media_uri(error) {
        return true;
    }
    if remote_rate_limit(error) {
        return false;
    }
    // A failed gateway or a server that isn't up says nothing about the file.
    error.as_client_api_error().is_some() && rate_limit(error).is_none() && !gateway_failure(error)
}

/// A 502, 503 or 504 answer, which means the same request can work later.
pub(crate) fn gateway_failure(error: &matrix_sdk::Error) -> bool {
    error
        .as_client_api_error()
        .is_some_and(|api| matches!(api.status_code.as_u16(), 502..=504))
}

/// A remote server's limit on one federated file (`M_LIMIT_EXCEEDED` in a 5xx). It pauses no media
/// and isn't definitive.
pub(crate) fn remote_rate_limit(error: &matrix_sdk::Error) -> bool {
    let server_fault = error
        .as_client_api_error()
        .is_some_and(|api| api.status_code.is_server_error());
    server_fault
        && matches!(
            error.client_api_error_kind(),
            Some(ErrorKind::LimitExceeded(_))
        )
}

/// Whether the source isn't an `mxc://` URI, such as an `https://` avatar URL. The SDK refuses
/// it before sending, so neither a retry nor the fallback helps.
pub(crate) fn malformed_media_uri(error: &matrix_sdk::Error) -> bool {
    matches!(error, matrix_sdk::Error::Identifier(_))
}

// The local store answers "local-only media content was not found", and a retry reads the same
// empty store.
fn is_local_media_miss(error: &matrix_sdk::Error) -> bool {
    matches!(
        error,
        matrix_sdk::Error::Media(matrix_sdk::media::MediaError::LocalMediaNotFound)
    )
}

#[cfg(test)]
pub(crate) mod fixtures {
    use std::time::Duration;

    use matrix_sdk::ruma::api::client::uiaa::UiaaResponse;
    use matrix_sdk::ruma::api::error::{
        ErrorBody, ErrorKind, FromHttpResponseError, LimitExceededErrorData, RetryAfter,
        StandardErrorBody,
    };
    use matrix_sdk::ruma::exports::http::StatusCode;
    use matrix_sdk::HttpError;

    pub(crate) fn api_error(
        status: StatusCode,
        kind: ErrorKind,
        message: &str,
    ) -> matrix_sdk::Error {
        let body = ErrorBody::Standard(StandardErrorBody::new(kind, message.to_owned()));
        let matrix_error = body.into_error(status);
        matrix_sdk::Error::Http(Box::new(HttpError::from(Box::new(
            FromHttpResponseError::Server(UiaaResponse::MatrixError(matrix_error)),
        ))))
    }

    pub(crate) fn limit_data(retry_after: Option<Duration>) -> LimitExceededErrorData {
        let mut data = LimitExceededErrorData::new();
        data.retry_after = retry_after.map(RetryAfter::Delay);
        data
    }

    pub(crate) fn remote_refusal() -> matrix_sdk::Error {
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            ErrorKind::LimitExceeded(limit_data(None)),
            "Rate Limited",
        )
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::ruma::exports::http::StatusCode;

    use super::fixtures::{api_error, limit_data};
    use super::*;

    #[test]
    // A clock ahead of the server's makes every date look past, so the rate limit carries no hint
    // and keeps the hintless backoff. A zero wait would retry at once.
    fn past_retry_date_no_hint() {
        let mut data = limit_data(None);
        data.retry_after = Some(RetryAfter::DateTime(
            std::time::SystemTime::now() - Duration::from_secs(30),
        ));
        let error = api_error(
            StatusCode::TOO_MANY_REQUESTS,
            ErrorKind::LimitExceeded(data),
            "Too Many Requests",
        );
        let limited = rate_limit(&error).expect("a rate limit");
        assert_eq!(limited.retry_after, None);
    }

    #[test]
    fn plain_500_is_definitive() {
        let error = api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            ErrorKind::Unknown,
            "Unexpected Error",
        );
        assert!(definitive_server_error(&error));
        assert!(rate_limit(&error).is_none());
    }

    #[test]
    fn down_server_is_not_definitive() {
        for status in [
            StatusCode::BAD_GATEWAY,
            StatusCode::SERVICE_UNAVAILABLE,
            StatusCode::GATEWAY_TIMEOUT,
        ] {
            let error = api_error(status, ErrorKind::Unknown, "down");
            assert!(!definitive_server_error(&error), "{status}");
        }
    }

    #[test]
    fn local_media_miss_definitive() {
        let error = matrix_sdk::Error::Media(matrix_sdk::media::MediaError::LocalMediaNotFound);
        assert!(definitive_server_error(&error));
        assert!(rate_limit(&error).is_none());
    }

    fn malformed_uri_error() -> matrix_sdk::Error {
        let uri = matrix_sdk::ruma::OwnedMxcUri::from("https://example.org/avatar.png");
        matrix_sdk::Error::Identifier(matrix_sdk::IdParseError::InvalidMxcUri(
            uri.parts().expect_err("the URI is not an mxc:// one"),
        ))
    }

    #[test]
    fn malformed_uri_definitive_not_limited() {
        let error = malformed_uri_error();
        assert!(definitive_server_error(&error));
        assert!(malformed_media_uri(&error));
        assert!(rate_limit(&error).is_none());
    }

    #[test]
    fn server_failure_not_malformed() {
        let error = api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            ErrorKind::Unknown,
            "Unexpected Error",
        );
        assert!(!malformed_media_uri(&error));
    }

    #[test]
    fn bare_429_limit_not_definitive() {
        let error = api_error(
            StatusCode::TOO_MANY_REQUESTS,
            ErrorKind::Unknown,
            "Server is unavailable",
        );
        let limit = rate_limit(&error).expect("429 must classify as a rate limit");
        assert!(limit.retry_after.is_none());
        assert!(!definitive_server_error(&error));
    }

    #[test]
    fn limit_500_is_remote_refusal() {
        let error = api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            ErrorKind::LimitExceeded(limit_data(None)),
            "Rate Limited",
        );
        assert!(remote_rate_limit(&error));
        assert!(rate_limit(&error).is_none(), "no pause");
        assert!(!definitive_server_error(&error), "remote says try later");
    }

    #[test]
    fn only_5xx_limit_is_remote() {
        for (status, kind) in [
            (
                StatusCode::TOO_MANY_REQUESTS,
                ErrorKind::LimitExceeded(limit_data(None)),
            ),
            (StatusCode::INTERNAL_SERVER_ERROR, ErrorKind::Unknown),
            (StatusCode::NOT_FOUND, ErrorKind::NotFound),
        ] {
            let error = api_error(status, kind, "nope");
            assert!(!remote_rate_limit(&error), "{status}");
        }
    }

    #[test]
    fn limit_429_is_our_limit() {
        let error = api_error(
            StatusCode::TOO_MANY_REQUESTS,
            ErrorKind::LimitExceeded(limit_data(Some(Duration::from_secs(3)))),
            "Too Many Requests",
        );
        let limit = rate_limit(&error).expect("429 M_LIMIT_EXCEEDED is a rate limit");
        assert_eq!(limit.retry_after, Some(Duration::from_secs(3)));
        assert!(!definitive_server_error(&error));
    }

    #[tokio::test]
    async fn unmarked_work_not_limited() {
        assert!(!already_limited());
    }

    #[tokio::test]
    async fn marker_reaches_work_it_wraps() {
        with_limiter_marked(async {
            assert!(already_limited(), "the work is marked");
            with_limiter_marked(async {
                assert!(already_limited(), "nested work marked");
            })
            .await;
        })
        .await;
    }

    #[tokio::test]
    async fn limiter_marks_work_it_runs() {
        under_media_limiter(|| async {
            assert!(already_limited());
            Ok::<(), matrix_sdk::Error>(())
        })
        .await
        .expect("the work ran");
    }

    #[test]
    fn wait_for_window_ends() {
        assert!(!paced_out(0));
        assert!(!paced_out(MEDIA_PACED_ROUNDS));
        assert!(paced_out(MEDIA_PACED_ROUNDS + 1));
        assert!(paced_out(u8::MAX));
    }

    #[tokio::test]
    async fn long_cooldown_refused() {
        note_rate_limited(Some(Duration::from_secs(120)));
        let result: Result<(), _> = under_media_limiter(|| async {
            unreachable!("the work must not run under a long cooldown")
        })
        .await;
        assert!(result.is_err(), "answers at once");
    }

    #[tokio::test]
    async fn patient_wait_sits_out_cooldown() {
        note_rate_limited(Some(Duration::from_secs(120)));
        // A brief wait gives up at once. The patient one still waits a second later, far past any
        // scheduling delay.
        let still_waiting =
            tokio::time::timeout(Duration::from_secs(1), wait_for_window(WaitLimit::Patient))
                .await
                .is_err();
        assert!(still_waiting, "patient wait persists");
    }

    #[tokio::test]
    async fn patient_wait_deadline_moves() {
        note_rate_limited(Some(Duration::from_millis(30)));
        let rearm = tokio::spawn(async {
            loop {
                note_rate_limited(Some(Duration::from_millis(30)));
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        let result = wait_for_window(WaitLimit::Patient).await;
        rearm.abort();
        assert!(result.is_err(), "wait ends");
    }

    // This test uses the real clock. A paused clock jumps through the sleep and opens the window.
    #[tokio::test]
    async fn closed_window_returns_permit() {
        // Set here too: a free permit doesn't yield, so the first check would find an open window.
        note_rate_limited(Some(Duration::from_millis(30)));
        let rearm = tokio::spawn(async {
            loop {
                note_rate_limited(Some(Duration::from_millis(30)));
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        let result: Result<(), _> = under_media_limiter(|| async {
            unreachable!("the work must not run while the window is shut")
        })
        .await;
        rearm.abort();
        assert!(result.is_err(), "permit returned");
    }

    #[tokio::test]
    async fn limiter_bounds_concurrent_media_requests() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let live = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let tasks: Vec<_> = (0..MEDIA_CONCURRENCY * 3)
            .map(|_| {
                let (live, peak) = (live.clone(), peak.clone());
                tokio::spawn(async move {
                    under_media_limiter(|| async {
                        let now = live.fetch_add(1, Ordering::SeqCst) + 1;
                        peak.fetch_max(now, Ordering::SeqCst);
                        tokio::task::yield_now().await;
                        live.fetch_sub(1, Ordering::SeqCst);
                        Ok::<(), matrix_sdk::Error>(())
                    })
                    .await
                })
            })
            .collect();
        for task in tasks {
            task.await.expect("task panicked").expect("work failed");
        }
        let peak = peak.load(Ordering::SeqCst);
        assert!(peak > 0, "work ran");
        assert!(
            peak <= MEDIA_CONCURRENCY,
            "{peak} ran over {MEDIA_CONCURRENCY} permits"
        );
    }

    #[test]
    fn pause_all_gates_media_pacing() {
        assert!(!media_in_cooldown());
        pause_all(Duration::from_secs(300));
        assert!(media_in_cooldown());
        let remaining = cooldown_remaining().expect("cooldown must be active");
        assert!(remaining > Duration::from_secs(290));
        assert!(pacing_active());
    }

    #[test]
    fn pause_all_never_shortens() {
        pause_all(Duration::from_secs(100));
        pause_all(Duration::from_secs(5));
        let remaining = cooldown_remaining().expect("cooldown must be active");
        assert!(remaining > Duration::from_secs(90));
    }

    #[test]
    fn pacing_off_until_rate_limit() {
        assert!(!pacing_active());
        note_rate_limited(Some(Duration::from_secs(1)));
        assert!(pacing_active());
    }

    #[test]
    fn media_starts_paced_not_bursted() {
        let first = reserve_media_start();
        let second = reserve_media_start();
        let third = reserve_media_start();
        let slack = Duration::from_millis(50);
        assert!(second + slack >= first + MEDIA_START_INTERVAL);
        assert!(third > second);
    }

    #[test]
    fn cooldown_honors_hint_within_bounds() {
        assert_eq!(cooldown_for(None, 1), DEFAULT_RATE_LIMIT_COOLDOWN);
        assert_eq!(
            cooldown_for(Some(Duration::from_secs(2)), 1),
            Duration::from_secs(2)
        );
        assert_eq!(
            cooldown_for(Some(Duration::from_secs(7200)), 1),
            MAX_RATE_LIMIT_COOLDOWN
        );
    }

    #[test]
    fn hintless_cooldown_escalates() {
        assert_eq!(cooldown_for(None, 1), DEFAULT_RATE_LIMIT_COOLDOWN);
        assert_eq!(cooldown_for(None, 2), DEFAULT_RATE_LIMIT_COOLDOWN * 2);
        assert_eq!(cooldown_for(None, 3), MAX_RATE_LIMIT_COOLDOWN);
        assert_eq!(cooldown_for(None, 20), MAX_RATE_LIMIT_COOLDOWN);
        // A hinted trip doesn't escalate: the server gave the exact window.
        assert_eq!(
            cooldown_for(Some(Duration::from_secs(5)), 3),
            Duration::from_secs(5)
        );
    }
}
