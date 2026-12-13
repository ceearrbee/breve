//! Dehydrated device (MSC3814) over `Encryption::dehydrated_devices`. A start rehydrates the
//! old device and uploads a new one. Breve keeps no recovery key, so renewal ends with the run.

use std::sync::{LazyLock, Mutex, MutexGuard};

use futures_util::{FutureExt, StreamExt};
use matrix_sdk::encryption::dehydrated_devices::DehydratedDeviceEvent;
use matrix_sdk::Client;

use super::support::{self, Endpoint, Verdict};
use super::EncryptionError;

static RENEWING: LazyLock<Mutex<Option<String>>> = LazyLock::new(Mutex::default);

fn renewing_lock() -> MutexGuard<'static, Option<String>> {
    crate::support::locks::lock(&RENEWING)
}

fn session_of(client: &Client) -> Option<String> {
    Some(format!("{}|{}", client.user_id()?, client.device_id()?))
}

/// Called at session end. The renewal task belonged to the old client. Signing in again on the
/// same device doesn't renew until the device is started again.
pub(crate) fn forget_renewal() {
    *renewing_lock() = None;
}

pub(crate) fn renewing(client: &Client) -> bool {
    session_of(client).is_some_and(|session| renewing_lock().as_ref() == Some(&session))
}

/// `None` is a failure that says nothing about the route, such as the network. See
/// [`super::support`].
pub(crate) async fn supported(client: &Client) -> Option<bool> {
    let homeserver = client.homeserver().to_string();
    match support::verdict(&homeserver, Endpoint::DehydratedDevice) {
        Some(Verdict::NotServed) => return Some(false),
        Some(Verdict::Served) => return Some(true),
        None => {}
    }
    match client
        .encryption()
        .dehydrated_devices()
        .is_supported()
        .await
    {
        Ok(served) => {
            let verdict = if served {
                Verdict::Served
            } else {
                Verdict::NotServed
            };
            support::record(&homeserver, Endpoint::DehydratedDevice, verdict);
            Some(served)
        }
        Err(error) => {
            tracing::warn!(%error, "failed to check homeserver support for dehydrated devices");
            None
        }
    }
}

/// Opens secret storage with `recovery_key`, rehydrates the earlier device, uploads a new one and
/// renews it weekly. Returns how many room keys the rehydration restored.
pub(crate) async fn start(client: &Client, recovery_key: String) -> Result<usize, EncryptionError> {
    let store = client
        .encryption()
        .secret_storage()
        .open_secret_store(recovery_key.trim())
        .await
        .map_err(EncryptionError::secret_storage)?;
    let devices = client.encryption().dehydrated_devices();
    let mut events = std::pin::pin!(devices.state_stream());
    devices
        .start(&store)
        .await
        .map_err(EncryptionError::dehydrated)?;
    if let Some(session) = session_of(client) {
        *renewing_lock() = Some(session);
    }
    let mut imported = 0;
    while let Some(item) = events.next().now_or_never().flatten() {
        if let Ok(DehydratedDeviceEvent::RehydrationCompleted {
            room_keys_imported, ..
        }) = item
        {
            imported = room_keys_imported;
        }
    }
    Ok(imported)
}

/// Deletes the dehydrated device on the homeserver and stops renewal. Keys it holds
/// that Breve hasn't read are lost.
pub(crate) async fn stop(client: &Client) -> Result<(), EncryptionError> {
    client
        .encryption()
        .dehydrated_devices()
        .delete()
        .await
        .map_err(EncryptionError::dehydrated)?;
    if let Some(session) = session_of(client) {
        let mut held = renewing_lock();
        if held.as_ref() == Some(&session) {
            *held = None;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn session_end_forgets_renewal() {
        *super::renewing_lock() = Some("@me:example.org|DEVICE".to_owned());
        super::forget_renewal();
        assert!(super::renewing_lock().is_none());
    }

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;
    use wiremock::ResponseTemplate;

    use super::*;

    #[async_test]
    async fn test_new_session_is_not_renewing() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        assert!(!renewing(&client));
    }

    #[async_test]
    async fn test_not_found_means_served() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .mock_get_dehydrated_device()
            .not_found()
            .mock_once()
            .mount()
            .await;

        assert_eq!(supported(&client).await, Some(true));
        assert_eq!(supported(&client).await, Some(true));
        let homeserver = client.homeserver().to_string();
        assert_eq!(
            support::verdict(&homeserver, Endpoint::DehydratedDevice),
            Some(Verdict::Served)
        );
    }

    #[async_test]
    async fn test_unrecognized_means_not_served() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .mock_get_dehydrated_device()
            .error_unrecognized()
            .mock_once()
            .mount()
            .await;

        assert_eq!(supported(&client).await, Some(false));
        assert_eq!(supported(&client).await, Some(false));
        let homeserver = client.homeserver().to_string();
        assert!(support::not_served(&homeserver, Endpoint::DehydratedDevice));
    }

    #[async_test]
    async fn test_refusal_leaves_support_unknown() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .mock_get_dehydrated_device()
            .respond_with(ResponseTemplate::new(403).set_body_json(serde_json::json!({
                "errcode": "M_FORBIDDEN",
                "error": "Not for this account",
            })))
            .expect(2)
            .mount()
            .await;

        assert_eq!(supported(&client).await, None);
        assert_eq!(supported(&client).await, None);
        let homeserver = client.homeserver().to_string();
        assert_eq!(
            support::verdict(&homeserver, Endpoint::DehydratedDevice),
            None
        );
    }
}
