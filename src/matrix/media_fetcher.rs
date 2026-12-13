//! Routes the SDK's media requests through the shared limiter, so each takes the pacing window
//! and a permit and makes one fetch. The avatar code retries. A store hit never gets here.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use matrix_sdk::config::RequestConfig;
use matrix_sdk::media::{DefaultMediaFetcher, MediaFetcher, MediaFormat, MediaRequestParameters};
use matrix_sdk::BoxFuture;
use matrix_sdk::Client;

use super::media_limiter;

// Lets a test prove an SDK-initiated request reached this fetcher.
#[cfg(test)]
static FETCHES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[derive(Debug)]
pub(crate) struct LimitedMediaFetcher;

impl MediaFetcher for LimitedMediaFetcher {
    fn fetch_media_content<'a>(
        &'a self,
        client: &'a Client,
        request: &'a MediaRequestParameters,
    ) -> BoxFuture<'a, Result<Vec<u8>, matrix_sdk::Error>> {
        Box::pin(limited(client, request, None))
    }

    fn fetch_media_content_with_config<'a>(
        &'a self,
        client: &'a Client,
        request: &'a MediaRequestParameters,
        request_config: RequestConfig,
    ) -> BoxFuture<'a, Result<Vec<u8>, matrix_sdk::Error>> {
        Box::pin(limited(client, request, Some(request_config)))
    }
}

async fn limited(
    client: &Client,
    request: &MediaRequestParameters,
    config: Option<RequestConfig>,
) -> Result<Vec<u8>, matrix_sdk::Error> {
    #[cfg(test)]
    FETCHES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

    // The SDK has no download timeout, so a stalled download would hold its permit forever.
    let limit = deadline(&request.format);
    let fetch = || async {
        match config {
            Some(config) => {
                DefaultMediaFetcher
                    .fetch_media_content_with_config(client, request, config)
                    .await
            }
            None => {
                DefaultMediaFetcher
                    .fetch_media_content(client, request)
                    .await
            }
        }
    };
    if media_limiter::already_limited() {
        // The caller already holds the permit and window. Taking another would deadlock on its
        // own caller's permit.
        return within(limit, fetch()).await;
    }
    media_limiter::under_media_limiter(|| within(limit, fetch())).await
}

fn deadline(format: &MediaFormat) -> Duration {
    match format {
        MediaFormat::File => Duration::from_mins(10),
        MediaFormat::Thumbnail(_) => Duration::from_mins(1),
    }
}

async fn within(
    limit: Duration,
    fetch: impl std::future::Future<Output = Result<Vec<u8>, matrix_sdk::Error>>,
) -> Result<Vec<u8>, matrix_sdk::Error> {
    tokio::time::timeout(limit, fetch)
        .await
        .unwrap_or_else(|_| Err(media_limiter::gave_up("the download took too long")))
}

pub(crate) fn fetcher() -> Arc<dyn MediaFetcher> {
    static FETCHER: OnceLock<Arc<dyn MediaFetcher>> = OnceLock::new();
    FETCHER
        .get_or_init(|| Arc::new(LimitedMediaFetcher))
        .clone()
}

#[cfg(test)]
fn fetch_count() -> usize {
    FETCHES.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(test)]
mod sdk_tests {
    use std::time::Duration;

    use matrix_sdk::media::{MediaFormat, MediaRequestParameters};
    use matrix_sdk::ruma::owned_mxc_uri;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::{deadline, fetch_count, fetcher, within};

    #[async_test]
    async fn test_stalled_fetch_times_out() {
        let stalled = within(Duration::from_millis(20), std::future::pending()).await;
        assert!(stalled.is_err());
        let answered = within(Duration::from_secs(5), async { Ok(vec![1]) }).await;
        assert_eq!(answered.ok(), Some(vec![1]));
    }

    #[test]
    fn file_waits_longer_than_thumbnail() {
        use matrix_sdk::media::MediaThumbnailSettings;
        use matrix_sdk::ruma::UInt;
        let thumbnail = MediaFormat::Thumbnail(MediaThumbnailSettings::new(
            UInt::from(64_u32),
            UInt::from(64_u32),
        ));
        assert!(deadline(&MediaFormat::File) > deadline(&thumbnail));
        assert!(deadline(&MediaFormat::File) <= Duration::from_mins(10));
    }
    use crate::matrix::media_limiter::{media_permit, with_limiter_marked, MEDIA_CONCURRENCY};

    fn a_request() -> MediaRequestParameters {
        MediaRequestParameters {
            source: matrix_sdk::ruma::events::room::MediaSource::Plain(owned_mxc_uri!(
                "mxc://localhost/a-picture"
            )),
            format: MediaFormat::File,
        }
    }

    #[async_test]
    async fn test_sdk_avatar_fetch_reaches_fetcher() {
        let server = MatrixMockServer::new().await;
        let client = server
            .client_builder()
            .on_builder(|builder| builder.media_fetcher(fetcher()))
            .build()
            .await;
        // `Account::get_avatar_url` fetches just that field and the SDK's mock server has no helper
        // for it.
        Mock::given(method("GET"))
            .and(path_regex(r"^/_matrix/client/v3/profile/.*/avatar_url"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "avatar_url": "mxc://localhost/an-avatar"
            })))
            .mount(server.server())
            .await;
        server
            .mock_authed_media_download()
            .ok_bytes(b"a picture".to_vec())
            .mock_once()
            .mount()
            .await;

        let before = fetch_count();
        let avatar = client
            .account()
            .get_avatar(MediaFormat::File)
            .await
            .expect("the avatar was served");

        assert_eq!(avatar.as_deref(), Some(b"a picture".as_slice()));
        assert_eq!(fetch_count(), before + 1, "one fetch counted");
    }

    #[async_test]
    async fn test_config_fetch_takes_same_path() {
        use matrix_sdk::config::RequestConfig;
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .mock_authed_media_download()
            .ok_bytes(b"a picture".to_vec())
            .mock_once()
            .mount()
            .await;

        let before = fetch_count();
        let bytes = fetcher()
            .fetch_media_content_with_config(&client, &a_request(), RequestConfig::new())
            .await
            .expect("the picture was served");

        assert_eq!(bytes, b"a picture".to_vec());
        assert_eq!(fetch_count(), before + 1, "one fetch counted");
    }

    #[async_test]
    async fn test_marked_fetch_skips_permit() {
        let server = MatrixMockServer::new().await;
        let client = server
            .client_builder()
            .on_builder(|builder| builder.media_fetcher(fetcher()))
            .build()
            .await;
        server
            .mock_authed_media_download()
            .ok_bytes(b"a picture".to_vec())
            .mount()
            .await;

        let mut held = Vec::new();
        for _ in 0..MEDIA_CONCURRENCY {
            held.push(media_permit().await);
        }

        let request = a_request();
        let media = client.media();
        let bytes = tokio::time::timeout(
            Duration::from_secs(5),
            with_limiter_marked(media.get_media_content(&request, false)),
        )
        .await
        .expect("a marked fetch must not wait for a permit")
        .expect("the picture was served");

        assert_eq!(bytes, b"a picture");
        drop(held);
    }

    // The SDK reads its media store first, so the download mock must never be called.
    #[async_test]
    async fn test_cache_hit_never_reaches_fetcher() {
        let server = MatrixMockServer::new().await;
        let client = server
            .client_builder()
            .on_builder(|builder| builder.media_fetcher(fetcher()))
            .build()
            .await;
        server
            .mock_authed_media_download()
            .ok_bytes(b"from the network".to_vec())
            .mock_once()
            .mount()
            .await;

        let request = a_request();
        let media = client.media();
        let first = media
            .get_media_content(&request, true)
            .await
            .expect("the first fetch went to the server");
        let before = fetch_count();
        let second = media
            .get_media_content(&request, true)
            .await
            .expect("the second fetch was served by the store");

        assert_eq!(first, second);
        assert_eq!(fetch_count(), before, "no network fetch");
    }
}
