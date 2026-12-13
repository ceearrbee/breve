//! Link preview cards from the homeserver's `preview_url` endpoint, with a per-homeserver
//! verdict on whether the endpoint exists.

use super::mapping::*;
use super::*;
use crate::matrix::media_limiter::under_media_limiter;

/// An `OpenGraph` link preview pulled from the homeserver's `preview_url` endpoint.
pub(crate) struct PreviewData {
    pub(crate) url: String,
    pub(crate) title: String,
    pub(crate) description: String,
    pub(crate) image_bytes: Option<Vec<u8>>,
}

/// Synapse returns 404 for a URL it can't preview. One 404 proves nothing. `Unsupported`
/// needs [`MISSES_BEFORE_UNSUPPORTED`] misses in a row, from that many sites.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum PreviewSupport {
    /// Never probed, or only ambiguous failures so far.
    Unknown,
    Supported,
    /// Enough misses in a row. Stop asking this homeserver.
    Unsupported,
}

/// Sites that must 404 in a row before the endpoint counts as missing. The sender chooses the
/// links. Many links on one site count once.
pub(super) const MISSES_BEFORE_UNSUPPORTED: usize = 8;

/// A few dead links can look like a missing endpoint, and anyone can send a message that
/// makes them. `Unsupported` expires, and the client asks again.
pub(super) const UNSUPPORTED_TTL: std::time::Duration = std::time::Duration::from_mins(10);

type Verdict = (PreviewSupport, std::time::Instant);

// Definitive answers per homeserver. [`PreviewSupport::Unknown`] means no entry. This and
// the two stores below last for one session.
static PREVIEW_SUPPORT: crate::support::session_scope::Scoped<
    std::collections::HashMap<String, Verdict>,
> = crate::support::session_scope::Scoped::new(std::collections::HashMap::new);

// Sites that missed in a row, per homeserver. A success resets it.
static PREVIEW_MISSES: crate::support::session_scope::Scoped<
    std::collections::HashMap<String, std::collections::HashSet<String>>,
> = crate::support::session_scope::Scoped::new(std::collections::HashMap::new);

// One lock per homeserver. Many visible links send one first probe. Holds a finished flag.
static PROBE_LOCKS: crate::support::session_scope::Scoped<
    std::collections::HashMap<String, Arc<tokio::sync::Mutex<bool>>>,
> = crate::support::session_scope::Scoped::new(std::collections::HashMap::new);

/// Drops an `Unsupported` verdict older than [`UNSUPPORTED_TTL`], along with the misses behind it.
pub(super) fn preview_support(homeserver: &str) -> PreviewSupport {
    let mut verdicts = memo();
    match verdicts.get(homeserver).copied() {
        Some((PreviewSupport::Unsupported, at)) if at.elapsed() > UNSUPPORTED_TTL => {
            verdicts.remove(homeserver);
            drop(verdicts);
            clear_preview_misses(homeserver);
            PreviewSupport::Unknown
        }
        Some((support, _)) => support,
        None => PreviewSupport::Unknown,
    }
}

/// Returns `true` if the verdict changed. The caller logs once.
pub(super) fn record_preview_support(homeserver: &str, support: PreviewSupport) -> bool {
    if support == PreviewSupport::Unknown {
        return false;
    }
    let before = memo().insert(homeserver.to_owned(), (support, std::time::Instant::now()));
    before.map(|(support, _)| support) != Some(support)
}

/// Tolerates a poisoned lock. The map holds no invariant, and an `Unknown` read only probes again.
pub(super) fn memo() -> std::sync::MutexGuard<'static, std::collections::HashMap<String, Verdict>> {
    PREVIEW_SUPPORT.lock()
}

pub(super) fn probe_lock(homeserver: &str) -> Arc<tokio::sync::Mutex<bool>> {
    let mut map = PROBE_LOCKS.lock();
    map.entry(homeserver.to_owned()).or_default().clone()
}

// A link with no site counts as one site.
fn link_site(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_ascii_lowercase))
        .unwrap_or_default()
}

/// Returns `Unsupported` after [`MISSES_BEFORE_UNSUPPORTED`] sites miss in a row. `Unknown`
/// means only that this link has no preview.
pub(super) fn note_preview_miss(homeserver: &str, site: &str) -> PreviewSupport {
    let mut misses = PREVIEW_MISSES.lock();
    let sites = misses.entry(homeserver.to_owned()).or_default();
    if sites.len() < MISSES_BEFORE_UNSUPPORTED {
        sites.insert(site.to_owned());
    }
    if sites.len() >= MISSES_BEFORE_UNSUPPORTED {
        PreviewSupport::Unsupported
    } else {
        PreviewSupport::Unknown
    }
}

pub(super) fn clear_preview_misses(homeserver: &str) {
    PREVIEW_MISSES.lock().remove(homeserver);
}

pub(super) fn is_not_found(error: &matrix_sdk::Error) -> bool {
    use matrix_sdk::ruma::api::error::ErrorKind;
    matches!(error.client_api_error_kind(), Some(ErrorKind::NotFound))
}

/// While the verdict is `Unknown`, hold the lock and check again. One caller probes and the
/// others read its verdict. A first probe that ends with no verdict (a timeout, a 5xx)
/// releases the lock, and later probes run in parallel.
pub(super) async fn with_probe_lock<T, F, Fut>(
    homeserver: &str,
    probe: F,
) -> Result<Option<T>, matrix_sdk::Error>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<Option<T>, matrix_sdk::Error>>,
{
    match preview_support(homeserver) {
        PreviewSupport::Unsupported => return Ok(None),
        PreviewSupport::Supported => return probe().await,
        PreviewSupport::Unknown => {}
    }
    let lock = probe_lock(homeserver);
    let mut probed = lock.lock().await;
    match preview_support(homeserver) {
        PreviewSupport::Unsupported => Ok(None),
        PreviewSupport::Unknown if !*probed => {
            let result = probe().await;
            *probed = true;
            result
        }
        // A verdict arrived during the wait, or the first probe gave none.
        PreviewSupport::Supported | PreviewSupport::Unknown => {
            drop(probed);
            probe().await
        }
    }
}

/// `Media::get_media_preview` picks the endpoint. The answer is recorded as a verdict.
/// An advertised endpoint can still return 404 for every link.
pub(super) async fn request_preview(
    client: &matrix_sdk::Client,
    url: String,
    homeserver: &str,
) -> Result<Option<Box<serde_json::value::RawValue>>, matrix_sdk::Error> {
    let site = link_site(&url);
    match client.media().get_media_preview(&url, None).await {
        Ok(data) => {
            record_preview_support(homeserver, PreviewSupport::Supported);
            clear_preview_misses(homeserver);
            Ok(data)
        }
        Err(error) => {
            if !is_not_found(&error) {
                return Err(error);
            }
            // "Not found" means this link has no preview. Only a streak means no endpoint.
            if note_preview_miss(homeserver, &site) == PreviewSupport::Unsupported
                && record_preview_support(homeserver, PreviewSupport::Unsupported)
            {
                tracing::info!(
                    homeserver = %crate::logging::scoped(homeserver),
                    "no link preview resolved on homeserver; probably no preview_url endpoint"
                );
            }
            Ok(None)
        }
    }
}

/// Runs under the shared media limiter. A preview spends the same rate-limit budget, and opening
/// a room requests one per link.
pub(super) async fn fetch_preview_raw(
    client: &matrix_sdk::Client,
    url: String,
) -> Result<Option<Box<serde_json::value::RawValue>>, matrix_sdk::Error> {
    let homeserver = client.homeserver().to_string();
    limited_probe(&homeserver, || request_preview(client, url, &homeserver)).await
}

/// The lock comes first, so a link waiting for the first probe holds no media permit.
pub(super) async fn limited_probe<T, F, Fut>(
    homeserver: &str,
    probe: F,
) -> Result<Option<T>, matrix_sdk::Error>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<Option<T>, matrix_sdk::Error>>,
{
    with_probe_lock(homeserver, || under_media_limiter(probe)).await
}

/// Returns only valid `mxc://` URIs, as anything else would be fetched from the homeserver as one.
pub(super) fn preview_image(data: &serde_json::Value) -> Option<matrix_sdk::ruma::OwnedMxcUri> {
    let uri = matrix_sdk::ruma::OwnedMxcUri::from(data.get("og:image")?.as_str()?);
    uri.is_valid().then_some(uri)
}

/// Returns `None` if the server has no usable preview (no title and no image). The error
/// holds no part of `url`, which is message text.
pub(crate) async fn fetch_preview_data(
    client: &matrix_sdk::Client,
    url: String,
) -> Result<Option<PreviewData>, String> {
    let raw = fetch_preview_raw(client, url.clone())
        .await
        .map_err(|error| crate::support::net::describe_sdk(&error))?;
    let Some(raw) = raw else {
        // With no homeserver preview, a video link may use the site's own thumbnail if allowed.
        return Ok(direct_video_preview(&url).await);
    };
    let data: serde_json::Value = serde_json::from_str(raw.get()).unwrap_or_default();
    let str_field = |key: &str| {
        data.get(key)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let title = str_field("og:title");
    let description = str_field("og:description");
    let image_mxc = preview_image(&data);

    if title.is_empty() && image_mxc.is_none() {
        return Ok(None);
    }

    let image_bytes = match image_mxc {
        Some(mxc) => {
            let request = MediaRequestParameters {
                source: MediaSource::Plain(mxc),
                format: MediaFormat::File,
            };
            // `fetch_image` keeps a failure memo. A broken `og:image` isn't fetched again.
            avatar::fetch_image(client, &request).await
        }
        None => None,
    };

    Ok(Some(PreviewData {
        url,
        title,
        description,
        image_bytes,
    }))
}

/// A bundled preview supplies only the image, and the homeserver fetches no page.
pub(crate) async fn bundled_data(
    client: &matrix_sdk::Client,
    found: super::bundled_preview::Bundled,
) -> PreviewData {
    let image_bytes = match found.image {
        Some(mxc) => {
            let request = MediaRequestParameters {
                source: MediaSource::Plain(matrix_sdk::ruma::OwnedMxcUri::from(mxc)),
                format: MediaFormat::File,
            };
            avatar::fetch_image(client, &request).await
        }
        None => None,
    };
    PreviewData {
        url: found.url,
        title: found.title,
        description: found.description,
        image_bytes,
    }
}

/// `None` unless the user allows it, the link is a known video page and the thumbnail downloads.
pub(super) async fn direct_video_preview(url: &str) -> Option<PreviewData> {
    if !crate::settings::VIDEO_THUMBNAILS_DIRECT.get() {
        return None;
    }
    let thumbnail = video_thumbnail_url(url)?;
    let bytes = crate::support::net::fetch_image(&thumbnail).await.ok()?;
    Some(PreviewData {
        url: url.to_owned(),
        title: video_site_label(url),
        description: String::new(),
        image_bytes: Some(bytes),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PreviewStep {
    Fetch,
    /// A card or request for this link already exists.
    Keep,
    /// The message no longer has a link, so drop the card.
    Release,
}

/// `asked` is the link a card was requested for, and an edit to a new link requests again.
pub(crate) fn preview_step(asked: Option<&str>, now: Option<&str>) -> PreviewStep {
    match (asked, now) {
        (_, None) => PreviewStep::Release,
        (Some(asked), Some(now)) if asked == now => PreviewStep::Keep,
        _ => PreviewStep::Fetch,
    }
}

pub(crate) fn preview_applies(asked: Option<&str>, answered: &str) -> bool {
    asked == Some(answered)
}

#[cfg(test)]
mod preview_support_tests {
    use super::{
        clear_preview_misses, note_preview_miss, preview_support, record_preview_support,
        with_probe_lock, PreviewSupport,
    };

    #[test]
    fn unknown_homeserver_starts_unknown() {
        assert_eq!(
            preview_support("https://fresh.example/"),
            PreviewSupport::Unknown
        );
    }

    #[test]
    fn unknown_verdict_does_not_overwrite() {
        record_preview_support("https://no-previews.example/", PreviewSupport::Unsupported);
        assert_eq!(
            preview_support("https://no-previews.example/"),
            PreviewSupport::Unsupported
        );
        record_preview_support("https://with-previews.example/", PreviewSupport::Supported);
        assert_eq!(
            preview_support("https://with-previews.example/"),
            PreviewSupport::Supported
        );
        record_preview_support("https://no-previews.example/", PreviewSupport::Unknown);
        assert_eq!(
            preview_support("https://no-previews.example/"),
            PreviewSupport::Unsupported
        );
    }

    #[test]
    fn same_verdict_reports_no_change() {
        assert!(record_preview_support(
            "https://once.example/",
            PreviewSupport::Unsupported
        ));
        assert!(!record_preview_support(
            "https://once.example/",
            PreviewSupport::Unsupported
        ));
        assert!(!record_preview_support(
            "https://once.example/",
            PreviewSupport::Unknown
        ));
    }

    #[test]
    fn poisoned_memo_answers_recorded_verdict() {
        record_preview_support("https://poisoned.example/", PreviewSupport::Unsupported);
        let _ = std::panic::catch_unwind(|| {
            let _guard = super::preview::memo();
            panic!("poison the memo");
        });
        assert_eq!(
            preview_support("https://poisoned.example/"),
            PreviewSupport::Unsupported
        );
        assert!(!record_preview_support(
            "https://poisoned.example/",
            PreviewSupport::Unsupported
        ));
    }

    #[test]
    fn youtube_links_resolve_thumbnail() {
        let expected = "https://i.ytimg.com/vi/scn_V37K5J8/hqdefault.jpg";
        for url in [
            "https://www.youtube.com/watch?v=scn_V37K5J8",
            "https://youtube.com/watch?v=scn_V37K5J8&t=42",
            "https://m.youtube.com/watch?v=scn_V37K5J8",
            "https://youtu.be/scn_V37K5J8",
            "https://youtu.be/scn_V37K5J8?si=abc",
            "https://www.youtube.com/shorts/scn_V37K5J8",
            "https://www.youtube.com/embed/scn_V37K5J8",
            "https://www.youtube.com/live/scn_V37K5J8",
        ] {
            assert_eq!(
                super::video_thumbnail_url(url).as_deref(),
                Some(expected),
                "{url}"
            );
        }
    }

    #[test]
    fn only_real_youtube_ids_fetched() {
        for url in [
            "https://vimeo.com/123456789",
            "https://player.vimeo.com/video/123456789",
            "https://youtube.com.evil.example/watch?v=abc",
            "https://notyoutube.com/watch?v=abc",
            "https://example.org/watch?v=abc",
            "https://www.youtube.com/watch",
            "https://www.youtube.com/watch?v=",
            "https://www.youtube.com/watch?v=../../evil",
            "https://www.youtube.com/watch?v=a/b",
            "https://www.youtube.com/playlist?list=abc",
            "not a url",
        ] {
            assert_eq!(super::video_thumbnail_url(url), None, "{url}");
        }
    }

    fn site(index: usize) -> String {
        format!("site-{index}.example")
    }

    #[test]
    fn one_miss_does_not_disable_previews() {
        let homeserver = "https://one-bad-link.example/";
        assert_eq!(
            note_preview_miss(homeserver, "a.example"),
            PreviewSupport::Unknown
        );
        assert_eq!(preview_support(homeserver), PreviewSupport::Unknown);
    }

    #[test]
    fn miss_streak_gives_up() {
        let homeserver = "https://no-endpoint.example/";
        for index in 1..super::MISSES_BEFORE_UNSUPPORTED {
            assert_eq!(
                note_preview_miss(homeserver, &site(index)),
                PreviewSupport::Unknown
            );
        }
        assert_eq!(
            note_preview_miss(homeserver, &site(0)),
            PreviewSupport::Unsupported
        );
    }

    #[test]
    fn same_site_misses_count_once() {
        let homeserver = "https://spammed.example/";
        for _ in 0..super::MISSES_BEFORE_UNSUPPORTED * 4 {
            assert_eq!(
                note_preview_miss(homeserver, "dead.example"),
                PreviewSupport::Unknown
            );
        }
    }

    #[test]
    fn success_resets_streak() {
        let homeserver = "https://mostly-fine.example/";
        for index in 1..super::MISSES_BEFORE_UNSUPPORTED {
            note_preview_miss(homeserver, &site(index));
        }
        clear_preview_misses(homeserver);
        assert_eq!(
            note_preview_miss(homeserver, &site(0)),
            PreviewSupport::Unknown
        );
    }

    #[test]
    fn link_site_is_host() {
        assert_eq!(
            super::link_site("https://Dead.Example/a?b=1"),
            "dead.example"
        );
        assert_eq!(super::link_site("not a link"), "");
    }

    #[test]
    fn unsupported_verdict_expires() {
        let homeserver = "https://was-unsupported.example/";
        record_preview_support(homeserver, PreviewSupport::Unsupported);
        assert_eq!(preview_support(homeserver), PreviewSupport::Unsupported);
        let old = std::time::Instant::now()
            .checked_sub(super::UNSUPPORTED_TTL * 2)
            .expect("an instant in the past");
        super::memo().insert(homeserver.to_owned(), (PreviewSupport::Unsupported, old));
        assert_eq!(preview_support(homeserver), PreviewSupport::Unknown);
        record_preview_support(homeserver, PreviewSupport::Supported);
        super::memo().insert(homeserver.to_owned(), (PreviewSupport::Supported, old));
        assert_eq!(preview_support(homeserver), PreviewSupport::Supported);
    }

    #[test]
    fn reset_forgets_verdicts_and_misses() {
        let homeserver = "https://account-one.example/";
        record_preview_support(homeserver, PreviewSupport::Unsupported);
        for index in 1..super::MISSES_BEFORE_UNSUPPORTED {
            note_preview_miss(homeserver, &site(index));
        }
        crate::support::session_scope::end();
        assert_eq!(preview_support(homeserver), PreviewSupport::Unknown);
        // Without the reset, the old count makes this the eighth site.
        assert_eq!(
            note_preview_miss(homeserver, &site(0)),
            PreviewSupport::Unknown
        );
        crate::support::session_scope::end();
    }

    #[tokio::test]
    async fn lock_serializes_first_probe() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let homeserver = "https://lock.example/";
        let probes = Arc::new(AtomicUsize::new(0));
        let call = || {
            let probes = probes.clone();
            with_probe_lock::<(), _, _>(homeserver, move || async move {
                probes.fetch_add(1, Ordering::SeqCst);
                record_preview_support(homeserver, PreviewSupport::Unsupported);
                Ok(None)
            })
        };
        let results = tokio::join!(call(), call(), call(), call());
        for result in [results.0, results.1, results.2, results.3] {
            assert!(matches!(result, Ok(None)));
        }
        assert_eq!(probes.load(Ordering::SeqCst), 1, "exactly one probe flies");
        let late = call().await;
        assert!(matches!(late, Ok(None)));
        assert_eq!(probes.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn verdictless_probe_frees_lock() {
        use std::sync::Arc;
        use std::time::Duration;

        let homeserver = "https://slow-links.example/";
        let first = with_probe_lock::<(), _, _>(homeserver, || async { Ok(None) }).await;
        assert!(matches!(first, Ok(None)));
        assert_eq!(preview_support(homeserver), PreviewSupport::Unknown);
        // Each call waits for the other. Running one at a time would never finish.
        let both = Arc::new(tokio::sync::Barrier::new(2));
        let call = || {
            let both = both.clone();
            with_probe_lock::<(), _, _>(homeserver, move || async move {
                both.wait().await;
                Ok(None)
            })
        };
        let together = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(call(), call())
        })
        .await;
        assert!(together.is_ok(), "previews in parallel");
    }

    #[tokio::test]
    async fn waiting_preview_holds_no_permit() {
        use crate::matrix::media_limiter::free_media_permits;
        use std::time::Duration;

        let homeserver = "https://slow-probe.example/";
        let free = free_media_permits();
        let (release, held) = tokio::sync::oneshot::channel::<()>();
        let first = super::limited_probe::<(), _, _>(homeserver, || async move {
            let _ = held.await;
            Ok(None)
        });
        let second = super::limited_probe::<(), _, _>(homeserver, || async { Ok(None) });
        tokio::pin!(first, second);
        let busy = tokio::time::timeout(Duration::from_millis(50), async {
            tokio::join!(&mut first, &mut second)
        })
        .await;
        assert!(busy.is_err(), "first probe busy");
        assert_eq!(free_media_permits(), free - 1, "one permit taken");
        let _ = release.send(());
        let (first, second) = tokio::join!(first, second);
        assert!(matches!((first, second), (Ok(None), Ok(None))));
    }

    #[test]
    fn non_media_og_image_skipped() {
        let image = |value: &str| super::preview_image(&serde_json::json!({ "og:image": value }));
        assert!(image("https://tracker.example/pixel.png").is_none());
        assert!(image("mxc://").is_none());
        assert_eq!(
            image("mxc://server.example/abc").map(|uri| uri.to_string()),
            Some("mxc://server.example/abc".to_owned())
        );
        assert!(super::preview_image(&serde_json::json!({})).is_none());
    }
}

#[cfg(test)]
mod preview_error_tests {
    use matrix_sdk::config::RequestConfig;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use std::time::Duration;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    #[matrix_sdk_test::async_test]
    async fn test_failed_preview_names_no_link() {
        let server = MatrixMockServer::new().await;
        let client = server
            .client_builder()
            .on_builder(|builder| {
                builder.request_config(
                    RequestConfig::new()
                        .disable_retry()
                        .timeout(Duration::from_millis(200)),
                )
            })
            .build()
            .await;
        Mock::given(method("GET"))
            .and(path_regex("preview_url"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(5)))
            .mount(server.server())
            .await;
        let Err(text) =
            super::fetch_preview_data(&client, "https://private.example/doc".to_owned()).await
        else {
            panic!("the request times out");
        };
        assert!(!text.contains("private.example"), "{text}");
    }
}
