//! Tracks which optional endpoints the homeserver serves. Callers ask here before sending.
//! A "not served" answer is kept for [`NOT_SERVED_FOR`]. The log names the endpoint, never a path.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const NOT_SERVED_FOR: Duration = Duration::from_hours(6);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Endpoint {
    /// MSC3266, stable in Matrix 1.15.
    RoomSummary,
    /// `timestamp_to_event`, stable in Matrix 1.6.
    TimestampToEvent,
    /// MSC2666, stable in Matrix 1.19.
    MutualRooms,
    /// `/relations`, stable in Matrix 1.3, for stable-poll votes.
    Relations,
    /// MSC3814, at its unstable path.
    DehydratedDevice,
    /// MSC4306, at the unstable path.
    ThreadSubscription,
    /// MSC4140, at the unstable path.
    DelayedEvents,
    /// MSC4151, stable in Matrix 1.13.
    ReportRoom,
    /// `GET /rooms/{id}/aliases`.
    LocalAliases,
    /// `GET /thirdparty/protocols`, the bridged networks.
    ThirdPartyProtocols,
}

impl Endpoint {
    pub(crate) const ALL: [Self; 10] = [
        Self::RoomSummary,
        Self::TimestampToEvent,
        Self::MutualRooms,
        Self::Relations,
        Self::DehydratedDevice,
        Self::ThreadSubscription,
        Self::DelayedEvents,
        Self::ReportRoom,
        Self::LocalAliases,
        Self::ThirdPartyProtocols,
    ];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::RoomSummary => "room summary (MSC3266)",
            Self::TimestampToEvent => "timestamp_to_event",
            Self::MutualRooms => "mutual rooms (MSC2666)",
            Self::Relations => "relations",
            Self::DehydratedDevice => "dehydrated device (MSC3814)",
            Self::ThreadSubscription => "thread subscriptions (MSC4306)",
            Self::DelayedEvents => "delayed events (MSC4140)",
            Self::ReportRoom => "room report (MSC4151)",
            Self::LocalAliases => "local room aliases",
            Self::ThirdPartyProtocols => "third-party protocols",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    Served,
    NotServed,
}

// Each verdict with the time it was first recorded.
type Verdicts = HashMap<(String, Endpoint), (Verdict, Instant)>;

static VERDICTS: LazyLock<Mutex<Verdicts>> = LazyLock::new(Mutex::default);

fn verdicts() -> MutexGuard<'static, Verdicts> {
    crate::support::locks::lock(&VERDICTS)
}

// A "not served" verdict older than `NOT_SERVED_FOR` is unknown again.
fn live(entry: Option<&(Verdict, Instant)>, now: Instant) -> Option<Verdict> {
    let &(verdict, since) = entry?;
    let expired =
        verdict == Verdict::NotServed && now.saturating_duration_since(since) >= NOT_SERVED_FOR;
    (!expired).then_some(verdict)
}

pub(crate) fn verdict(homeserver: &str, endpoint: Endpoint) -> Option<Verdict> {
    live(
        verdicts().get(&(homeserver.to_owned(), endpoint)),
        Instant::now(),
    )
}

pub(crate) fn not_served_names(homeserver: &str) -> Vec<&'static str> {
    Endpoint::ALL
        .into_iter()
        .filter(|endpoint| not_served(homeserver, *endpoint))
        .map(Endpoint::name)
        .collect()
}

pub(crate) fn not_served(homeserver: &str, endpoint: Endpoint) -> bool {
    verdict(homeserver, endpoint) == Some(Verdict::NotServed)
}

// Returns true for a "not served" that wasn't in force before. A repeat keeps its first time
// and still expires.
fn record_at(
    verdicts: &mut Verdicts,
    key: (String, Endpoint),
    verdict: Verdict,
    now: Instant,
) -> bool {
    let before = live(verdicts.get(&key), now);
    let first = verdict == Verdict::NotServed && before != Some(Verdict::NotServed);
    if first || verdict == Verdict::Served {
        verdicts.insert(key, (verdict, now));
    }
    first
}

pub(crate) fn record(homeserver: &str, endpoint: Endpoint, verdict: Verdict) -> bool {
    let first = record_at(
        &mut verdicts(),
        (homeserver.to_owned(), endpoint),
        verdict,
        Instant::now(),
    );
    if first {
        tracing::info!(
            homeserver = %crate::logging::scoped(homeserver),
            endpoint = endpoint.name(),
            "homeserver does not serve endpoint; Breve stops asking for six hours"
        );
    }
    first
}

/// `M_UNRECOGNIZED` means no route. `M_NOT_FOUND` doesn't: a room summary gives it for a room the
/// user can't see. The spec requires only `errcode`, and ruma reads a body without `error` as plain
/// JSON, which counts too.
pub(crate) fn is_unrecognized(error: &matrix_sdk::HttpError) -> bool {
    use matrix_sdk::ruma::api::error::{ErrorBody, ErrorKind};
    if matches!(error.client_api_error_kind(), Some(ErrorKind::Unrecognized)) {
        return true;
    }
    error
        .as_client_api_error()
        .is_some_and(|api| match &api.body {
            ErrorBody::Json(json) => json.get("errcode") == Some(&"M_UNRECOGNIZED".into()),
            _ => false,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    // The match has no wildcard, so a new variant doesn't compile until it joins the cycle.
    fn next(endpoint: Endpoint) -> Endpoint {
        match endpoint {
            Endpoint::RoomSummary => Endpoint::TimestampToEvent,
            Endpoint::TimestampToEvent => Endpoint::MutualRooms,
            Endpoint::MutualRooms => Endpoint::Relations,
            Endpoint::Relations => Endpoint::DehydratedDevice,
            Endpoint::DehydratedDevice => Endpoint::ThreadSubscription,
            Endpoint::ThreadSubscription => Endpoint::DelayedEvents,
            Endpoint::DelayedEvents => Endpoint::ReportRoom,
            Endpoint::ReportRoom => Endpoint::LocalAliases,
            Endpoint::LocalAliases => Endpoint::ThirdPartyProtocols,
            Endpoint::ThirdPartyProtocols => Endpoint::RoomSummary,
        }
    }

    #[test]
    fn all_holds_every_endpoint() {
        let mut seen = vec![Endpoint::ALL[0]];
        let mut at = next(Endpoint::ALL[0]);
        while at != Endpoint::ALL[0] {
            seen.push(at);
            at = next(at);
        }
        assert_eq!(seen.len(), Endpoint::ALL.len());
        assert!(seen.iter().all(|endpoint| Endpoint::ALL.contains(endpoint)));
    }

    #[test]
    fn only_unrecognized_is_missing() {
        use crate::matrix::media_limiter::fixtures::{api_error, limit_data};
        use matrix_sdk::ruma::api::error::ErrorKind;
        use matrix_sdk::ruma::exports::http::StatusCode;
        let http = |error: matrix_sdk::Error| match error {
            matrix_sdk::Error::Http(http) => *http,
            _ => unreachable!("the fixture is an HTTP error"),
        };
        let unrecognized = api_error(StatusCode::NOT_FOUND, ErrorKind::Unrecognized, "No");
        assert!(is_unrecognized(&http(unrecognized)));
        let not_found = api_error(StatusCode::NOT_FOUND, ErrorKind::NotFound, "No room");
        assert!(!is_unrecognized(&http(not_found)));
        let limited = api_error(
            StatusCode::TOO_MANY_REQUESTS,
            ErrorKind::LimitExceeded(limit_data(None)),
            "Slow down",
        );
        assert!(!is_unrecognized(&http(limited)));
        let transport = reqwest::Client::new()
            .get("not a url")
            .build()
            .expect_err("an address with no scheme does not build");
        assert!(!is_unrecognized(&matrix_sdk::HttpError::Reqwest(transport)));
    }

    #[test]
    fn unknown_before_first_answer() {
        assert_eq!(
            verdict("https://first.example.org/", Endpoint::RoomSummary),
            None
        );
        assert!(!not_served(
            "https://first.example.org/",
            Endpoint::RoomSummary
        ));
    }

    #[test]
    fn verdict_kept_per_homeserver_endpoint() {
        let here = "https://kept.example.org/";
        record(here, Endpoint::TimestampToEvent, Verdict::NotServed);
        assert!(not_served(here, Endpoint::TimestampToEvent));
        assert!(!not_served(here, Endpoint::RoomSummary), "another endpoint");
        assert!(
            !not_served("https://other.example.org/", Endpoint::TimestampToEvent),
            "another homeserver"
        );
    }

    #[test]
    fn only_first_not_served_new() {
        let here = "https://once.example.org/";
        assert!(record(here, Endpoint::MutualRooms, Verdict::NotServed));
        assert!(!record(here, Endpoint::MutualRooms, Verdict::NotServed));
        assert!(!record(here, Endpoint::MutualRooms, Verdict::Served));
    }

    fn key(name: &str) -> (String, Endpoint) {
        (name.to_owned(), Endpoint::Relations)
    }

    #[test]
    fn unserved_expires_in_six_hours() {
        let start = Instant::now();
        let mut map = Verdicts::new();
        assert!(record_at(&mut map, key("a"), Verdict::NotServed, start));
        let almost = (start + NOT_SERVED_FOR)
            .checked_sub(Duration::from_secs(1))
            .expect("a later instant");
        assert_eq!(live(map.get(&key("a")), almost), Some(Verdict::NotServed));
        assert_eq!(live(map.get(&key("a")), start + NOT_SERVED_FOR), None);
    }

    #[test]
    fn served_verdict_does_not_expire() {
        let start = Instant::now();
        let mut map = Verdicts::new();
        record_at(&mut map, key("a"), Verdict::Served, start);
        let later = start + NOT_SERVED_FOR * 10;
        assert_eq!(live(map.get(&key("a")), later), Some(Verdict::Served));
    }

    #[test]
    fn expired_not_served_restarts() {
        let start = Instant::now();
        let mut map = Verdicts::new();
        assert!(record_at(&mut map, key("a"), Verdict::NotServed, start));
        let later = start + NOT_SERVED_FOR + Duration::from_secs(1);
        assert!(record_at(&mut map, key("a"), Verdict::NotServed, later));
        let after = (later + NOT_SERVED_FOR)
            .checked_sub(Duration::from_secs(1))
            .expect("a later instant");
        assert_eq!(live(map.get(&key("a")), after), Some(Verdict::NotServed));
    }

    #[test]
    fn repeat_not_served_no_extension() {
        let start = Instant::now();
        let mut map = Verdicts::new();
        record_at(&mut map, key("a"), Verdict::NotServed, start);
        let half = start + NOT_SERVED_FOR / 2;
        assert!(!record_at(&mut map, key("a"), Verdict::NotServed, half));
        assert_eq!(live(map.get(&key("a")), start + NOT_SERVED_FOR), None);
    }

    #[test]
    fn served_replaces_not_served() {
        let start = Instant::now();
        let mut map = Verdicts::new();
        record_at(&mut map, key("a"), Verdict::NotServed, start);
        record_at(&mut map, key("a"), Verdict::Served, start);
        assert_eq!(live(map.get(&key("a")), start), Some(Verdict::Served));
    }

    #[test]
    fn answer_is_kept() {
        let here = "https://paths.example.org/";
        record(here, Endpoint::MutualRooms, Verdict::Served);
        assert_eq!(verdict(here, Endpoint::MutualRooms), Some(Verdict::Served));
    }
}
