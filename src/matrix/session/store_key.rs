//! Key of the SQLite stores. The random passphrase is also unpadded base64 of 36 bytes, which
//! lets the SDK skip PBKDF2 (`high_entropy_passphrase`).

use std::path::Path;

use matrix_sdk::SqliteStoreConfig;
use matrix_sdk_base::crypto::vodozemac::{base64_decode, base64_encode};
use matrix_sdk_sqlite::Base64Variant;

// Present in the state store directory once every store opened with the key. Until then a store
// that fails with the key falls back to the passphrase, and nothing is deleted. The SDK re-wraps an
// older store's cipher on first open. An older Breve can't open a converted store.
pub(super) const MARKER: &str = "breve-store-key";
/// A store without it has lost its device keys.
pub(super) const CRYPTO_DB: &str = "matrix-sdk-crypto.sqlite3";
const MIN_KEY_BYTES: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum KeyPlan {
    Passphrase,
    /// New or marked store: key only, no fallback.
    Key,
    /// Older store: try the key, fall back to the passphrase.
    Convert,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Opened { mark: bool },
    RetryWithPassphrase,
    Fail,
}

/// `Some` if `passphrase` is canonical unpadded base64 of at least [`MIN_KEY_BYTES`]. The SDK
/// re-encodes the bytes to read an older store, so a passphrase that doesn't round-trip is not a
/// key.
pub(super) fn key_bytes(passphrase: &str) -> Option<Vec<u8>> {
    let bytes = base64_decode(passphrase).ok()?;
    (bytes.len() >= MIN_KEY_BYTES && base64_encode(&bytes) == passphrase).then_some(bytes)
}

/// `exists` means a state or crypto database is there, `marked` that the marker is.
pub(super) fn plan(passphrase: &str, exists: bool, marked: bool) -> KeyPlan {
    if key_bytes(passphrase).is_none() {
        KeyPlan::Passphrase
    } else if marked || !exists {
        KeyPlan::Key
    } else {
        KeyPlan::Convert
    }
}

/// `store_failed` is true when the error came from the store, not the network or homeserver.
pub(super) fn after_open(plan: KeyPlan, opened: bool, store_failed: bool) -> Step {
    match (plan, opened) {
        (KeyPlan::Passphrase, true) => Step::Opened { mark: false },
        (_, true) => Step::Opened { mark: true },
        (KeyPlan::Convert, false) if store_failed => Step::RetryWithPassphrase,
        (_, false) => Step::Fail,
    }
}

pub(super) fn plan_at(db_path: &Path, passphrase: &str) -> KeyPlan {
    let exists = [matrix_sdk::STATE_STORE_DATABASE_NAME, CRYPTO_DB]
        .iter()
        .any(|name| db_path.join(name).exists());
    plan(passphrase, exists, db_path.join(MARKER).exists())
}

pub(super) fn with_secret(
    config: SqliteStoreConfig,
    passphrase: &str,
    plan: KeyPlan,
) -> SqliteStoreConfig {
    match (plan, key_bytes(passphrase)) {
        (KeyPlan::Key | KeyPlan::Convert, Some(key)) => {
            config.high_entropy_passphrase(Some(&key), Base64Variant::Unpadded)
        }
        _ => config.passphrase(Some(passphrase)),
    }
}

/// A failed write only costs one more conversion check at the next start.
pub(super) fn mark(db_path: &Path) {
    if let Err(error) = crate::support::paths::write_private(&db_path.join(MARKER), b"key\n") {
        tracing::warn!(%error, "failed to mark store as opened with its key");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::store::{StateStoreDataKey, StateStoreDataValue};
    use matrix_sdk::{SqliteStateStore, StateStore};
    use matrix_sdk_test::async_test;

    fn passphrase() -> String {
        super::super::random_passphrase()
    }

    #[test]
    fn random_passphrase_is_36_bytes() {
        for _ in 0..64 {
            let pass = passphrase();
            let key = key_bytes(&pass).expect("a key");
            assert_eq!(key.len(), 36);
            assert_eq!(base64_encode(&key), pass, "round trip matches");
        }
    }

    #[test]
    fn odd_passphrase_gives_no_key() {
        assert_eq!(key_bytes("secret"), None, "not whole bytes");
        assert_eq!(key_bytes("passphrase"), None);
        assert_eq!(key_bytes(""), None);
        assert_eq!(key_bytes("AAAAAAAA"), None, "6 bytes too short");
        assert_eq!(key_bytes(&"A=".repeat(24)), None);
        // 47 characters leave 2 spare bits, and non-zero spare bits don't round-trip.
        assert_eq!(key_bytes(&format!("{}B", "A".repeat(46))), None);
    }

    #[test]
    fn each_state_has_its_plan() {
        let pass = passphrase();
        assert_eq!(plan(&pass, false, false), KeyPlan::Key, "a fresh install");
        assert_eq!(plan(&pass, true, false), KeyPlan::Convert, "an older store");
        assert_eq!(plan(&pass, true, true), KeyPlan::Key, "a converted store");
        assert_eq!(plan(&pass, false, true), KeyPlan::Key);
        assert_eq!(plan("secret", true, false), KeyPlan::Passphrase);
        assert_eq!(plan("secret", false, false), KeyPlan::Passphrase);
    }

    #[test]
    fn failed_conversion_retries_with_passphrase() {
        use KeyPlan::{Convert, Key, Passphrase};
        assert_eq!(after_open(Key, true, false), Step::Opened { mark: true });
        assert_eq!(
            after_open(Convert, true, false),
            Step::Opened { mark: true }
        );
        assert_eq!(
            after_open(Passphrase, true, false),
            Step::Opened { mark: false }
        );
        assert_eq!(after_open(Convert, false, true), Step::RetryWithPassphrase);
        assert_eq!(after_open(Convert, false, false), Step::Fail);
        assert_eq!(after_open(Key, false, true), Step::Fail);
        assert_eq!(after_open(Passphrase, false, true), Step::Fail);
    }

    #[test]
    fn plan_reads_files_of_store() {
        let dir = tempfile::tempdir().unwrap();
        let pass = passphrase();
        assert_eq!(plan_at(dir.path(), &pass), KeyPlan::Key);
        std::fs::write(dir.path().join("matrix-sdk-crypto.sqlite3"), b"").unwrap();
        assert_eq!(plan_at(dir.path(), &pass), KeyPlan::Convert);
        mark(dir.path());
        assert_eq!(plan_at(dir.path(), &pass), KeyPlan::Key);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join(MARKER))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn missing_directory_marks_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("gone");
        mark(&gone);
        assert!(!gone.join(MARKER).exists());
    }

    async fn sync_token(config: &SqliteStoreConfig) -> Option<String> {
        let store = SqliteStateStore::open_with_config(config).await.ok()?;
        match store.get_kv_data(StateStoreDataKey::SyncToken).await.ok()? {
            Some(StateStoreDataValue::SyncToken(token)) => Some(token),
            _ => None,
        }
    }

    #[async_test]
    async fn test_older_store_converts_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let pass = passphrase();
        let old = SqliteStoreConfig::new(dir.path()).passphrase(Some(&pass));
        let store = SqliteStateStore::open_with_config(&old).await.unwrap();
        store
            .set_kv_data(
                StateStoreDataKey::SyncToken,
                StateStoreDataValue::SyncToken("kept".to_owned()),
            )
            .await
            .unwrap();
        drop(store);

        let plan = plan_at(dir.path(), &pass);
        assert_eq!(plan, KeyPlan::Convert);
        let new = with_secret(SqliteStoreConfig::new(dir.path()), &pass, plan);
        assert_eq!(sync_token(&new).await.as_deref(), Some("kept"));
        let key = key_bytes(&pass).unwrap();
        let plain_key = SqliteStoreConfig::new(dir.path()).key(Some(&key));
        assert_eq!(sync_token(&plain_key).await.as_deref(), Some("kept"));
        assert_eq!(sync_token(&old).await, None, "not downgrade-safe");
    }

    #[async_test]
    async fn test_failed_conversion_leaves_store_readable() {
        let dir = tempfile::tempdir().unwrap();
        let pass = passphrase();
        let old = SqliteStoreConfig::new(dir.path()).passphrase(Some(&pass));
        let store = SqliteStateStore::open_with_config(&old).await.unwrap();
        store
            .set_kv_data(
                StateStoreDataKey::SyncToken,
                StateStoreDataValue::SyncToken("kept".to_owned()),
            )
            .await
            .unwrap();
        drop(store);

        let wrong = with_secret(
            SqliteStoreConfig::new(dir.path()),
            &passphrase(),
            KeyPlan::Convert,
        );
        assert!(SqliteStateStore::open_with_config(&wrong).await.is_err());
        assert_eq!(
            after_open(KeyPlan::Convert, false, true),
            Step::RetryWithPassphrase
        );
        let retry = with_secret(
            SqliteStoreConfig::new(dir.path()),
            &pass,
            KeyPlan::Passphrase,
        );
        assert_eq!(sync_token(&retry).await.as_deref(), Some("kept"));
    }

    #[async_test]
    async fn test_fresh_store_uses_key() {
        let dir = tempfile::tempdir().unwrap();
        let pass = passphrase();
        let new = with_secret(SqliteStoreConfig::new(dir.path()), &pass, KeyPlan::Key);
        let store = SqliteStateStore::open_with_config(&new).await.unwrap();
        drop(store);
        let key = key_bytes(&pass).unwrap();
        let plain_key = SqliteStoreConfig::new(dir.path()).key(Some(&key));
        assert!(SqliteStateStore::open_with_config(&plain_key).await.is_ok());
    }
}
