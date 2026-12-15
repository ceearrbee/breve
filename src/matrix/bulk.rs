//! One change applied to many rooms or events, one request at a time. The client doesn't retry
//! (`retry_limit(1)`). A failed step waits and retries here instead of failing later requests.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Pacing {
    pub(crate) tries: u32,
    /// First wait when there's no `Retry-After`. It doubles each attempt.
    pub(crate) base: Duration,
    /// Longest wait, including a server `Retry-After`.
    pub(crate) most: Duration,
}

pub(crate) const PACING: Pacing = Pacing {
    tries: 3,
    base: Duration::from_secs(1),
    most: Duration::from_secs(30),
};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Retry {
    /// Retry; `Some` is the wait the server asked for.
    After(Option<Duration>),
    Never,
}

impl Retry {
    /// Waits as the server asks on a rate limit, retries on a transport failure or bad gateway,
    /// and treats any other server answer as final.
    pub(crate) fn of(error: &matrix_sdk::Error) -> Self {
        if let Some(limit) = super::media_limiter::rate_limit(error) {
            Self::After(limit.retry_after)
        } else if super::media_limiter::gateway_failure(error) {
            Self::After(None)
        } else if error.as_client_api_error().is_some() {
            Self::Never
        } else {
            Self::After(None)
        }
    }
}

impl Pacing {
    // Wait after attempt `attempt` (counted from 1) failed.
    pub(super) fn wait(self, attempt: u32, asked: Option<Duration>) -> Duration {
        asked
            .unwrap_or_else(|| {
                self.base
                    .saturating_mul(2u32.saturating_pow(attempt.saturating_sub(1).min(8)))
            })
            .min(self.most)
    }
}

/// Returns how many items still failed after every attempt.
pub(crate) async fn each_paced<T, F, Fut>(items: Vec<T>, pacing: Pacing, step: F) -> usize
where
    T: Clone,
    F: FnMut(T) -> Fut,
    Fut: Future<Output = Result<(), Retry>>,
{
    let worked = paced_outcomes(items, pacing, step).await;
    worked.into_iter().filter(|worked| !worked).count()
}

/// Reports per item whether `step` worked within its attempts. A retry reruns only that item.
pub(crate) async fn paced_outcomes<T, F, Fut>(
    items: Vec<T>,
    pacing: Pacing,
    mut step: F,
) -> Vec<bool>
where
    T: Clone,
    F: FnMut(T) -> Fut,
    Fut: Future<Output = Result<(), Retry>>,
{
    let mut outcomes = Vec::with_capacity(items.len());
    for item in items {
        let worked = paced_one(item, pacing, &mut step, None).await;
        outcomes.push(worked.unwrap_or(false));
    }
    outcomes
}

/// Retries `step` on `item` within `pacing`'s attempts and reports whether it worked. Setting
/// `cancel` ends a wait between attempts and yields `None`. A step already running always finishes.
/// A step that fails before a wait also yields `None`, counting as neither done nor failed.
pub(crate) async fn paced_one<T, F, Fut>(
    item: T,
    pacing: Pacing,
    step: &mut F,
    cancel: Option<&AtomicBool>,
) -> Option<bool>
where
    T: Clone,
    F: FnMut(T) -> Fut,
    Fut: Future<Output = Result<(), Retry>>,
{
    let mut attempt = 1;
    loop {
        match step(item.clone()).await {
            Ok(()) => return Some(true),
            Err(Retry::Never) => return Some(false),
            Err(_) if attempt >= pacing.tries => return Some(false),
            Err(Retry::After(asked)) => {
                let wait = tokio::time::sleep(pacing.wait(attempt, asked));
                match cancel {
                    Some(cancel) => {
                        // Check cancel first so a zero wait can't win.
                        tokio::select! {
                            biased;
                            () = stopped(cancel) => return None,
                            () = wait => {}
                        }
                    }
                    None => wait.await,
                }
                attempt += 1;
            }
        }
    }
}

pub(super) async fn stopped(stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

pub(super) fn retry_of(error: &super::room_settings::RoomSettingsError) -> Retry {
    match error {
        super::room_settings::RoomSettingsError::Sdk(error) => Retry::of(error),
        _ => Retry::After(None),
    }
}

// The joined rooms among `ids`. Unknown IDs are dropped.
fn rooms_of(client: &matrix_sdk::Client, ids: &[String]) -> Vec<matrix_sdk::Room> {
    ids.iter()
        .filter_map(|id| crate::matrix::room_by_id(client, id))
        .collect()
}

pub(crate) async fn set_rooms_notif(
    client: &matrix_sdk::Client,
    ids: &[String],
    mode: super::NotifMode,
) -> usize {
    each_paced(rooms_of(client, ids), PACING, |room| async move {
        super::set_room_notif(&room, mode).await.map_err(|error| {
            tracing::warn!(%error, "failed to set room notification mode");
            retry_of(&error)
        })
    })
    .await
}

pub(crate) async fn set_rooms_directory(
    client: &matrix_sdk::Client,
    ids: &[String],
    shown: bool,
) -> usize {
    use matrix_sdk::ruma::api::client::room::Visibility;
    let visibility = if shown {
        Visibility::Public
    } else {
        Visibility::Private
    };
    each_paced(rooms_of(client, ids), PACING, |room| {
        let visibility = visibility.clone();
        async move {
            super::set_directory_visibility(&room, visibility)
                .await
                .map_err(|error| {
                    tracing::warn!(%error, "failed to change room directory entry");
                    retry_of(&error)
                })
        }
    })
    .await
}

pub(crate) async fn mark_rooms_read(
    client: &matrix_sdk::Client,
    ids: &[String],
    public: bool,
) -> usize {
    each_paced(rooms_of(client, ids), PACING, |room| async move {
        super::room_settings::mark_read(&room, public)
            .await
            .map_err(|error| {
                tracing::warn!(%error, "failed to mark room as read");
                retry_of(&error)
            })
    })
    .await
}

pub(crate) fn has_unread(messages: u64, notifications: u64, marked: bool) -> bool {
    messages > 0 || notifications > 0 || marked
}

pub(crate) fn unread_room_ids(client: &matrix_sdk::Client) -> Vec<String> {
    client
        .joined_rooms()
        .into_iter()
        .filter(|room| {
            has_unread(
                room.num_unread_messages(),
                room.num_unread_notifications(),
                room.is_marked_unread(),
            )
        })
        .map(|room| room.room_id().to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn room_without_unread_is_skipped() {
        assert!(!super::has_unread(0, 0, false));
        assert!(super::has_unread(3, 0, false));
        assert!(super::has_unread(0, 1, false));
        assert!(super::has_unread(0, 0, true));
    }

    use super::{each_paced, paced_outcomes, Pacing, Retry};
    use std::cell::RefCell;
    use std::time::Duration;

    const FAST: Pacing = Pacing {
        tries: 3,
        base: Duration::from_millis(1),
        most: Duration::from_millis(5),
    };

    #[tokio::test]
    async fn successful_steps_count_no_failure() {
        let seen = RefCell::new(Vec::new());
        let failed = each_paced(vec![1, 2, 3], FAST, |n| {
            seen.borrow_mut().push(n);
            async { Ok(()) }
        })
        .await;
        assert_eq!(failed, 0);
        assert_eq!(*seen.borrow(), [1, 2, 3], "sequential, in order");
    }

    #[tokio::test]
    async fn each_item_gets_outcome() {
        let calls = RefCell::new(Vec::new());
        let worked = paced_outcomes(vec!["good", "bad", "late"], FAST, |name| {
            calls.borrow_mut().push(name);
            let first = calls.borrow().iter().filter(|seen| **seen == name).count() == 1;
            async move {
                match name {
                    "bad" => Err(Retry::Never),
                    "late" if first => Err(Retry::After(None)),
                    _ => Ok(()),
                }
            }
        })
        .await;
        assert_eq!(worked, [true, false, true]);
        assert_eq!(*calls.borrow(), ["good", "bad", "late", "late"]);
    }

    #[tokio::test]
    async fn failed_step_is_retried() {
        let calls = RefCell::new(0);
        let failed = each_paced(vec![()], FAST, |()| {
            *calls.borrow_mut() += 1;
            let first = *calls.borrow() == 1;
            async move {
                if first {
                    Err(Retry::After(Some(Duration::from_millis(1))))
                } else {
                    Ok(())
                }
            }
        })
        .await;
        assert_eq!(failed, 0);
        assert_eq!(*calls.borrow(), 2);
    }

    #[tokio::test]
    async fn always_failing_step_counts_once() {
        let calls = RefCell::new(Vec::new());
        let failed = each_paced(vec!["bad", "good"], FAST, |name| {
            calls.borrow_mut().push(name);
            async move {
                if name == "bad" {
                    Err(Retry::After(None))
                } else {
                    Ok(())
                }
            }
        })
        .await;
        assert_eq!(failed, 1);
        assert_eq!(*calls.borrow(), ["bad", "bad", "bad", "good"]);
    }

    #[test]
    fn wait_doubles_capped_by_server() {
        let pacing = Pacing {
            tries: 3,
            base: Duration::from_secs(1),
            most: Duration::from_secs(30),
        };
        assert_eq!(pacing.wait(1, None), Duration::from_secs(1));
        assert_eq!(pacing.wait(2, None), Duration::from_secs(2));
        assert_eq!(pacing.wait(40, None), Duration::from_secs(30));
        assert_eq!(
            pacing.wait(1, Some(Duration::from_secs(7))),
            Duration::from_secs(7)
        );
        assert_eq!(
            pacing.wait(1, Some(Duration::from_secs(600))),
            Duration::from_secs(30),
            "Retry-After capped"
        );
    }

    #[tokio::test]
    async fn refused_step_not_retried() {
        let calls = RefCell::new(0);
        let failed = each_paced(vec![()], FAST, |()| {
            *calls.borrow_mut() += 1;
            async { Err(Retry::Never) }
        })
        .await;
        assert_eq!(failed, 1);
        assert_eq!(*calls.borrow(), 1);
    }

    #[test]
    fn rate_limit_waits_refusal_final() {
        use crate::matrix::media_limiter::fixtures::{api_error, limit_data};
        use matrix_sdk::ruma::api::error::ErrorKind;
        use matrix_sdk::ruma::exports::http::StatusCode;
        let limited = api_error(
            StatusCode::TOO_MANY_REQUESTS,
            ErrorKind::LimitExceeded(limit_data(Some(Duration::from_secs(4)))),
            "Too Many Requests",
        );
        assert_eq!(
            Retry::of(&limited),
            Retry::After(Some(Duration::from_secs(4)))
        );
        let refused = api_error(StatusCode::FORBIDDEN, ErrorKind::Forbidden, "No");
        assert_eq!(Retry::of(&refused), Retry::Never);
    }

    #[test]
    fn failed_gateway_is_tried_again() {
        use crate::matrix::media_limiter::fixtures::api_error;
        use matrix_sdk::ruma::api::error::ErrorKind;
        use matrix_sdk::ruma::exports::http::StatusCode;
        for status in [
            StatusCode::BAD_GATEWAY,
            StatusCode::SERVICE_UNAVAILABLE,
            StatusCode::GATEWAY_TIMEOUT,
        ] {
            let error = api_error(status, ErrorKind::Unknown, "down");
            assert_eq!(Retry::of(&error), Retry::After(None), "{status}");
        }
        let internal = api_error(StatusCode::INTERNAL_SERVER_ERROR, ErrorKind::Unknown, "bug");
        assert_eq!(Retry::of(&internal), Retry::Never, "500 not retried");
    }

    #[test]
    fn local_failure_retries_without_wait() {
        let error = matrix_sdk::Error::InsufficientData;
        assert_eq!(Retry::of(&error), Retry::After(None));
    }
}
