//! Users in an encrypted room whose identity changed, from the SDK's identity status stream.
//! Accepting a change pins the new identity or withdraws the old verification.

use futures_util::StreamExt;
use matrix_sdk::ruma::UserId;
use matrix_sdk::{Client, Room};
use matrix_sdk_base::crypto::IdentityState;
use tokio::sync::mpsc;

use super::EncryptionError;
use crate::domain::identity_change::{ChangeKind, ChangeList};

// `None` clears the user's warning.
fn kind_of(state: &IdentityState) -> Option<ChangeKind> {
    match state {
        IdentityState::PinViolation => Some(ChangeKind::Changed),
        IdentityState::VerificationViolation => Some(ChangeKind::VerifiedChanged),
        IdentityState::Verified | IdentityState::Pinned => None,
    }
}

/// Sends the change list after each batch, or nothing for an unencrypted room, and ends when the
/// receiver drops.
pub(crate) fn watch_identity_changes(room: Room) -> mpsc::UnboundedReceiver<ChangeList> {
    let (tx, rx) = mpsc::unbounded_channel();
    crate::support::runtime::spawn_detached(async move {
        if super::encryption_of(&room).await == Some(false)
            && !wait_for_encryption(&room, &tx).await
        {
            return;
        }
        let stream = match room.subscribe_to_identity_status_changes().await {
            Ok(stream) => stream,
            Err(error) => {
                tracing::warn!(%error, "failed to read room identity changes");
                return;
            }
        };
        let mut stream = std::pin::pin!(stream);
        let mut list = ChangeList::default();
        loop {
            let batch = tokio::select! {
                () = tx.closed() => break,
                batch = stream.next() => batch,
            };
            let Some(batch) = batch else {
                break;
            };
            let mut named = Vec::with_capacity(batch.len());
            for change in batch {
                let entry = match kind_of(&change.changed_to) {
                    Some(kind) => Some((display_name(&room, &change.user_id).await, kind)),
                    None => None,
                };
                named.push((change.user_id.to_string(), entry));
            }
            list.apply(named);
            if tx.send(list.clone()).is_err() {
                break;
            }
        }
    });
    rx
}

// Waits for encryption to turn on (it can at any time and never turns off) and returns `false` if
// the receiver drops first.
async fn wait_for_encryption<T>(room: &Room, tx: &mpsc::UnboundedSender<T>) -> bool {
    let mut info = room.subscribe_info();
    loop {
        if room.encryption_state().is_encrypted() {
            return true;
        }
        let next = tokio::select! {
            () = tx.closed() => return false,
            next = info.next() => next,
        };
        if next.is_none() {
            return false;
        }
    }
}

async fn display_name(room: &Room, user_id: &UserId) -> String {
    room.get_member_no_sync(user_id)
        .await
        .ok()
        .flatten()
        .and_then(|member| member.display_name().map(str::to_owned))
        .unwrap_or_default()
}

/// Pins a changed identity. For a verified one, withdrawing the verification pins the new identity
/// too.
pub(crate) async fn accept_identity_change(
    client: &Client,
    user_id: &UserId,
    kind: ChangeKind,
) -> Result<(), EncryptionError> {
    let identity = client
        .encryption()
        .get_user_identity(user_id)
        .await
        .map_err(EncryptionError::new)?
        .ok_or_else(|| EncryptionError::new("this user has no cross-signing identity"))?;
    match kind {
        ChangeKind::Changed => identity.pin().await,
        ChangeKind::VerifiedChanged => identity.withdraw_verification().await,
    }
    .map_err(EncryptionError::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_violation_is_warning() {
        assert_eq!(
            kind_of(&IdentityState::PinViolation),
            Some(ChangeKind::Changed)
        );
        assert_eq!(
            kind_of(&IdentityState::VerificationViolation),
            Some(ChangeKind::VerifiedChanged)
        );
        assert_eq!(kind_of(&IdentityState::Pinned), None);
        assert_eq!(kind_of(&IdentityState::Verified), None);
    }
}

#[cfg(test)]
mod sdk_tests {
    use matrix_sdk::ruma::user_id;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;

    use super::*;

    // A room that turns encryption on later must still warn. The watch lives until its receiver
    // drops.
    #[async_test]
    async fn test_plain_room_watch_waits() {
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_plain_room(
            &server,
            matrix_sdk::ruma::room_id!("!plain:localhost"),
        )
        .await;
        let rx = watch_identity_changes(room);
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(!rx.is_closed(), "waits for encryption");
    }

    #[async_test]
    async fn test_accept_without_identity_says_why() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .mock_upload_cross_signing_signatures()
            .ok()
            .never()
            .mount()
            .await;

        let error =
            accept_identity_change(&client, user_id!("@bob:localhost"), ChangeKind::Changed)
                .await
                .expect_err("no identity");
        assert!(!error.message().is_empty());
    }
}
