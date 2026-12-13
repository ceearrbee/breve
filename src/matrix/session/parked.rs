//! Parks a refused session: its keyring item holds the only copy of the stores' passphrase, and a
//! lagging homeserver can refuse a valid token. Signing in again reopens the stores.

use super::{SessionError, StoredSession};
#[cfg(windows)]
use crate::support::windows_keyring as oo7;

// A different `type` keeps the item out of keyring searches for the live session.
const PARKED_TYPE: &str = "matrix-session-rejected";

pub(super) fn parked_attributes() -> std::collections::HashMap<&'static str, &'static str> {
    std::collections::HashMap::from([
        ("application", crate::config::APP_ID),
        ("type", PARKED_TYPE),
    ])
}

// `live` (checked before copy and delete) says the refused session still runs. A sign-out
// removes the item and a new sign-in puts its own there.
async fn park_in(
    keyring: &oo7::Keyring,
    tag: Option<&str>,
    live: impl Fn() -> bool,
) -> Result<(), SessionError> {
    use crate::profile::keyring::{delete_for, search_for, store_for};
    let found = search_for(keyring, super::keyring_attributes(), tag).await?;
    let Some(item) = found.first() else {
        return Ok(());
    };
    let label = item.label().await?;
    let secret = item.secret().await?;
    if !live() {
        return Ok(());
    }
    // Copy first, then delete, so a stop between them keeps both.
    store_for(keyring, &label, parked_attributes(), secret, tag).await?;
    if !live() {
        return discard_in(keyring, tag).await;
    }
    delete_for(keyring, super::keyring_attributes(), tag).await?;
    Ok(())
}

pub(super) async fn parked_in(
    keyring: &oo7::Keyring,
    tag: Option<&str>,
) -> Result<Option<StoredSession>, SessionError> {
    let items = crate::profile::keyring::search_for(keyring, parked_attributes(), tag).await?;
    let Some(item) = items.first() else {
        return Ok(None);
    };
    Ok(Some(serde_json::from_slice(&item.secret().await?)?))
}

async fn discard_in(keyring: &oo7::Keyring, tag: Option<&str>) -> Result<(), SessionError> {
    crate::profile::keyring::delete_for(keyring, parked_attributes(), tag).await?;
    Ok(())
}

pub(super) fn own_tag() -> Option<&'static str> {
    crate::profile::keyring::tag_of(
        crate::profile::current(),
        crate::profile::keyring::Scope::Own,
    )
}

pub(super) async fn park(live: impl Fn() -> bool) -> Result<(), SessionError> {
    park_in(&crate::profile::keyring::open().await?, own_tag(), live).await
}

/// The parked session, if its stores are still in this home.
pub(super) async fn read() -> Result<Option<StoredSession>, SessionError> {
    let stored = parked_in(&crate::profile::keyring::open().await?, own_tag()).await?;
    Ok(stored.and_then(|stored| usable(stored, &super::session_dir())))
}

pub(super) async fn discard() -> Result<(), SessionError> {
    {
        discard_in(&crate::profile::keyring::open().await?, own_tag()).await
    }
}

/// A path that is gone would open as an empty crypto store under the old device.
pub(super) fn usable(
    stored: StoredSession,
    session_dir: &std::path::Path,
) -> Option<StoredSession> {
    (!super::is_own_store_gone(std::path::Path::new(&stored.db_path), session_dir))
        .then_some(stored)
}

#[cfg(test)]
mod tests {
    use matrix_sdk::authentication::matrix::MatrixSession;
    use matrix_sdk::authentication::SessionTokens;
    use matrix_sdk::SessionMeta;

    use super::super::StoredAuth;
    use super::*;
    use crate::profile::keyring::{search_for, store_for};

    fn stored(db_path: &str) -> StoredSession {
        StoredSession {
            homeserver: "https://example.org".to_owned(),
            db_path: db_path.to_owned(),
            cache_path: None,
            passphrase: "secret".to_owned(),
            auth: StoredAuth::Matrix(MatrixSession {
                meta: SessionMeta {
                    user_id: matrix_sdk::ruma::owned_user_id!("@alice:example.org"),
                    device_id: matrix_sdk::ruma::owned_device_id!("ANADEVICE"),
                },
                tokens: SessionTokens {
                    access_token: "1234".to_owned(),
                    refresh_token: None,
                },
            }),
        }
    }

    async fn keyring_with(tags: &[Option<&str>]) -> oo7::Keyring {
        let file = oo7::file::Keyring::temporary(oo7::Secret::text("test"))
            .await
            .expect("a keyring");
        let keyring = oo7::Keyring::File(std::sync::Arc::new(file));
        for tag in tags {
            let secret = serde_json::to_vec(&stored("/nowhere/store")).expect("json");
            store_for(
                &keyring,
                "Breve",
                super::super::keyring_attributes(),
                secret,
                *tag,
            )
            .await
            .expect("stored");
        }
        keyring
    }

    async fn live(keyring: &oo7::Keyring, tag: Option<&str>) -> usize {
        search_for(keyring, super::super::keyring_attributes(), tag)
            .await
            .expect("a search")
            .len()
    }

    #[matrix_sdk_test::async_test]
    async fn test_refused_session_parked_retains_passphrase() {
        let keyring = keyring_with(&[None]).await;
        park_in(&keyring, None, || true).await.expect("parked");
        assert_eq!(live(&keyring, None).await, 0, "the live session stays");
        let parked = parked_in(&keyring, None)
            .await
            .expect("a read")
            .expect("parked");
        assert_eq!(parked.passphrase, "secret");
        park_in(&keyring, None, || true)
            .await
            .expect("parked again");
        assert!(parked_in(&keyring, None).await.expect("a read").is_some());
    }

    #[matrix_sdk_test::async_test]
    async fn test_park_spares_other_profile() {
        let keyring = keyring_with(&[None, Some("work")]).await;
        park_in(&keyring, Some("work"), || true)
            .await
            .expect("parked");
        assert_eq!(live(&keyring, None).await, 1);
        assert!(parked_in(&keyring, None).await.expect("a read").is_none());
        assert!(parked_in(&keyring, Some("work"))
            .await
            .expect("a read")
            .is_some());
    }

    #[matrix_sdk_test::async_test]
    async fn test_ended_session_park_moves_nothing() {
        let keyring = keyring_with(&[None]).await;
        park_in(&keyring, None, || false).await.expect("no change");
        assert_eq!(live(&keyring, None).await, 1, "the live item stays");
        assert!(parked_in(&keyring, None).await.expect("a read").is_none());
    }

    #[matrix_sdk_test::async_test]
    async fn test_ending_session_saves_no_copy() {
        let keyring = keyring_with(&[None]).await;
        let checks = std::cell::Cell::new(0);
        park_in(&keyring, None, || {
            checks.set(checks.get() + 1);
            checks.get() < 2
        })
        .await
        .expect("undone");
        assert_eq!(checks.get(), 2, "copy and delete");
        assert_eq!(live(&keyring, None).await, 1, "the live item stays");
        assert!(parked_in(&keyring, None).await.expect("a read").is_none());
    }

    #[matrix_sdk_test::async_test]
    async fn test_new_sign_in_discards_parked() {
        let keyring = keyring_with(&[None]).await;
        park_in(&keyring, None, || true).await.expect("parked");
        discard_in(&keyring, None).await.expect("discarded");
        assert!(parked_in(&keyring, None).await.expect("a read").is_none());
    }

    #[test]
    fn parked_without_stores_not_offered() {
        let home = tempfile::tempdir().expect("a directory");
        let store = home.path().join("store");
        let at = store.to_string_lossy().into_owned();
        assert!(usable(stored(&at), home.path()).is_none(), "no store");
        std::fs::create_dir_all(&store).expect("a store");
        std::fs::write(store.join("matrix-sdk-state.sqlite3"), b"x").expect("a file");
        assert!(
            usable(stored(&at), home.path()).is_none(),
            "no crypto database"
        );
        std::fs::write(store.join("matrix-sdk-crypto.sqlite3"), b"x").expect("a file");
        assert!(usable(stored(&at), home.path()).is_some());
        assert!(usable(stored("/another/home/store"), home.path()).is_some());
    }
}
