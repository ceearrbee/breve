use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use matrix_sdk::media::MediaRequestParameters;
use matrix_sdk::ruma::{MxcUri, OwnedMxcUri};

// How long a definitive failure stops fetches of a URI. A host that recovers then gets a retry.
const MXC_FAILURE_TTL: Duration = Duration::from_secs(600);

/// Short TTL for a transient refusal: the file is probably available again soon.
pub(super) const MXC_DEFER_TTL: Duration = Duration::from_secs(45);

/// Wait for every file of an origin server after it refuses one (`M_LIMIT_EXCEEDED` from our
/// homeserver). The refusal applies to the whole host.
pub(super) const SERVER_DEFER_TTL: Duration = Duration::from_secs(30);

// Entry cap per failure map. An event can name any number of broken URIs and servers, and an
// entry expires only when its key is read again.
const MEMO_LIMIT: usize = 4096;

fn insert_bounded<K, V>(memo: &mut HashMap<K, V>, key: K, value: V, at: impl Fn(&V) -> Instant)
where
    K: Clone + Eq + std::hash::Hash,
{
    if memo.len() >= MEMO_LIMIT && !memo.contains_key(&key) {
        let oldest = memo
            .iter()
            .min_by_key(|(_, value)| at(value))
            .map(|(key, _)| key.clone());
        if let Some(oldest) = oldest {
            memo.remove(&oldest);
        }
    }
    memo.insert(key, value);
}

// URIs whose last fetch had a definitive server error, with the time. One failure answers for
// all the rows that show the same avatar.
static FAILED_MXCS: LazyLock<Mutex<HashMap<OwnedMxcUri, Instant>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

// Like `FAILED_MXCS` for transient remote refusals, with `MXC_DEFER_TTL`. Callers retry later.
static DEFERRED_MXCS: LazyLock<Mutex<HashMap<OwnedMxcUri, Instant>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

// Gap between images of one origin server as its deferral drains. A backlog that returns at
// once would trigger the deferral again. Each image gets its own slot.
const SERVER_DRAIN_INTERVAL: Duration = Duration::from_millis(750);

/// Transport failures (reset, timeout) say nothing about the host. They retry sooner than
/// refusals.
pub(super) const TRANSIENT_RETRY_DELAY: Duration = Duration::from_secs(10);

// Cap on the deferral, so a server that recovers is still tried within the session.
const MAX_SERVER_DEFER_TTL: Duration = Duration::from_secs(300);

// Start time and consecutive refusals of one origin server. The count sets the length.
// See `server_defer_ttl`.
#[derive(Clone, Copy)]
struct HostDeferral {
    at: Instant,
    refusals: u32,
}

static DEFERRED_SERVERS: LazyLock<Mutex<HashMap<String, HostDeferral>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

// Base window, doubled for each consecutive refusal, up to a maximum.
fn server_defer_ttl(refusals: u32) -> Duration {
    SERVER_DEFER_TTL
        .saturating_mul(2u32.saturating_pow(refusals.saturating_sub(1).min(8)))
        .min(MAX_SERVER_DEFER_TTL)
}

static DRAIN_SLOTS: LazyLock<Mutex<HashMap<String, Instant>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

// One gate per URI. Many rows can bind one image at once. It is held for the whole fetch, and
// the others then read the cache or the stored failure.
static IN_FLIGHT: LazyLock<Mutex<HashMap<OwnedMxcUri, std::sync::Arc<tokio::sync::Mutex<()>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

// One gate per origin server. Each host gets one media fetch at a time. Parallel
// federation fetches make a remote server refuse all of them with a 500 and `M_LIMIT_EXCEEDED`.
static SERVER_GATES: LazyLock<Mutex<HashMap<String, std::sync::Arc<tokio::sync::Mutex<()>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// The shared gate for `uri`'s origin server, or `None` if the URI has no server. Prunes idle
/// entries on the way in.
pub(super) fn server_gate(uri: &MxcUri) -> Option<std::sync::Arc<tokio::sync::Mutex<()>>> {
    let (server, _) = uri.parts().ok()?;
    let mut gates = crate::support::locks::lock(&SERVER_GATES);
    gates.retain(|_, gate| std::sync::Arc::strong_count(gate) > 1);
    Some(gates.entry(server.to_string()).or_default().clone())
}

/// The shared gate for `uri`. Removes idle entries to keep the map bounded.
pub(super) fn uri_gate(uri: &MxcUri) -> std::sync::Arc<tokio::sync::Mutex<()>> {
    let mut gates = crate::support::locks::lock(&IN_FLIGHT);
    gates.retain(|_, gate| std::sync::Arc::strong_count(gate) > 1);
    gates.entry(uri.to_owned()).or_default().clone()
}

pub(super) fn suppression_active(failed_at: Instant, now: Instant, ttl: Duration) -> bool {
    now.saturating_duration_since(failed_at) <= ttl
}

fn suppression_remaining(at: Instant, now: Instant, ttl: Duration) -> Option<Duration> {
    ttl.checked_sub(now.saturating_duration_since(at))
        .filter(|left| !left.is_zero())
}

/// A remote rate limit says nothing about the file. It doesn't count toward the one-day
/// give-up. The host's fault counts instead.
pub(super) fn note_mxc_deferred(uri: &MxcUri) {
    insert_bounded(
        &mut crate::support::locks::lock(&DEFERRED_MXCS),
        uri.to_owned(),
        Instant::now(),
        |at| *at,
    );
}

// `None` once ended. Removes the expired entry.
fn mxc_deferred_for(uri: &MxcUri) -> Option<Duration> {
    let mut deferred = crate::support::locks::lock(&DEFERRED_MXCS);
    let at = deferred.get(uri).copied()?;
    let left = suppression_remaining(at, Instant::now(), MXC_DEFER_TTL);
    if left.is_none() {
        deferred.remove(uri);
    }
    left
}

/// Defers every file of the origin server. See [`server_defer_ttl`].
pub(super) fn note_server_deferred(uri: &MxcUri) {
    let Ok((server, _)) = uri.parts() else {
        return;
    };
    let mut deferred = crate::support::locks::lock(&DEFERRED_SERVERS);
    let refusals = deferred
        .get(server.as_str())
        .map_or(1, |host| host.refusals.saturating_add(1));
    insert_bounded(
        &mut deferred,
        server.to_string(),
        HostDeferral {
            at: Instant::now(),
            refusals,
        },
        |host| host.at,
    );
}

/// Ends the host's deferral and refusal count.
pub(super) fn note_server_ok(uri: &MxcUri) {
    let Ok((server, _)) = uri.parts() else {
        return;
    };
    crate::support::locks::lock(&DEFERRED_SERVERS).remove(server.as_str());
}

fn server_deferred_for(uri: &MxcUri) -> Option<Duration> {
    let (server, _) = uri.parts().ok()?;
    let mut deferred = crate::support::locks::lock(&DEFERRED_SERVERS);
    let host = deferred.get(server.as_str()).copied()?;
    let left = suppression_remaining(host.at, Instant::now(), server_defer_ttl(host.refusals));
    if left.is_none() {
        deferred.remove(server.as_str());
    }
    left
}

/// The longer of the URI's own deferral and its host's. `None` if neither is deferred.
pub(super) fn deferred_for(uri: &MxcUri) -> Option<Duration> {
    match (mxc_deferred_for(uri), server_deferred_for(uri)) {
        (Some(uri_left), Some(server_left)) => Some(uri_left.max(server_left)),
        (left, None) | (None, left) => left,
    }
}

/// Moves `ready_in` to the host's next free drain slot. See [`SERVER_DRAIN_INTERVAL`].
pub(super) fn reserve_drain_slot(uri: &MxcUri, ready_in: Duration) -> Duration {
    let now = Instant::now();
    let Ok((server, _)) = uri.parts() else {
        return ready_in;
    };
    let mut slots = crate::support::locks::lock(&DRAIN_SLOTS);
    slots.retain(|_, at| *at > now);
    let slot = next_drain_slot(slots.get(server.as_str()).copied(), now + ready_in);
    slots.insert(server.to_string(), slot + SERVER_DRAIN_INTERVAL);
    slot.saturating_duration_since(now)
}

fn next_drain_slot(next_free: Option<Instant>, ready: Instant) -> Instant {
    next_free.map_or(ready, |next| next.max(ready))
}

/// Counts toward the give-up. Refusals depend on the account. A fetch that finishes after
/// sign-out records nothing.
pub(super) fn note_mxc_failed(uri: &MxcUri) {
    if !crate::matrix::session_active() {
        return;
    }
    super::giveup::note_refused(uri);
    insert_bounded(
        &mut crate::support::locks::lock(&FAILED_MXCS),
        uri.to_owned(),
        Instant::now(),
        |at| *at,
    );
}

/// Whether `uri` had a definitive failure within the TTL. Also removes expired entries.
pub(super) fn mxc_failed_recently(uri: &MxcUri) -> bool {
    let mut failed = crate::support::locks::lock(&FAILED_MXCS);
    match failed.get(uri) {
        Some(&at) if suppression_active(at, Instant::now(), MXC_FAILURE_TTL) => true,
        Some(_) => {
            failed.remove(uri);
            false
        }
        None => false,
    }
}

/// Clears give-up verdicts, stored failures and host deferrals for these requests. A user retry
/// overrides them all.
pub(crate) fn forget_media_failures(requests: &[MediaRequestParameters]) {
    let uris: Vec<&MxcUri> = requests
        .iter()
        .map(|request| crate::matrix::source_mxc(&request.source))
        .collect();
    super::giveup::forget(uris.iter().copied());
    let mut failed = crate::support::locks::lock(&FAILED_MXCS);
    let mut deferred = crate::support::locks::lock(&DEFERRED_MXCS);
    let mut servers = crate::support::locks::lock(&DEFERRED_SERVERS);
    for uri in uris {
        failed.remove(uri);
        deferred.remove(uri);
        if let Ok((server, _)) = uri.parts() {
            servers.remove(server.as_str());
        }
    }
}

pub(crate) fn forget_all_media_failures() {
    super::giveup::forget_all();
    crate::support::locks::lock(&FAILED_MXCS).clear();
    crate::support::locks::lock(&DEFERRED_MXCS).clear();
    crate::support::locks::lock(&DEFERRED_SERVERS).clear();
    crate::support::locks::lock(&DRAIN_SLOTS).clear();
}

/// Extra wait added to the deferral after each refusal of one image. Rounds spent behind the
/// host's backlog don't count.
pub(crate) fn defer_backoff(refusals: u8) -> Duration {
    Duration::from_secs(match refusals {
        0 | 1 => 0,
        2 => 60,
        3 => 180,
        _ => 300,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::time::{Duration, Instant};

    use super::{insert_bounded, MEMO_LIMIT};

    #[test]
    fn full_memo_drops_oldest() {
        let start = Instant::now();
        let mut memo = HashMap::new();
        for n in 0..MEMO_LIMIT {
            let at = start + Duration::from_millis(u64::try_from(n).unwrap());
            insert_bounded(&mut memo, n, at, |at| *at);
        }
        insert_bounded(
            &mut memo,
            MEMO_LIMIT,
            start + Duration::from_hours(1),
            |at| *at,
        );
        assert_eq!(memo.len(), MEMO_LIMIT);
        assert!(!memo.contains_key(&0), "the oldest goes");
        assert!(memo.contains_key(&MEMO_LIMIT));
        insert_bounded(&mut memo, 5, start, |at| *at);
        assert!(memo.contains_key(&1));
    }

    #[test]
    fn server_refusal_defers_host_siblings() {
        use std::time::Instant;

        use matrix_sdk::ruma::OwnedMxcUri;

        use super::{
            note_server_deferred, server_deferred_for, suppression_remaining, SERVER_DEFER_TTL,
        };

        let refused = OwnedMxcUri::from("mxc://busy.example/one-file");
        let sibling = OwnedMxcUri::from("mxc://busy.example/another-file");
        let elsewhere = OwnedMxcUri::from("mxc://calm.example/unrelated");
        assert!(
            server_deferred_for(&refused).is_none(),
            "unknown host is open"
        );

        note_server_deferred(&refused);
        assert!(
            server_deferred_for(&sibling).is_some(),
            "the host is deferred"
        );
        assert!(
            server_deferred_for(&elsewhere).is_none(),
            "other hosts unaffected"
        );

        let now = Instant::now();
        assert_eq!(
            suppression_remaining(now, now, SERVER_DEFER_TTL),
            Some(SERVER_DEFER_TTL)
        );
        let past_ttl = now + SERVER_DEFER_TTL + Duration::from_secs(1);
        assert!(
            suppression_remaining(now, past_ttl, SERVER_DEFER_TTL).is_none(),
            "deferral expires after TTL"
        );
        let midway = now + SERVER_DEFER_TTL / 2;
        assert_eq!(
            suppression_remaining(now, midway, SERVER_DEFER_TTL),
            Some(SERVER_DEFER_TTL / 2)
        );
    }

    #[test]
    fn host_backlog_drains_in_slots() {
        use matrix_sdk::ruma::OwnedMxcUri;

        use std::time::Instant;

        use super::{next_drain_slot, reserve_drain_slot, SERVER_DRAIN_INTERVAL};

        let now = Instant::now();
        let ready = now + Duration::from_secs(30);
        assert_eq!(next_drain_slot(None, ready), ready);
        assert_eq!(next_drain_slot(Some(now), ready), ready, "an idle queue");
        let booked = ready + SERVER_DRAIN_INTERVAL;
        assert_eq!(next_drain_slot(Some(booked), ready), booked, "a busy queue");

        // Each delay starts at its own `Instant::now()`. The test compares the order and
        // not the spacing.
        let wait = Duration::from_secs(30);
        let first = OwnedMxcUri::from("mxc://queue.example/one");
        let second = OwnedMxcUri::from("mxc://queue.example/two");
        let third = OwnedMxcUri::from("mxc://queue.example/three");
        let other_host = OwnedMxcUri::from("mxc://idle.example/one");

        let first_slot = reserve_drain_slot(&first, wait);
        let second_slot = reserve_drain_slot(&second, wait);
        let third_slot = reserve_drain_slot(&third, wait);

        assert!(first_slot >= wait, "not before wait");
        assert!(second_slot > first_slot, "siblings take turns");
        assert!(third_slot > second_slot);
        assert!(
            third_slot >= wait + SERVER_DRAIN_INTERVAL,
            "backlog spreads out"
        );
        assert!(reserve_drain_slot(&other_host, wait) < second_slot);
    }

    #[test]
    fn repeated_refusals_defer_longer() {
        use matrix_sdk::ruma::OwnedMxcUri;

        use super::{
            note_server_deferred, note_server_ok, server_defer_ttl, server_deferred_for,
            MAX_SERVER_DEFER_TTL, SERVER_DEFER_TTL,
        };

        assert_eq!(server_defer_ttl(1), SERVER_DEFER_TTL);
        assert!(server_defer_ttl(2) > server_defer_ttl(1));
        assert!(server_defer_ttl(3) > server_defer_ttl(2));
        assert_eq!(server_defer_ttl(9), MAX_SERVER_DEFER_TTL, "capped");
        assert_eq!(
            server_defer_ttl(200),
            MAX_SERVER_DEFER_TTL,
            "and no overflow"
        );

        let uri = OwnedMxcUri::from("mxc://stubborn.example/one");
        note_server_deferred(&uri);
        let first = server_deferred_for(&uri).expect("the host is deferred");
        note_server_deferred(&uri);
        let second = server_deferred_for(&uri).expect("the host is deferred");
        assert!(second > first, "longer second wait");

        note_server_ok(&uri);
        assert!(
            server_deferred_for(&uri).is_none(),
            "success clears deferral"
        );
        note_server_deferred(&uri);
        let restarted = server_deferred_for(&uri).expect("the host is deferred");
        assert!(
            restarted <= SERVER_DEFER_TTL && restarted < second,
            "count restarts after success"
        );
    }

    #[test]
    fn repeated_refusals_back_off() {
        use super::defer_backoff;

        assert_eq!(defer_backoff(1), Duration::ZERO);
        assert!(defer_backoff(2) > defer_backoff(1));
        assert!(defer_backoff(3) > defer_backoff(2));
        assert_eq!(defer_backoff(9), defer_backoff(4), "capped");
    }

    #[test]
    fn sign_out_failure_records_nothing() {
        use matrix_sdk::ruma::OwnedMxcUri;

        use super::{mxc_failed_recently, note_mxc_failed};

        let uri = OwnedMxcUri::from("mxc://broken.example/after-sign-out");
        crate::matrix::set_session_active(false);
        note_mxc_failed(&uri);
        assert!(!mxc_failed_recently(&uri), "next account asks");
    }

    #[test]
    fn failure_memo_gates_until_ttl() {
        use std::time::Instant;

        use matrix_sdk::ruma::OwnedMxcUri;

        use super::{mxc_failed_recently, note_mxc_failed, suppression_active, MXC_FAILURE_TTL};

        let uri = OwnedMxcUri::from("mxc://broken.example/failure-memo-test");
        assert!(!mxc_failed_recently(&uri), "unknown uri is fetchable");
        crate::matrix::set_session_active(true);
        note_mxc_failed(&uri);
        assert!(mxc_failed_recently(&uri), "failure gates refetch");

        // Build the later time instead of sleeping.
        let now = Instant::now();
        assert!(suppression_active(now, now, MXC_FAILURE_TTL));
        let past_ttl = now + MXC_FAILURE_TTL + Duration::from_secs(1);
        assert!(!suppression_active(now, past_ttl, MXC_FAILURE_TTL));
    }

    #[test]
    fn uri_gates_pruned_when_idle() {
        use matrix_sdk::ruma::OwnedMxcUri;

        use super::{uri_gate, IN_FLIGHT};

        let a = OwnedMxcUri::from("mxc://example.org/gate-a");
        let b = OwnedMxcUri::from("mxc://example.org/gate-b");
        let first = uri_gate(&a);
        let again = uri_gate(&a);
        assert!(std::sync::Arc::ptr_eq(&first, &again));
        let other = uri_gate(&b);
        assert!(!std::sync::Arc::ptr_eq(&first, &other));

        drop((first, again, other));
        uri_gate(&a);
        let gates = crate::support::locks::lock(&IN_FLIGHT);
        assert!(!gates.contains_key(&b), "idle gate pruned");
    }

    fn request(uri: &str) -> matrix_sdk::media::MediaRequestParameters {
        matrix_sdk::media::MediaRequestParameters {
            source: matrix_sdk::ruma::events::room::MediaSource::Plain(uri.into()),
            format: matrix_sdk::media::MediaFormat::File,
        }
    }

    #[test]
    fn retry_clears_files_and_hosts() {
        use matrix_sdk::ruma::OwnedMxcUri;

        use super::{
            deferred_for, forget_media_failures, mxc_failed_recently, note_mxc_deferred,
            note_mxc_failed, note_server_deferred,
        };

        crate::matrix::set_session_active(true);
        let listed = OwnedMxcUri::from("mxc://retry-listed.example/a");
        let other = OwnedMxcUri::from("mxc://retry-other.example/b");
        for uri in [&listed, &other] {
            note_mxc_failed(uri);
            note_mxc_deferred(uri);
            note_server_deferred(uri);
        }
        forget_media_failures(&[request(listed.as_str())]);
        assert!(!mxc_failed_recently(&listed));
        assert!(deferred_for(&listed).is_none(), "file and host free");
        assert!(mxc_failed_recently(&other));
        assert!(deferred_for(&other).is_some());
        super::forget_all_media_failures();
    }

    #[test]
    fn asking_again_clears_every_store() {
        use matrix_sdk::ruma::OwnedMxcUri;

        use super::{
            deferred_for, forget_all_media_failures, mxc_failed_recently, note_mxc_deferred,
            note_mxc_failed, note_server_deferred,
        };

        crate::matrix::set_session_active(true);
        let uri = OwnedMxcUri::from("mxc://ask-again.example/a");
        note_mxc_failed(&uri);
        note_mxc_deferred(&uri);
        note_server_deferred(&uri);
        forget_all_media_failures();
        assert!(!mxc_failed_recently(&uri));
        assert!(deferred_for(&uri).is_none());
        assert!(!super::super::giveup::given_up(&uri));
    }

    #[test]
    fn forget_failures_frees_drain_slots() {
        let far = std::time::Instant::now() + std::time::Duration::from_secs(600);
        crate::support::locks::lock(&super::DRAIN_SLOTS).insert("drain.example".to_owned(), far);
        super::forget_all_media_failures();
        assert!(!crate::support::locks::lock(&super::DRAIN_SLOTS).contains_key("drain.example"));
    }

    #[test]
    fn expired_failure_removed_on_read() {
        use matrix_sdk::ruma::OwnedMxcUri;

        use super::{
            mxc_deferred_for, mxc_failed_recently, DEFERRED_MXCS, FAILED_MXCS, MXC_FAILURE_TTL,
        };

        let uri = OwnedMxcUri::from("mxc://expired.example/a");
        // A host up for less than one TTL can't hold an expired Instant, so there is nothing
        // to check.
        let Some(long_ago) = Instant::now().checked_sub(MXC_FAILURE_TTL + Duration::from_secs(1))
        else {
            return;
        };
        crate::support::locks::lock(&FAILED_MXCS).insert(uri.clone(), long_ago);
        crate::support::locks::lock(&DEFERRED_MXCS).insert(uri.clone(), long_ago);
        assert!(!mxc_failed_recently(&uri));
        assert!(mxc_deferred_for(&uri).is_none());
        assert!(!crate::support::locks::lock(&FAILED_MXCS).contains_key(&uri));
        assert!(!crate::support::locks::lock(&DEFERRED_MXCS).contains_key(&uri));
    }
}
