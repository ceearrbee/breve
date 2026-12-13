//! The app's single media upload path, which returns the `mxc://` URI. Uploads obey the shared
//! cooldown and report a trip (the server limits per account) but take no permit or pacing slot.

use std::time::Duration;

use matrix_sdk::ruma::api::client::media::create_content::v3::Response as UploadResponse;
use matrix_sdk::ruma::OwnedMxcUri;
use matrix_sdk::Client;

use super::media_limiter;

fn upload_delay() -> Option<Duration> {
    media_limiter::cooldown_remaining()
}

pub(crate) async fn max_upload_size(client: &Client) -> Option<u64> {
    client
        .load_or_fetch_max_upload_size()
        .await
        .ok()
        .map(u64::from)
}

pub(crate) async fn upload_bytes(
    client: &Client,
    mime: &mime::Mime,
    data: Vec<u8>,
) -> Result<OwnedMxcUri, String> {
    upload_media(client, mime, data)
        .await
        .map(|response| response.content_uri)
        .map_err(|error| crate::domain::error_text::Failure::from(error).to_string())
}

/// Like [`upload_bytes`] but returns the whole SDK response, for callers that keep the typed error
/// or read the blurhash. Every upload goes through it. Each waits for the cooldown, and a rate
/// limit stops all.
pub(crate) async fn upload_media(
    client: &Client,
    mime: &mime::Mime,
    data: Vec<u8>,
) -> matrix_sdk::Result<UploadResponse> {
    let kind = mime.essence_str().to_owned();
    let data = tokio::task::spawn_blocking(move || {
        crate::support::image_metadata::for_upload(&kind, data)
    })
    .await
    .ok()
    .flatten()
    .ok_or_else(|| {
        matrix_sdk::Error::UnknownError(Box::new(std::io::Error::other(
            crate::domain::error_text::Reason::PictureDetails.words(),
        )))
    })?;
    if let Some(delay) = upload_delay() {
        tokio::time::sleep(delay).await;
    }
    match client.media().upload(mime, data, None).await {
        Ok(response) => {
            media_limiter::note_media_ok();
            Ok(response)
        }
        Err(error) => {
            if let Some(limit) = media_limiter::rate_limit(&error) {
                media_limiter::note_rate_limited(limit.retry_after);
            }
            Err(error)
        }
    }
}

/// A certain byte match wins: GIO lets a name outrank weak magic (a PDF named `.png` stays a PDF).
/// Otherwise the name counts too, and unknown files get `application/octet-stream`.
pub(crate) fn mime_of(path: &std::path::Path, data: &[u8]) -> String {
    let (sniffed, uncertain) = gtk::gio::content_type_guess(None::<&std::path::Path>, data);
    let content_type = if uncertain || data.is_empty() {
        gtk::gio::content_type_guess(Some(path), data).0
    } else {
        sniffed
    };
    gtk::gio::content_type_get_mime_type(&content_type).map_or_else(
        || "application/octet-stream".to_owned(),
        |mime| mime.to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picture_mime_from_bytes_name() {
        let png = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        assert_eq!(mime_of(std::path::Path::new("avatar"), &png), "image/png");
        assert_eq!(
            mime_of(std::path::Path::new("avatar.jpg"), b""),
            "image/jpeg"
        );
    }

    #[test]
    fn certain_bytes_outrank_name() {
        let pdf = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog >>\n";
        assert_eq!(
            mime_of(std::path::Path::new("cat.png"), pdf),
            "application/pdf"
        );
        let webp = b"RIFF\x24\x00\x00\x00WEBPVP8 \x18\x00\x00\x00";
        assert_eq!(mime_of(std::path::Path::new("cat.png"), webp), "image/webp");
        assert_eq!(
            mime_of(std::path::Path::new("notes.txt"), b"just words"),
            "text/plain"
        );
    }

    #[test]
    fn upload_waits_out_cooldown() {
        assert!(upload_delay().is_none(), "free pipeline, no delay");

        media_limiter::pause_all(Duration::from_secs(30));
        let delay = upload_delay().expect("a cooldown is in force");
        assert!(delay > Duration::from_secs(20), "delay: {delay:?}");
    }
}

#[cfg(test)]
mod sdk_tests {
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;
    use serde_json::json;
    use wiremock::ResponseTemplate;

    use super::*;

    async fn upload_answers(server: &MatrixMockServer, answer: ResponseTemplate) -> Client {
        let client = server.client_builder().build().await;
        let limit = matrix_sdk::ruma::uint!(1_000_000);
        server
            .mock_authenticated_media_config()
            .ok(limit)
            .mount()
            .await;
        server.mock_media_config().ok(limit).mount().await;
        server
            .mock_upload()
            .respond_with(answer)
            .mock_once()
            .mount()
            .await;
        client
    }

    async fn upload(client: &Client) -> Result<OwnedMxcUri, String> {
        upload_bytes(client, &mime::IMAGE_PNG, vec![0; 8]).await
    }

    #[async_test]
    async fn test_rate_limited_upload_arms_cooldown() {
        let server = MatrixMockServer::new().await;
        let client = upload_answers(
            &server,
            ResponseTemplate::new(429).set_body_json(json!({
                "errcode": "M_LIMIT_EXCEEDED",
                "error": "Too many requests",
                "retry_after_ms": 5000
            })),
        )
        .await;

        let error = upload(&client).await.expect_err("a rate limit");
        let left = media_limiter::cooldown_remaining().expect(&error);
        assert!(left >= Duration::from_secs(4), "{left:?}");
    }

    #[async_test]
    async fn test_oversize_upload_no_pause() {
        let server = MatrixMockServer::new().await;
        let client = upload_answers(
            &server,
            ResponseTemplate::new(413).set_body_json(json!({
                "errcode": "M_TOO_LARGE",
                "error": "Too large"
            })),
        )
        .await;

        let error = upload(&client).await.expect_err("too large");
        assert!(error.contains("M_TOO_LARGE"), "{error}");
        assert_eq!(media_limiter::cooldown_remaining(), None);
    }

    #[async_test]
    async fn test_unknown_upload_limit_is_none() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .mock_authenticated_media_config()
            .error500()
            .mount()
            .await;
        server.mock_media_config().error500().mount().await;

        assert_eq!(max_upload_size(&client).await, None);
    }
}
