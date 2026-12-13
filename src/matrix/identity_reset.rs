//! Resets the account's cryptographic identity after losing the recovery key and every verified
//! device. The SDK removes the backup and recovery and creates new cross-signing keys on a proof.

use std::sync::Arc;

use matrix_sdk::encryption::recovery::IdentityResetHandle;
use matrix_sdk::encryption::CrossSigningResetAuthType;
use matrix_sdk::ruma::api::client::uiaa::AuthData;
use matrix_sdk::Client;
use matrix_sdk_base::RoomStateFilter;

use super::sessions::{auth_data, confirm_for, Confirm, Proof};
use super::EncryptionError;

/// The SDK handle, plus the proof it polls with when approval happens on the authorization server.
#[derive(Clone)]
pub(crate) struct IdentityReset(Arc<IdentityResetHandle>, Option<AuthData>);

impl std::fmt::Debug for IdentityReset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IdentityReset").finish_non_exhaustive()
    }
}

/// `None` with [`Confirm::Done`] means the homeserver asked for no proof and the reset is complete.
pub(crate) async fn begin_identity_reset(
    client: &Client,
) -> Result<(Option<IdentityReset>, Confirm), EncryptionError> {
    let handle = client
        .encryption()
        .recovery()
        .reset_identity()
        .await
        .map_err(EncryptionError::new)?;
    let Some(handle) = handle else {
        return Ok((None, Confirm::Done));
    };
    let (confirm, approval) = match handle.auth_type() {
        CrossSigningResetAuthType::Uiaa(info) => (confirm_for(client, info.auth_info()), None),
        CrossSigningResetAuthType::OAuth(info) => (
            Confirm::Approve {
                url: info.approval_url.to_string(),
            },
            Some(info.as_auth_data()),
        ),
    };
    Ok((Some(IdentityReset(Arc::new(handle), approval)), confirm))
}

/// Without a proof (approval on the authorization server) the SDK polls until the approval arrives.
pub(crate) async fn finish_identity_reset(
    client: &Client,
    reset: IdentityReset,
    proof: Option<Proof>,
) -> Result<(), EncryptionError> {
    let auth = proof_or_approval(proof.map(|proof| auth_data(client, proof)), reset.1.clone())
        .ok_or_else(|| EncryptionError::new("the homeserver asks for a proof"))?;
    reset.0.reset(auth).await.map_err(EncryptionError::new)
}

/// An unknown answer (no sliding sync, slow homeserver) counts as yes.
pub(crate) async fn has_encrypted_rooms(client: &Client) -> bool {
    left_encrypted_room(client)
        || client
            .has_encrypted_rooms(ENCRYPTED_ROOMS_WAIT)
            .await
            .inspect_err(|error| tracing::info!(%error, "no answer on encrypted rooms"))
            .unwrap_or(true)
}

// Left or banned encrypted rooms count. Their history is in the backup.
fn left_encrypted_room(client: &Client) -> bool {
    client
        .rooms_filtered(RoomStateFilter::LEFT | RoomStateFilter::BANNED)
        .iter()
        .any(|room| room.encryption_state().is_encrypted())
}

const ENCRYPTED_ROOMS_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

fn proof_or_approval(proof: Option<AuthData>, approval: Option<AuthData>) -> Option<AuthData> {
    proof.or(approval)
}

pub(crate) async fn cancel_identity_reset(reset: IdentityReset) {
    reset.0.cancel().await;
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::api::client::uiaa::{AuthData, FallbackAcknowledgement, OAuth};

    use super::proof_or_approval;

    fn typed() -> AuthData {
        AuthData::FallbackAcknowledgement(FallbackAcknowledgement::new("typed".to_owned()))
    }

    fn approval() -> AuthData {
        AuthData::OAuth(OAuth::new())
    }

    #[test]
    fn typed_proof_wins_over_approval() {
        let auth = proof_or_approval(Some(typed()), Some(approval()));
        assert!(matches!(auth, Some(AuthData::FallbackAcknowledgement(_))));
    }

    #[test]
    fn approval_alone_sends_oauth_reset() {
        assert!(matches!(
            proof_or_approval(None, Some(approval())),
            Some(AuthData::OAuth(_))
        ));
    }

    #[matrix_sdk_test::async_test]
    async fn test_unknown_answer_counts_as_encrypted() {
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        // No joined room and no sliding-sync mock. The SDK can't answer.
        assert!(super::has_encrypted_rooms(&client).await);
    }

    #[matrix_sdk_test::async_test]
    async fn test_joined_room_encryption_found() {
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .mock_room_state_encryption()
            .encrypted()
            .mount()
            .await;
        server
            .sync_joined_room(&client, matrix_sdk::ruma::room_id!("!e:localhost"))
            .await;
        assert!(super::has_encrypted_rooms(&client).await);
    }

    // The SDK counts joined rooms only, but a left room's history is in the backup too.
    #[matrix_sdk_test::async_test]
    async fn test_left_room_encryption_found() {
        use matrix_sdk_test::{event_factory::EventFactory, LeftRoomBuilder};
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let encryption = EventFactory::new()
            .sender(*crate::support::test_users::ALICE)
            .room_encryption();
        server
            .sync_room(
                &client,
                LeftRoomBuilder::new(matrix_sdk::ruma::room_id!("!l:localhost"))
                    .add_timeline_event(encryption),
            )
            .await;
        assert!(super::left_encrypted_room(&client));
    }

    #[matrix_sdk_test::async_test]
    async fn test_banned_room_counts_as_left() {
        use matrix_sdk_test::{event_factory::EventFactory, LeftRoomBuilder};
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let encryption = EventFactory::new()
            .sender(*crate::support::test_users::ALICE)
            .room_encryption();
        let room = server
            .sync_room(
                &client,
                LeftRoomBuilder::new(matrix_sdk::ruma::room_id!("!b:localhost"))
                    .add_timeline_event(encryption),
            )
            .await;
        // Sliding sync marks a ban this way. The mock serves classic sync alone.
        room.update_room_info(|mut info| {
            info.mark_as_banned();
            (
                info,
                matrix_sdk_base::RoomInfoNotableUpdateReasons::MEMBERSHIP,
            )
        })
        .await;
        assert_eq!(room.state(), matrix_sdk::RoomState::Banned);
        assert!(super::left_encrypted_room(&client));
    }

    #[test]
    fn no_proof_sends_nothing() {
        assert!(proof_or_approval(None, None).is_none());
    }
}
