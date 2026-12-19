//! E2EE status and key-backup recovery over `client.encryption()`. A recovery key opens secret
//! storage and cross-signing and downloads room keys.

use futures_util::StreamExt;
use matrix_sdk::encryption::dehydrated_devices::DehydratedDeviceError;
use matrix_sdk::encryption::recovery::{RecoveryError, RecoveryState};
use matrix_sdk::encryption::secret_storage::SecretStorageError;
use matrix_sdk::encryption::VerificationState;
use matrix_sdk::encryption::{KeyExportError, RoomKeyImportError};
use matrix_sdk::Client;
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EncryptionFailure {
    WrongKey,
    NoRecovery,
    WrongPassphrase,
    NotAKeyFile,
    Other,
}

/// `Display` carries the SDK detail for the log only. Users read [`EncryptionError::message`].
#[derive(Debug, thiserror::Error)]
#[error("encryption operation failed: {detail}")]
pub(crate) struct EncryptionError {
    kind: EncryptionFailure,
    detail: String,
}

impl EncryptionError {
    pub(crate) fn new(error: impl std::fmt::Display) -> Self {
        Self::of(EncryptionFailure::Other, error)
    }

    fn of(kind: EncryptionFailure, error: impl std::fmt::Display) -> Self {
        Self {
            kind,
            detail: error.to_string(),
        }
    }

    pub(crate) fn recovery(error: RecoveryError) -> Self {
        Self::of(recovery_failure(&error), error)
    }

    pub(crate) fn import(error: RoomKeyImportError) -> Self {
        Self::of(import_failure(&error), error)
    }

    pub(crate) fn secret_storage(error: SecretStorageError) -> Self {
        Self::of(secret_storage_failure(&error), error)
    }

    pub(crate) fn dehydrated(error: DehydratedDeviceError) -> Self {
        let kind = match &error {
            DehydratedDeviceError::SecretStorage(error) => secret_storage_failure(error),
            _ => EncryptionFailure::Other,
        };
        Self::of(kind, error)
    }

    pub(crate) fn message(&self) -> String {
        let known = (self.kind == EncryptionFailure::Other)
            .then(|| crate::domain::error_text::known_reason(&self.detail))
            .flatten();
        known.unwrap_or_else(|| failure_message(self.kind))
    }
}

from_panicked!(EncryptionError, |panicked| Self::new(panicked));

fn recovery_failure(error: &RecoveryError) -> EncryptionFailure {
    match error {
        RecoveryError::SecretStorage(error) => secret_storage_failure(error),
        _ => EncryptionFailure::Other,
    }
}

fn secret_storage_failure(error: &SecretStorageError) -> EncryptionFailure {
    match error {
        SecretStorageError::SecretStorageKey(_) => EncryptionFailure::WrongKey,
        SecretStorageError::MissingKeyInfo { .. } => EncryptionFailure::NoRecovery,
        _ => EncryptionFailure::Other,
    }
}

fn import_failure(error: &RoomKeyImportError) -> EncryptionFailure {
    match error {
        RoomKeyImportError::Export(KeyExportError::InvalidMac) => {
            EncryptionFailure::WrongPassphrase
        }
        RoomKeyImportError::Export(_) => EncryptionFailure::NotAKeyFile,
        _ => EncryptionFailure::Other,
    }
}

fn failure_message(kind: EncryptionFailure) -> String {
    match kind {
        EncryptionFailure::WrongKey => gettextrs::gettext(
            "This recovery key isn't correct. Make sure you typed all of it, then try again.",
        ),
        EncryptionFailure::NoRecovery => gettextrs::gettext(
            "This account has no recovery key. Verify with another device instead.",
        ),
        EncryptionFailure::WrongPassphrase => {
            gettextrs::gettext("This passphrase doesn't open the key file.")
        }
        EncryptionFailure::NotAKeyFile => gettextrs::gettext("This file isn't a key file."),
        EncryptionFailure::Other => {
            gettextrs::gettext("The action didn't finish. Make sure you're online, then try again.")
        }
    }
}

/// Mirrors the SDK's [`RecoveryState`] so it doesn't leak into the UI layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecoveryStatus {
    Enabled,
    Disabled,
    Incomplete,
    Unknown,
}

impl From<RecoveryState> for RecoveryStatus {
    fn from(state: RecoveryState) -> Self {
        match state {
            RecoveryState::Enabled => Self::Enabled,
            RecoveryState::Disabled => Self::Disabled,
            RecoveryState::Incomplete => Self::Incomplete,
            RecoveryState::Unknown => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum RecoveryAffordance {
    None,
    /// A backup exists but this session lacks the secrets. Unlock it with the key.
    Unlock,
    Create,
    /// A backup exists on the server but recovery is disabled locally. Reset it.
    Reset,
    /// State not yet determined (right after login, before sync settles).
    #[default]
    Checking,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BackupBlock {
    Blocks,
    Clear,
    /// The check failed or hasn't run. It blocks a new key, and offers neither Replace nor
    /// Reset, until a check answers.
    Unknown,
}

// Only `Disabled` reads the backup. A new account is `Create`, a half-set-up one `Reset`, and
// an unanswered check is `Checking`.
fn recovery_affordance(status: RecoveryStatus, backup: BackupBlock) -> RecoveryAffordance {
    match status {
        RecoveryStatus::Enabled => RecoveryAffordance::None,
        RecoveryStatus::Incomplete => RecoveryAffordance::Unlock,
        RecoveryStatus::Disabled => match backup {
            BackupBlock::Blocks => RecoveryAffordance::Reset,
            BackupBlock::Clear => RecoveryAffordance::Create,
            BackupBlock::Unknown => RecoveryAffordance::Checking,
        },
        RecoveryStatus::Unknown => RecoveryAffordance::Checking,
    }
}

/// `(title, button)` for the recovery banner, or `None` to keep it hidden.
pub(crate) fn recovery_banner_copy(affordance: RecoveryAffordance) -> Option<(String, String)> {
    match affordance {
        RecoveryAffordance::None | RecoveryAffordance::Checking => None,
        RecoveryAffordance::Unlock => Some((
            gettextrs::gettext("Unlock encrypted history"),
            gettextrs::gettext("Unlock"),
        )),
        RecoveryAffordance::Create => Some((
            gettextrs::gettext("Keep access to your encrypted messages"),
            gettextrs::gettext("Turn On Recovery…"),
        )),
        RecoveryAffordance::Reset => Some((
            gettextrs::gettext("Finish encryption setup"),
            gettextrs::gettext("Review"),
        )),
    }
}

// Cap on `sign_out_facts`'s wait for the backup. A full backup answers at once.
const UPLOAD_CHECK: std::time::Duration = std::time::Duration::from_secs(2);

/// Inputs for [`crate::domain::sign_out::risk`]. Only an enabled backup waits, for at most
/// [`UPLOAD_CHECK`], for the keys to upload.
pub(crate) async fn sign_out_facts(client: &Client) -> crate::domain::sign_out::Facts {
    use crate::domain::sign_out::{Facts, Recovery};
    let recovery = match recovery_status(client) {
        RecoveryStatus::Enabled => Recovery::On,
        RecoveryStatus::Disabled => Recovery::Off,
        RecoveryStatus::Incomplete => Recovery::Incomplete,
        RecoveryStatus::Unknown => Recovery::Unknown,
    };
    let backups = client.encryption().backups();
    let backup_on = backups.are_enabled().await;
    let keys_uploaded = backup_on && keys_in_backup(client, UPLOAD_CHECK).await;
    Facts {
        recovery,
        backup_on,
        keys_uploaded,
        device_verified: device_verified(client),
    }
}

/// Waits up to `limit` for the backup to hold every key from this device. `false` on a
/// timeout, a disabled backup or a network failure.
pub(crate) async fn keys_in_backup(client: &Client, limit: std::time::Duration) -> bool {
    let backups = client.encryption().backups();
    match tokio::time::timeout(limit, backups.wait_for_steady_state()).await {
        Ok(Ok(())) => true,
        Ok(Err(error)) => {
            tracing::info!(%error, "key backup state unstable");
            false
        }
        Err(_) => false,
    }
}

pub(crate) fn recovery_status(client: &Client) -> RecoveryStatus {
    client.encryption().recovery().state().into()
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct EncryptionStatus {
    pub session_verified: bool,
    pub recovery: RecoveryStatus,
    /// Whether a server backup blocks a new key (drives create vs reset).
    pub backup: BackupBlock,
}

impl EncryptionStatus {
    pub(crate) fn affordance(self) -> RecoveryAffordance {
        recovery_affordance(self.recovery, self.backup)
    }

    /// Status for the line under Recovery. While the page still checks the server it reports
    /// `Unknown`. A "turn on recovery" line would have no button yet.
    pub(crate) fn subtitle_status(self) -> RecoveryStatus {
        if self.affordance() == RecoveryAffordance::Checking {
            RecoveryStatus::Unknown
        } else {
            self.recovery
        }
    }
}

pub(crate) fn device_verified(client: &Client) -> bool {
    client.encryption().verification_state().get() == VerificationState::Verified
}

pub(crate) async fn status(client: &Client) -> EncryptionStatus {
    let encryption = client.encryption();
    let recovery = encryption.recovery().state().into();
    // The server backup matters only for a `Disabled` recovery (create vs reset), so skip the
    // round trip otherwise.
    let backup = if matches!(recovery, RecoveryStatus::Disabled) {
        backup_block(client).await
    } else {
        BackupBlock::Clear
    };
    EncryptionStatus {
        session_verified: encryption.verification_state().get() == VerificationState::Verified,
        recovery,
        backup,
    }
}

const RECHECK_AFTER: std::time::Duration = std::time::Duration::from_secs(5);

// Whether the server holds a key backup this device can't open. Only that blocks a new recovery
// key. With backup on here, `Recovery::enable` keeps the backup. A failed check is asked once
// more after `RECHECK_AFTER`.
async fn backup_block(client: &Client) -> BackupBlock {
    asked_twice(RECHECK_AFTER, || check_backup_block(client)).await
}

async fn check_backup_block(client: &Client) -> BackupBlock {
    let backups = client.encryption().backups();
    let enabled_here = backups.are_enabled().await;
    let on_server = if enabled_here {
        Ok(true)
    } else {
        backups.exists_on_server().await.map_err(|error| {
            tracing::warn!(%error, "failed to check for server key backup");
        })
    };
    backup_block_of(enabled_here, on_server)
}

// Runs `check`, and once more after `wait` if the answer is `Unknown`.
async fn asked_twice<F, Fut>(wait: std::time::Duration, mut check: F) -> BackupBlock
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = BackupBlock>,
{
    match check().await {
        BackupBlock::Unknown => {
            tokio::time::sleep(wait).await;
            check().await
        }
        answer => answer,
    }
}

fn backup_block_of(enabled_here: bool, on_server: Result<bool, ()>) -> BackupBlock {
    match (enabled_here, on_server) {
        (true, _) | (false, Ok(false)) => BackupBlock::Clear,
        (false, Ok(true)) => BackupBlock::Blocks,
        (false, Err(())) => BackupBlock::Unknown,
    }
}

// A failed check blocks too. Breve never offers to overwrite a backup it couldn't see.
#[cfg(test)]
fn blocks_new_key(enabled_here: bool, on_server: Result<bool, ()>) -> bool {
    backup_block_of(enabled_here, on_server) != BackupBlock::Clear
}

/// Creates cross-signing, backup and secret storage and returns the recovery key (never
/// logged).
pub(crate) async fn enable_recovery(client: &Client) -> Result<String, EncryptionError> {
    client
        .encryption()
        .recovery()
        .enable()
        .await
        .map_err(EncryptionError::recovery)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReplaceStep {
    /// Backup is on here, and turning recovery off removes it and its secrets.
    DisableRecovery,
    DeleteServerBackup,
    Nothing,
}

// Picks the step to take before creating a new backup. `enable` refuses while a server
// backup exists.
fn replace_step(backups_enabled: bool, exists_on_server: bool) -> ReplaceStep {
    if backups_enabled {
        ReplaceStep::DisableRecovery
    } else if exists_on_server {
        ReplaceStep::DeleteServerBackup
    } else {
        ReplaceStep::Nothing
    }
}

/// Replaces the account's backup and returns the new recovery key. Keys only in the old
/// backup are lost, so the caller asks first.
pub(crate) async fn replace_recovery(client: &Client) -> Result<String, EncryptionError> {
    let encryption = client.encryption();
    let backups = encryption.backups();
    let enabled = backups.are_enabled().await;
    let exists = enabled || backup_block(client).await != BackupBlock::Clear;
    match replace_step(enabled, exists) {
        ReplaceStep::DisableRecovery => encryption
            .recovery()
            .disable()
            .await
            .map_err(EncryptionError::recovery)?,
        ReplaceStep::DeleteServerBackup => backups
            .disable_and_delete()
            .await
            .map_err(EncryptionError::new)?,
        ReplaceStep::Nothing => {}
    }
    enable_recovery(client).await
}

/// The old key stops working, and the backup stays.
pub(crate) async fn change_recovery_key(client: &Client) -> Result<String, EncryptionError> {
    client
        .encryption()
        .recovery()
        .reset_key()
        .await
        .map_err(EncryptionError::recovery)
}

pub(crate) async fn disable_recovery(client: &Client) -> Result<(), EncryptionError> {
    client
        .encryption()
        .recovery()
        .disable()
        .await
        .map_err(EncryptionError::recovery)
}

/// Sends the recovery action now and on each change. After login the state is `Unknown` until
/// sync settles, and the banner follows this stream. With `Disabled` it asks the server for a
/// backup, to tell `Create` from `Reset`.
pub(crate) fn watch_recovery(client: &Client) -> mpsc::UnboundedReceiver<RecoveryAffordance> {
    let (tx, rx) = mpsc::unbounded_channel();
    let client = client.clone();
    crate::support::runtime::spawn_detached(async move {
        let mut stream = client.encryption().recovery().state_stream();
        // The stream lives as long as the client. The loop ends with the receiver.
        while let Some(Some(state)) =
            crate::support::runtime::unless_closed(&tx, stream.next()).await
        {
            let status = RecoveryStatus::from(state);
            let backup = if matches!(status, RecoveryStatus::Disabled) {
                backup_block(&client).await
            } else {
                BackupBlock::Clear
            };
            if tx.send(recovery_affordance(status, backup)).is_err() {
                break;
            }
        }
    });
    rx
}

/// The encryption status now, and after each recovery or verification state change. Both
/// settle after the first sync, so a single snapshot would show `Checking`. A watch channel gives
/// a slow consumer only the newest status.
pub(crate) fn watch_status(
    client: &Client,
) -> tokio::sync::watch::Receiver<Option<EncryptionStatus>> {
    let (tx, rx) = tokio::sync::watch::channel(None);
    let client = client.clone();
    crate::support::runtime::spawn_detached(async move {
        let encryption = client.encryption();
        let mut changes = futures_util::stream::select(
            encryption.recovery().state_stream().map(|_| ()),
            encryption.verification_state().map(|_| ()),
        );
        loop {
            tx.send_replace(Some(status(&client).await));
            tokio::select! {
                () = tx.closed() => break,
                change = changes.next() => if change.is_none() { break },
            }
        }
    });
    rx
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SetupDone {
    Recovery,
    Verified,
}

/// Sends each [`SetupDone`] when it becomes true, and at once for one already true. No request.
pub(crate) fn watch_setup_done(client: &Client) -> mpsc::UnboundedReceiver<SetupDone> {
    let (tx, rx) = mpsc::unbounded_channel();
    let recovery = client.encryption().recovery();
    let recovery_tx = tx.clone();
    crate::support::runtime::spawn_detached(async move {
        let mut stream = recovery.state_stream();
        while let Some(Some(state)) =
            crate::support::runtime::unless_closed(&recovery_tx, stream.next()).await
        {
            if RecoveryStatus::from(state) == RecoveryStatus::Enabled {
                let _ = recovery_tx.send(SetupDone::Recovery);
                break;
            }
        }
    });
    let mut verification = client.encryption().verification_state();
    crate::support::runtime::spawn_detached(async move {
        let mut state = Some(verification.get());
        while let Some(now) = state {
            if now == VerificationState::Verified {
                let _ = tx.send(SetupDone::Verified);
                break;
            }
            state = crate::support::runtime::unless_closed(&tx, verification.next())
                .await
                .flatten();
        }
    });
    rx
}

/// Restores key backup and cross-signing from the recovery key. After login the first attempt
/// can fail with a correct key, which is why it retries with a short backoff. A wrong key fails
/// every attempt.
pub(crate) async fn recover(client: &Client, recovery_key: String) -> Result<(), EncryptionError> {
    let mut attempt = 0;
    loop {
        match client.encryption().recovery().recover(&recovery_key).await {
            Ok(()) => return Ok(()),
            Err(error) => {
                let error = EncryptionError::recovery(error);
                let Some(wait) = retry_after(error.kind, attempt) else {
                    return Err(error);
                };
                tracing::debug!(attempt, "recovery attempt failed; may be settling");
                tokio::time::sleep(wait).await;
                attempt += 1;
            }
        }
    }
}

// Wait before the next attempt, or `None` to stop. A wrong key or an account with no recovery
// won't settle, so the user sees the error at once.
fn retry_after(kind: EncryptionFailure, attempt: u32) -> Option<std::time::Duration> {
    const ATTEMPTS: u32 = 4;
    match kind {
        EncryptionFailure::WrongKey | EncryptionFailure::NoRecovery => None,
        _ if attempt + 1 >= ATTEMPTS => None,
        _ => Some(std::time::Duration::from_millis(700)),
    }
}

pub(crate) async fn export_keys(
    client: &Client,
    path: std::path::PathBuf,
    passphrase: String,
) -> Result<(), EncryptionError> {
    client
        .encryption()
        .export_room_keys(path, &passphrase, |_| true)
        .await
        .map_err(EncryptionError::new)
}

pub(crate) async fn import_keys(
    client: &Client,
    path: std::path::PathBuf,
    passphrase: String,
) -> Result<usize, EncryptionError> {
    let result = client
        .encryption()
        .import_room_keys(path, &passphrase)
        .await
        .map_err(EncryptionError::import)?;
    Ok(result.imported_count)
}

pub(crate) fn recovery_subtitle(status: RecoveryStatus) -> String {
    match status {
        RecoveryStatus::Enabled => gettextrs::gettext("This device can read encrypted history"),
        RecoveryStatus::Incomplete => {
            gettextrs::gettext("Enter your recovery key to restore encrypted history")
        }
        RecoveryStatus::Disabled => {
            gettextrs::gettext("Turn on recovery to keep access to your encrypted messages")
        }
        RecoveryStatus::Unknown => gettextrs::gettext("Checking encryption status…"),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn wrong_key_not_retried() {
        use super::{retry_after, EncryptionFailure};
        let wait = Some(std::time::Duration::from_millis(700));
        assert_eq!(retry_after(EncryptionFailure::WrongKey, 0), None);
        assert_eq!(retry_after(EncryptionFailure::NoRecovery, 0), None);
        assert_eq!(retry_after(EncryptionFailure::Other, 0), wait);
        assert_eq!(retry_after(EncryptionFailure::Other, 2), wait);
        assert_eq!(retry_after(EncryptionFailure::Other, 3), None);
    }

    #[test]
    fn failure_reads_as_action() {
        use super::*;
        let missing =
            RecoveryError::SecretStorage(SecretStorageError::MissingKeyInfo { key_id: None });
        assert_eq!(recovery_failure(&missing), EncryptionFailure::NoRecovery);
        assert_eq!(
            recovery_failure(&RecoveryError::BackupExistsOnServer),
            EncryptionFailure::Other
        );
        let passphrase = RoomKeyImportError::Export(KeyExportError::InvalidMac);
        assert_eq!(
            import_failure(&passphrase),
            EncryptionFailure::WrongPassphrase
        );
        let file = RoomKeyImportError::Export(KeyExportError::InvalidHeaders);
        assert_eq!(import_failure(&file), EncryptionFailure::NotAKeyFile);
        let error = EncryptionError::import(file);
        assert!(!error.message().contains("headers"));
        assert!(error.to_string().contains("headers"));
    }

    #[test]
    fn refused_action_names_reason() {
        let refused = EncryptionError::new("[403 / M_FORBIDDEN] Invalid password");
        assert_eq!(
            refused.message(),
            crate::domain::error_text::reason("M_FORBIDDEN")
        );
    }

    #[test]
    fn secret_storage_failure_is_recovery() {
        use super::*;
        let missing = SecretStorageError::MissingKeyInfo { key_id: None };
        assert_eq!(
            secret_storage_failure(&missing),
            EncryptionFailure::NoRecovery
        );
        let through = DehydratedDeviceError::SecretStorage(SecretStorageError::MissingKeyInfo {
            key_id: None,
        });
        assert_eq!(
            EncryptionError::dehydrated(through).message(),
            failure_message(EncryptionFailure::NoRecovery)
        );
        assert_eq!(
            EncryptionError::dehydrated(DehydratedDeviceError::NotLoggedIn).message(),
            failure_message(EncryptionFailure::Other)
        );
    }

    #[test]
    fn every_kind_has_sentence() {
        use super::{failure_message, EncryptionFailure::*};
        let all = [WrongKey, NoRecovery, WrongPassphrase, NotAKeyFile, Other].map(failure_message);
        for (i, a) in all.iter().enumerate() {
            assert!(all[i + 1..].iter().all(|b| a != b));
        }
    }

    #[matrix_sdk_test::async_test]
    async fn test_no_backup_unsafe_sign_out() {
        use crate::domain::sign_out::{risk, Risk};
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let facts = super::sign_out_facts(&client).await;
        assert!(!facts.backup_on);
        assert!(!facts.keys_uploaded, "no backup, no key");
        assert_ne!(risk(facts), Risk::Safe);
    }

    #[test]
    fn device_backup_never_blocks_setup() {
        assert!(!super::blocks_new_key(true, Ok(true)));
        assert_eq!(
            super::recovery_affordance(
                super::RecoveryStatus::Disabled,
                super::backup_block_of(true, Ok(true))
            ),
            super::RecoveryAffordance::Create
        );
    }

    #[test]
    fn unopenable_backup_blocks_setup() {
        assert!(super::blocks_new_key(false, Ok(true)));
        assert!(!super::blocks_new_key(false, Ok(false)));
    }

    #[test]
    fn failed_check_blocks_new_key() {
        assert!(super::blocks_new_key(false, Err(())));
    }

    #[test]
    fn failed_backup_check_is_unknown() {
        use super::{backup_block_of, BackupBlock};
        assert_eq!(backup_block_of(false, Err(())), BackupBlock::Unknown);
        assert_eq!(backup_block_of(false, Ok(true)), BackupBlock::Blocks);
        assert_eq!(backup_block_of(false, Ok(false)), BackupBlock::Clear);
        assert_eq!(backup_block_of(true, Err(())), BackupBlock::Clear);
    }

    #[test]
    fn backup_check_says_checking() {
        let status = |backup| EncryptionStatus {
            session_verified: true,
            recovery: RecoveryStatus::Disabled,
            backup,
        };
        assert_eq!(
            status(BackupBlock::Unknown).subtitle_status(),
            RecoveryStatus::Unknown
        );
        assert_eq!(
            status(BackupBlock::Clear).subtitle_status(),
            RecoveryStatus::Disabled
        );
        assert_eq!(
            status(BackupBlock::Blocks).subtitle_status(),
            RecoveryStatus::Disabled
        );
    }

    // A failed check offers neither Replace nor Reset. Both delete the backup.
    #[test]
    fn backup_state_selects_recovery_action() {
        use super::{recovery_affordance, BackupBlock, RecoveryAffordance, RecoveryStatus};
        assert_eq!(
            recovery_affordance(RecoveryStatus::Disabled, BackupBlock::Unknown),
            RecoveryAffordance::Checking
        );
        assert_eq!(
            recovery_affordance(RecoveryStatus::Disabled, BackupBlock::Blocks),
            RecoveryAffordance::Reset
        );
        assert_eq!(
            recovery_affordance(RecoveryStatus::Disabled, BackupBlock::Clear),
            RecoveryAffordance::Create
        );
    }

    fn answers(
        list: &[super::BackupBlock],
    ) -> (
        std::rc::Rc<std::cell::Cell<usize>>,
        impl FnMut() -> std::future::Ready<super::BackupBlock>,
    ) {
        let calls = std::rc::Rc::new(std::cell::Cell::new(0));
        let list = list.to_vec();
        let seen = calls.clone();
        let check = move || {
            let at = seen.get();
            seen.set(at + 1);
            std::future::ready(list[at.min(list.len() - 1)])
        };
        (calls, check)
    }

    #[tokio::test]
    async fn failed_check_asked_twice() {
        use super::{
            asked_twice,
            BackupBlock::{Blocks, Clear, Unknown},
        };
        let wait = std::time::Duration::from_millis(1);
        let (calls, check) = answers(&[Unknown, Blocks]);
        assert_eq!(asked_twice(wait, check).await, Blocks);
        assert_eq!(calls.get(), 2);
        let (calls, check) = answers(&[Clear]);
        assert_eq!(asked_twice(wait, check).await, Clear);
        assert_eq!(calls.get(), 1, "no second check");
    }

    #[tokio::test]
    async fn two_failed_checks_stop_retry() {
        use super::{asked_twice, BackupBlock::Unknown};
        let (calls, check) = answers(&[Unknown]);
        let wait = std::time::Duration::from_millis(1);
        assert_eq!(asked_twice(wait, check).await, Unknown);
        assert_eq!(calls.get(), 2, "one retry only");
    }

    #[test]
    fn replacement_removes_old_backup_first() {
        use super::{replace_step, ReplaceStep};
        assert_eq!(replace_step(true, true), ReplaceStep::DisableRecovery);
        assert_eq!(replace_step(false, true), ReplaceStep::DeleteServerBackup);
        assert_eq!(replace_step(false, false), ReplaceStep::Nothing);
    }

    use super::*;

    #[test]
    fn recovery_status_from_sdk() {
        assert_eq!(
            RecoveryStatus::from(RecoveryState::Enabled),
            RecoveryStatus::Enabled
        );
        assert_eq!(
            RecoveryStatus::from(RecoveryState::Disabled),
            RecoveryStatus::Disabled
        );
        assert_eq!(
            RecoveryStatus::from(RecoveryState::Incomplete),
            RecoveryStatus::Incomplete
        );
        assert_eq!(
            RecoveryStatus::from(RecoveryState::Unknown),
            RecoveryStatus::Unknown
        );
    }

    #[test]
    fn recovery_subtitle_nonempty_every_status() {
        for status in [
            RecoveryStatus::Enabled,
            RecoveryStatus::Disabled,
            RecoveryStatus::Incomplete,
            RecoveryStatus::Unknown,
        ] {
            assert!(!recovery_subtitle(status).is_empty());
        }
        assert!(recovery_subtitle(RecoveryStatus::Incomplete)
            .to_lowercase()
            .contains("recovery key"));
        assert!(recovery_subtitle(RecoveryStatus::Disabled)
            .to_lowercase()
            .contains("turn on recovery"));
    }

    #[test]
    fn affordance_picks_create_reset_unlock() {
        assert_eq!(
            recovery_affordance(RecoveryStatus::Enabled, BackupBlock::Clear),
            RecoveryAffordance::None
        );
        assert_eq!(
            recovery_affordance(RecoveryStatus::Incomplete, BackupBlock::Clear),
            RecoveryAffordance::Unlock
        );
        assert_eq!(
            recovery_affordance(RecoveryStatus::Incomplete, BackupBlock::Blocks),
            RecoveryAffordance::Unlock
        );
        assert_eq!(
            recovery_affordance(RecoveryStatus::Disabled, BackupBlock::Clear),
            RecoveryAffordance::Create
        );
        assert_eq!(
            recovery_affordance(RecoveryStatus::Disabled, BackupBlock::Blocks),
            RecoveryAffordance::Reset
        );
        assert_eq!(
            recovery_affordance(RecoveryStatus::Unknown, BackupBlock::Clear),
            RecoveryAffordance::Checking
        );
    }

    #[test]
    fn recovery_banner_hidden_unless_actionable() {
        assert!(recovery_banner_copy(RecoveryAffordance::None).is_none());
        assert!(recovery_banner_copy(RecoveryAffordance::Checking).is_none());
        for affordance in [
            RecoveryAffordance::Unlock,
            RecoveryAffordance::Create,
            RecoveryAffordance::Reset,
        ] {
            let (title, button) = recovery_banner_copy(affordance).expect("actionable");
            assert!(!title.is_empty() && !button.is_empty());
        }
        // Unlock says "unlock". A fresh setup avoids the word. It misleads a user who has no
        // key yet.
        let (unlock_title, unlock_btn) = recovery_banner_copy(RecoveryAffordance::Unlock).unwrap();
        assert!(format!("{unlock_title}{unlock_btn}")
            .to_lowercase()
            .contains("unlock"));
        let (create_title, create_btn) = recovery_banner_copy(RecoveryAffordance::Create).unwrap();
        assert!(!format!("{create_title}{create_btn}")
            .to_lowercase()
            .contains("unlock"));
    }
}
