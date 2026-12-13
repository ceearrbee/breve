//! Stops asking for a media file after [`GIVE_UP_AFTER`] refusals. The verdict persists in the
//! cache directory until [`GIVE_UP_TTL`] or a user retry. Origin-server verdicts stay in memory.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime};

use matrix_sdk::ruma::{MxcUri, OwnedMxcUri};

// Refusals of one file before the client stops asking. A busy host still gets retries.
const GIVE_UP_AFTER: u8 = 4;

// Verdicts expire so a repaired remote recovers by itself.
const GIVE_UP_TTL: Duration = Duration::from_hours(24);

// At most this many verdicts are kept, and the newest stay.
const GIVE_UP_CAP: usize = 512;

const GIVE_UP_FILE: &str = "media-giveup.json";

// Distinct files of one origin server that fail with a server fault before the client stops
// asking it for anything. A bridged room can hold 80 avatars from one host.
const GIVE_UP_HOST_AFTER: usize = 3;

// Short and memory-only. A server that is down usually recovers soon.
const GIVE_UP_HOST_TTL: Duration = Duration::from_mins(10);

// Per-host state under one lock. Two locks taken in two orders deadlocked.
#[derive(Default)]
struct Hosts {
    // Distinct failed files per origin server this session. A missing file is not a server fault.
    tally: HashMap<String, HashSet<OwnedMxcUri>>,
    given_up: HashMap<String, Instant>,
}

static HOSTS: LazyLock<Mutex<Hosts>> = LazyLock::new(|| Mutex::new(Hosts::default()));

// Key limit for the session tallies. Past it the tally restarts. An event can name
// any number of broken files and servers, and a lost count only delays a verdict.
const TALLY_LIMIT: usize = 4096;

// Refusals of each URI this session. A success or a user retry resets it.
static TALLY: LazyLock<Mutex<HashMap<OwnedMxcUri, u8>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

static GIVEN_UP: LazyLock<Mutex<HashMap<OwnedMxcUri, SystemTime>>> =
    LazyLock::new(|| Mutex::new(load_from(GIVE_UP_FILE)));

fn give_up_reached(tally: u8) -> bool {
    tally >= GIVE_UP_AFTER
}

fn host_give_up_reached(failed_files: usize) -> bool {
    failed_files >= GIVE_UP_HOST_AFTER
}

fn host_of(uri: &MxcUri) -> Option<String> {
    uri.parts().ok().map(|(server, _)| server.to_string())
}

/// True for a 5xx answer. A 404 or 403 means one file is missing or private, and a transport
/// failure says nothing about the server.
pub(super) fn host_fault(error: &matrix_sdk::Error) -> bool {
    error
        .as_client_api_error()
        .is_some_and(|api| api.status_code.is_server_error())
}

// The user's homeserver never gets a verdict. Every request goes through it, and an
// unknown media ID says nothing about it.
fn can_retire(host: &str, home: Option<&str>) -> bool {
    home.is_none_or(|home| !host.eq_ignore_ascii_case(home))
}

/// Counts a server-fault failure of `uri` against its host. At [`GIVE_UP_HOST_AFTER`] the host
/// gets a verdict. `home` is the user's homeserver.
pub(super) fn note_host_fault(uri: &MxcUri, home: Option<&str>) {
    let Some(host) = host_of(uri).filter(|host| can_retire(host, home)) else {
        return;
    };
    let mut hosts = crate::support::locks::lock(&HOSTS);
    if hosts.tally.len() >= TALLY_LIMIT && !hosts.tally.contains_key(&host) {
        hosts.tally.clear();
    }
    let files = hosts.tally.entry(host.clone()).or_default();
    files.insert(uri.to_owned());
    if !host_give_up_reached(files.len()) || hosts.given_up.contains_key(&host) {
        return;
    }
    hosts.given_up.insert(host, Instant::now());
    prune(&mut hosts.given_up);
    tracing::debug!("stopped asking origin server that keeps failing");
}

// Whether the client stopped asking `uri`'s origin server. Also drops an expired verdict.
fn host_given_up(uri: &MxcUri) -> bool {
    let Some(host) = host_of(uri) else {
        return false;
    };
    let mut hosts = crate::support::locks::lock(&HOSTS);
    match hosts.given_up.get(&host) {
        Some(&at)
            if super::suppression::suppression_active(at, Instant::now(), GIVE_UP_HOST_TTL) =>
        {
            true
        }
        Some(_) => {
            hosts.given_up.remove(&host);
            hosts.tally.remove(&host);
            false
        }
        None => false,
    }
}

fn note_host_ok(uri: &MxcUri) {
    let Some(host) = host_of(uri) else {
        return;
    };
    let mut hosts = crate::support::locks::lock(&HOSTS);
    hosts.tally.remove(&host);
    hosts.given_up.remove(&host);
}

// A verdict dated in the future (the clock moved back) holds at most one TTL ahead. A clock
// that was years wrong can't block an image for years.
fn give_up_active(at: SystemTime, now: SystemTime) -> bool {
    match now.duration_since(at) {
        Ok(elapsed) => elapsed <= GIVE_UP_TTL,
        Err(ahead) => ahead.duration() <= GIVE_UP_TTL,
    }
}

/// Counts a refusal of `uri`. Returns true if this call reached [`GIVE_UP_AFTER`].
pub(super) fn note_refused(uri: &MxcUri) -> bool {
    let tally = {
        let mut tally = crate::support::locks::lock(&TALLY);
        if tally.len() >= TALLY_LIMIT && !tally.contains_key(uri) {
            tally.clear();
        }
        let counted = tally
            .entry(uri.to_owned())
            .and_modify(|count| *count = count.saturating_add(1))
            .or_insert(1);
        *counted
    };
    if !give_up_reached(tally) {
        return false;
    }
    {
        let mut given_up = crate::support::locks::lock(&GIVEN_UP);
        if given_up.contains_key(uri) {
            return false;
        }
        given_up.insert(uri.to_owned(), SystemTime::now());
        prune(&mut given_up);
        // Queued under the lock, so the queue holds the newest text last.
        persist(GIVE_UP_FILE, &encode_uris(&given_up, SystemTime::now()));
    }
    tracing::debug!("stopped asking for media file that keeps failing");
    true
}

/// Whether the client stopped asking for `uri`. Also removes an expired verdict.
pub(super) fn given_up(uri: &MxcUri) -> bool {
    if host_given_up(uri) {
        return true;
    }
    let mut given_up = crate::support::locks::lock(&GIVEN_UP);
    match given_up.get(uri) {
        Some(&at) if give_up_active(at, SystemTime::now()) => return true,
        Some(_) => {
            given_up.remove(uri);
            // Drop the count too, or it stays at `GIVE_UP_AFTER` and the next refusal writes a new
            // verdict at once.
            crate::support::locks::lock(&TALLY).remove(uri);
            persist(GIVE_UP_FILE, &encode_uris(&given_up, SystemTime::now()));
        }
        None => return false,
    }
    false
}

/// Clears each verdict and count of `uris`, for a user retry.
pub(super) fn forget<'a>(uris: impl Iterator<Item = &'a MxcUri>) {
    let mut hosts = Vec::new();
    {
        let mut given_up = crate::support::locks::lock(&GIVEN_UP);
        let mut tally = crate::support::locks::lock(&TALLY);
        let mut dropped = false;
        for uri in uris {
            tally.remove(uri);
            dropped |= given_up.remove(uri).is_some();
            hosts.extend(host_of(uri));
        }
        drop(tally);
        if dropped {
            persist(GIVE_UP_FILE, &encode_uris(&given_up, SystemTime::now()));
        }
    }
    forget_hosts(&hosts);
}

fn forget_hosts(hosts: &[String]) {
    let mut state = crate::support::locks::lock(&HOSTS);
    for host in hosts {
        state.tally.remove(host);
        state.given_up.remove(host);
    }
}

pub(super) fn forget_all() {
    {
        let mut hosts = crate::support::locks::lock(&HOSTS);
        hosts.tally.clear();
        hosts.given_up.clear();
    }
    crate::support::locks::lock(&TALLY).clear();
    let mut given_up = crate::support::locks::lock(&GIVEN_UP);
    given_up.clear();
    persist(GIVE_UP_FILE, &encode_uris(&given_up, SystemTime::now()));
}

pub(super) fn note_loaded(uri: &MxcUri) {
    note_host_ok(uri);
    crate::support::locks::lock(&TALLY).remove(uri);
}

fn prune<K: Eq + Hash, T: Ord + Copy>(given_up: &mut HashMap<K, T>) {
    if given_up.len() <= GIVE_UP_CAP {
        return;
    }
    let mut entries: Vec<(K, T)> = given_up.drain().collect();
    entries.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
    entries.truncate(GIVE_UP_CAP);
    given_up.extend(entries);
}

// `None` without a cache directory. The records then last one session.
fn path(file: &str) -> Option<PathBuf> {
    // Tests must not read or write the real user cache.
    if cfg!(test) {
        return None;
    }
    crate::support::paths::private_cache_dir("state").map(|dir| dir.join(file))
}

// JSON map of URI to Unix seconds. Expired entries are left out.
fn encode<'a>(given_up: impl Iterator<Item = (&'a str, SystemTime)>, now: SystemTime) -> String {
    let live: HashMap<&str, u64> = given_up
        .filter(|(_, at)| give_up_active(*at, now))
        .filter_map(|(key, at)| Some((key, unix_secs(at)?)))
        .collect();
    serde_json::to_string(&live).unwrap_or_else(|_| "{}".to_owned())
}

fn encode_uris(given_up: &HashMap<OwnedMxcUri, SystemTime>, now: SystemTime) -> String {
    encode(given_up.iter().map(|(uri, at)| (uri.as_str(), *at)), now)
}

// Drops expired entries, and a malformed file or an out-of-range time reads as no verdict.
fn decode<K: From<String> + Eq + Hash>(json: &str, now: SystemTime) -> HashMap<K, SystemTime> {
    let stored: HashMap<String, u64> = serde_json::from_str(json).unwrap_or_default();
    stored
        .into_iter()
        .filter_map(|(key, secs)| {
            let at = SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(secs))?;
            Some((K::from(key), at))
        })
        .filter(|(_, at)| give_up_active(*at, now))
        .collect()
}

fn unix_secs(at: SystemTime) -> Option<u64> {
    at.duration_since(SystemTime::UNIX_EPOCH)
        .ok()
        .map(|since| since.as_secs())
}

fn load_from<K: From<String> + Eq + Hash>(file: &str) -> HashMap<K, SystemTime> {
    let Some(path) = path(file) else {
        return HashMap::new();
    };
    let Ok(json) = std::fs::read_to_string(path) else {
        return HashMap::new();
    };
    decode(&json, SystemTime::now())
}

static PENDING: Mutex<Vec<(&'static str, String)>> = Mutex::new(Vec::new());
// Set while a flush is scheduled and hasn't taken `PENDING` yet.
static FLUSH_QUEUED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
// Held across the writes of one flush. An older text never comes after a newer one.
static WRITING: Mutex<()> = Mutex::new(());

fn queue(pending: &mut Vec<(&'static str, String)>, file: &'static str, json: &str) {
    if let Some(slot) = pending.iter_mut().find(|(name, _)| *name == file) {
        json.clone_into(&mut slot.1);
    } else {
        pending.push((file, json.to_owned()));
    }
}

// Queues `json` for one blocking task that writes the newest text of each file. Callers queue
// under the `GIVEN_UP` lock so the queue ends on the newest text. Write errors log at `debug`.
fn persist(file: &'static str, json: &str) {
    queue(&mut crate::support::locks::lock(&PENDING), file, json);
    if !FLUSH_QUEUED.swap(true, std::sync::atomic::Ordering::AcqRel) {
        crate::support::runtime::spawn_detached(async {
            crate::support::runtime::spawn_blocking_tokio(flush)
                .await
                .unwrap_or_default();
        });
    }
}

fn flush() {
    let _writing = crate::support::locks::lock(&WRITING);
    FLUSH_QUEUED.store(false, std::sync::atomic::Ordering::Release);
    let batch = std::mem::take(&mut *crate::support::locks::lock(&PENDING));
    for (file, json) in batch {
        let Some(path) = path(file) else {
            continue;
        };
        if let Err(error) = crate::support::paths::write_private(&path, json.as_bytes()) {
            tracing::debug!(%error, "failed to store media give-up verdicts");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::time::{Duration, SystemTime};

    use matrix_sdk::ruma::OwnedMxcUri;

    use super::{
        decode, encode_uris, give_up_active, give_up_reached, GIVE_UP_AFTER, GIVE_UP_CAP,
        GIVE_UP_TTL,
    };

    #[test]
    fn give_up_after_repeated_refusals() {
        assert!(!give_up_reached(0));
        assert!(!give_up_reached(1));
        assert!(!give_up_reached(GIVE_UP_AFTER - 1));
        assert!(give_up_reached(GIVE_UP_AFTER));
        assert!(give_up_reached(u8::MAX));
    }

    #[test]
    fn verdict_lapses_after_day() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        assert!(give_up_active(now, now));
        assert!(give_up_active(now, now + GIVE_UP_TTL));
        assert!(!give_up_active(
            now,
            now + GIVE_UP_TTL + Duration::from_secs(1)
        ));
    }

    #[test]
    fn lapsed_verdict_restores_every_retry() {
        use super::{forget, given_up, note_refused, TALLY};

        // Each test needs a unique URI, as the tally and verdicts are per process.
        let uri = OwnedMxcUri::from("mxc://retry.example/lapse-restores-every-retry");
        forget(std::iter::once(uri.as_ref()));

        for _ in 0..GIVE_UP_AFTER - 1 {
            assert!(!note_refused(&uri), "gave up early");
        }
        assert!(note_refused(&uri), "last refusal");
        assert!(given_up(&uri));

        // Age the verdict past the TTL. Reading it drops it.
        crate::support::locks::lock(&super::GIVEN_UP)
            .insert(uri.clone(), SystemTime::now() - GIVE_UP_TTL * 2);
        assert!(!given_up(&uri), "stale verdict kept");

        assert_eq!(
            crate::support::locks::lock(&TALLY).get(&uri).copied(),
            None,
            "refusal count cleared"
        );
        for _ in 0..GIVE_UP_AFTER - 1 {
            assert!(!note_refused(&uri), "repaired remote");
        }
        assert!(note_refused(&uri));

        forget(std::iter::once(uri.as_ref()));
    }

    #[test]
    fn host_failing_files_retires_host() {
        use super::{
            forget_all, given_up, host_give_up_reached, note_host_fault, GIVE_UP_HOST_AFTER,
        };

        assert!(!host_give_up_reached(0));
        assert!(!host_give_up_reached(GIVE_UP_HOST_AFTER - 1));
        assert!(host_give_up_reached(GIVE_UP_HOST_AFTER));

        forget_all();
        // One failure per file is below the per-file threshold.
        for index in 0..GIVE_UP_HOST_AFTER {
            let uri = OwnedMxcUri::from(format!("mxc://bad.example/file-{index}"));
            note_host_fault(&uri, None);
        }
        assert!(
            given_up(&OwnedMxcUri::from("mxc://bad.example/never-asked-for")),
            "retired host skips files"
        );
        assert!(
            !given_up(&OwnedMxcUri::from("mxc://good.example/file-0")),
            "another host keeps serving"
        );
        forget_all();
    }

    #[test]
    fn broken_file_never_retires_host() {
        use super::{forget_all, given_up, note_refused};

        forget_all();
        let uri = OwnedMxcUri::from("mxc://one-bad-file.example/the-file");
        for _ in 0..GIVE_UP_AFTER * 3 {
            note_refused(&uri);
        }
        assert!(given_up(&uri), "file given up");
        assert!(
            !given_up(&OwnedMxcUri::from("mxc://one-bad-file.example/another")),
            "host not blanked"
        );
        forget_all();
    }

    #[test]
    fn retry_and_fetch_no_deadlock() {
        use super::{forget_hosts, host_given_up, HOSTS};
        use std::time::Instant;

        let host = "lock-order.example".to_owned();
        let uri = OwnedMxcUri::from("mxc://lock-order.example/f");
        let (done, finished) = std::sync::mpsc::channel();
        let fetch = {
            let (done, host) = (done.clone(), host.clone());
            std::thread::spawn(move || {
                for _ in 0..20_000 {
                    // An old verdict sends the read down the branch that drops it.
                    let old = Instant::now()
                        .checked_sub(super::GIVE_UP_HOST_TTL * 2)
                        .unwrap_or_else(Instant::now);
                    crate::support::locks::lock(&HOSTS)
                        .given_up
                        .insert(host.clone(), old);
                    host_given_up(&uri);
                }
                done.send(()).ok();
            })
        };
        let retry = std::thread::spawn(move || {
            for _ in 0..20_000 {
                forget_hosts(std::slice::from_ref(&host));
            }
            done.send(()).ok();
        });
        for _ in 0..2 {
            finished
                .recv_timeout(Duration::from_secs(20))
                .expect("the two lock paths deadlocked");
        }
        fetch.join().ok();
        retry.join().ok();
    }

    #[test]
    fn served_file_restores_host() {
        use super::{forget_all, given_up, note_host_fault, note_loaded, GIVE_UP_HOST_AFTER};

        forget_all();
        for index in 0..GIVE_UP_HOST_AFTER {
            note_host_fault(
                &OwnedMxcUri::from(format!("mxc://flaky.example/f{index}")),
                None,
            );
        }
        let other = OwnedMxcUri::from("mxc://flaky.example/other");
        assert!(given_up(&other), "the host is retired");

        note_loaded(&OwnedMxcUri::from("mxc://flaky.example/a-file-that-worked"));
        assert!(!given_up(&other), "served file clears host");
        forget_all();
    }

    #[test]
    fn missing_files_never_retire_host() {
        use super::{forget_all, given_up, note_refused, GIVE_UP_HOST_AFTER};

        forget_all();
        for index in 0..GIVE_UP_HOST_AFTER * 10 {
            note_refused(&OwnedMxcUri::from(format!(
                "mxc://missing-files.example/gone-{index}"
            )));
        }
        assert!(
            !given_up(&OwnedMxcUri::from("mxc://missing-files.example/present")),
            "host survives missing files"
        );
        forget_all();
    }

    #[test]
    fn user_homeserver_never_retired() {
        use super::{can_retire, forget_all, given_up, note_host_fault, GIVE_UP_HOST_AFTER};

        assert!(!can_retire("home.example", Some("home.example")));
        assert!(!can_retire("Home.Example", Some("home.example")));
        assert!(can_retire("other.example", Some("home.example")));
        assert!(can_retire("home.example", None));

        forget_all();
        for index in 0..GIVE_UP_HOST_AFTER * 2 {
            let uri = OwnedMxcUri::from(format!("mxc://home.example/f{index}"));
            note_host_fault(&uri, Some("home.example"));
        }
        assert!(!given_up(&OwnedMxcUri::from("mxc://home.example/other")));
        forget_all();
    }

    #[test]
    fn verdict_on_host_is_short() {
        use super::super::suppression::suppression_active;
        use super::GIVE_UP_HOST_TTL;
        use std::time::Instant;

        let now = Instant::now();
        assert!(suppression_active(now, now, GIVE_UP_HOST_TTL));
        assert!(suppression_active(
            now,
            now + GIVE_UP_HOST_TTL,
            GIVE_UP_HOST_TTL
        ));
        assert!(!suppression_active(
            now,
            now + GIVE_UP_HOST_TTL + Duration::from_secs(1),
            GIVE_UP_HOST_TTL
        ));
        assert!(GIVE_UP_HOST_TTL <= Duration::from_mins(15));
    }

    #[test]
    fn server_error_is_host_fault() {
        use super::host_fault;
        use crate::matrix::media_limiter::fixtures::{api_error, remote_refusal};
        use matrix_sdk::ruma::api::error::ErrorKind;
        use matrix_sdk::ruma::exports::http::StatusCode;

        let error = |status, kind| api_error(status, kind, "no");
        assert!(host_fault(&error(
            StatusCode::INTERNAL_SERVER_ERROR,
            ErrorKind::Unknown
        )));
        assert!(host_fault(&error(
            StatusCode::BAD_GATEWAY,
            ErrorKind::Unknown
        )));
        assert!(host_fault(&remote_refusal()));
        assert!(!host_fault(&error(
            StatusCode::NOT_FOUND,
            ErrorKind::NotFound
        )));
        assert!(!host_fault(&error(
            StatusCode::FORBIDDEN,
            ErrorKind::Forbidden
        )));
        assert!(!host_fault(&matrix_sdk::Error::Media(
            matrix_sdk::media::MediaError::LocalMediaNotFound
        )));
    }

    #[test]
    fn verdict_is_written_without_lock() {
        use super::{encode_uris, persist, GIVEN_UP, GIVE_UP_FILE};

        let json = {
            let given_up = crate::support::locks::lock(&GIVEN_UP);
            encode_uris(&given_up, SystemTime::now())
        };
        // A fetch on another thread can take the lock while this writes.
        persist(GIVE_UP_FILE, &json);
        assert!(GIVEN_UP.try_lock().is_ok(), "lock released");
    }

    #[test]
    fn queue_replaces_older_per_file() {
        let mut pending = Vec::new();
        super::queue(&mut pending, "a.json", "{1}");
        super::queue(&mut pending, "b.json", "{b}");
        super::queue(&mut pending, "a.json", "{2}");
        assert_eq!(
            pending,
            vec![("a.json", "{2}".to_owned()), ("b.json", "{b}".to_owned())]
        );
    }

    #[test]
    fn future_verdict_lasts_one_ttl() {
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        assert!(give_up_active(at, at - Duration::from_secs(3600)));
        // A clock that was years ahead can't block an image for years.
        assert!(!give_up_active(at, at - Duration::from_hours(400 * 24)));
    }

    #[test]
    fn verdicts_persist_until_ttl() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(2_000_000);
        let fresh = OwnedMxcUri::from("mxc://broken.example/fresh");
        let stale = OwnedMxcUri::from("mxc://broken.example/stale");
        let mut given_up = HashMap::new();
        given_up.insert(fresh.clone(), now);
        given_up.insert(stale.clone(), now - GIVE_UP_TTL - Duration::from_secs(1));

        let json = encode_uris(&given_up, now);
        let read_back: HashMap<OwnedMxcUri, SystemTime> = decode(&json, now);
        assert_eq!(read_back.len(), 1, "live verdict only");
        assert!(read_back.contains_key(&fresh));
        assert!(!read_back.contains_key(&stale));

        let later = now + GIVE_UP_TTL + Duration::from_secs(1);
        assert!(decode::<OwnedMxcUri>(&json, later).is_empty());
    }

    #[test]
    fn malformed_file_reads_no_verdicts() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(2_000_000);
        assert!(decode::<OwnedMxcUri>("", now).is_empty());
        assert!(decode::<OwnedMxcUri>("not json at all", now).is_empty());
        assert!(decode::<OwnedMxcUri>("{\"mxc://a/b\": \"soon\"}", now).is_empty());
    }

    #[test]
    fn out_of_range_time_dropped() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(2_000_000);
        let json = format!("{{\"mxc://a/b\": {}}}", u64::MAX);
        assert!(decode::<OwnedMxcUri>(&json, now).is_empty());
    }

    #[test]
    fn prune_drops_oldest_over_cap() {
        let base = SystemTime::UNIX_EPOCH + Duration::from_mins(50_000);
        let mut given_up = HashMap::new();
        for index in 0..=GIVE_UP_CAP {
            given_up.insert(
                OwnedMxcUri::from(format!("mxc://broken.example/{index}")),
                base + Duration::from_secs(index as u64),
            );
        }
        assert_eq!(given_up.len(), GIVE_UP_CAP + 1);

        super::prune(&mut given_up);
        assert_eq!(given_up.len(), GIVE_UP_CAP);
        assert!(
            given_up.contains_key(&OwnedMxcUri::from(format!(
                "mxc://broken.example/{GIVE_UP_CAP}"
            ))),
            "newest verdict kept"
        );
        assert!(
            !given_up.contains_key(&OwnedMxcUri::from("mxc://broken.example/0")),
            "oldest verdict dropped"
        );
    }

    #[test]
    fn tests_never_read_user_cache() {
        assert_eq!(super::path(super::GIVE_UP_FILE), None);
    }
}
