//! Reads another user's verification state and devices from the crypto store without a request.
//! A user no shared encrypted room tracks has no identity here.

use matrix_sdk::ruma::UserId;
use matrix_sdk::Client;

use super::EncryptionError;
use crate::domain::user_trust::{order_devices, TrustState, UserDevice};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UserTrust {
    pub state: TrustState,
    pub devices: Vec<UserDevice>,
}

/// Virtual devices (MSC3814) and deleted devices don't count.
pub(crate) async fn user_trust(
    client: &Client,
    user_id: &UserId,
) -> Result<UserTrust, EncryptionError> {
    let encryption = client.encryption();
    let identity = encryption
        .get_user_identity(user_id)
        .await
        .map_err(EncryptionError::new)?;
    let state = TrustState::of(
        identity
            .as_ref()
            .map(|identity| (identity.is_verified(), identity.was_previously_verified())),
    );
    let own = client.device_id();
    let is_own_user = client.user_id() == Some(user_id);
    let mut devices: Vec<UserDevice> = encryption
        .get_user_devices(user_id)
        .await
        .map_err(EncryptionError::new)?
        .devices()
        .filter(|device| !device.is_deleted() && !device.is_dehydrated())
        .map(|device| UserDevice {
            id: device.device_id().to_string(),
            name: device
                .display_name()
                .map(super::clean_name)
                .unwrap_or_default(),
            verified: device.is_verified(),
            current: is_own_user && own == Some(device.device_id()),
        })
        .collect();
    order_devices(&mut devices);
    Ok(UserTrust { state, devices })
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::user_id;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;

    use super::*;

    #[async_test]
    async fn test_unknown_person_no_identity() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;

        let trust = user_trust(&client, user_id!("@bob:localhost"))
            .await
            .expect("a read of the store");
        assert_eq!(trust.state, TrustState::NoIdentity);
        assert!(trust.devices.is_empty());
    }
}
