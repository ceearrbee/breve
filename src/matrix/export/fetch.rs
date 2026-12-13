//! Downloads one export attachment. The SDK fetches it with authenticated media and
//! decrypts it, and the client's media fetcher puts the request under the shared limiter.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use matrix_sdk::media::{MediaFormat, MediaRequestParameters};
use matrix_sdk::ruma::events::room::MediaSource;
use matrix_sdk::Client;

const STOP_POLL: Duration = Duration::from_millis(200);

#[derive(Debug)]
pub(super) enum Fetched {
    Bytes(Vec<u8>),
    /// The homeserver didn't give the file, so it stays a link.
    Failed,
    Stopped,
}

/// The store keeps no copy. An export of a large room can fill it.
pub(super) async fn fetch(client: &Client, source: MediaSource, stop: &AtomicBool) -> Fetched {
    let request = MediaRequestParameters {
        source,
        format: MediaFormat::File,
    };
    let media = client.media();
    let download = media.get_media_content(&request, false);
    tokio::select! {
        result = download => match result {
            Ok(bytes) => Fetched::Bytes(bytes),
            Err(error) => {
                // The error can name the file. It stays out of the log.
                tracing::debug!(
                    rate_limited = crate::matrix::media_limiter::rate_limit(&error).is_some(),
                    "export file failed to download"
                );
                Fetched::Failed
            }
        },
        () = until_stopped(stop) => Fetched::Stopped,
    }
}

pub(super) async fn until_stopped(stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        tokio::time::sleep(STOP_POLL).await;
    }
}
