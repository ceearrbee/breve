#[test]
fn earlier_store_only_is_old() {
    let keep = "store-00000000000000ab";
    assert!(super::is_old_store("store", keep));
    assert!(super::is_old_store("store-0000000000000001", keep));
    assert!(!super::is_old_store(keep, keep));
    assert!(!super::is_old_store("session.json", keep));
    assert!(!super::is_old_store("restore", keep));
}

#[test]
fn next_sign_in_ends_round() {
    let first = super::begin_round();
    assert!(super::still_round(first));
    let second = super::begin_round();
    assert!(!super::still_round(first), "the earlier removal stops");
    assert!(super::still_round(second));
}

#[test]
fn later_sign_in_stops_removal() {
    let dir = tempfile::tempdir().expect("a folder");
    let keep = "store-0000000000000002";
    for name in ["store", "store-0000000000000001", keep] {
        std::fs::create_dir(dir.path().join(name)).expect("a store");
    }
    let dirs = [dir.path().to_path_buf()];
    super::remove_old_stores(&dirs, keep, || false);
    assert!(dir.path().join("store").exists(), "new round stops");
    super::remove_old_stores(&dirs, keep, || true);
    assert!(!dir.path().join("store").exists());
    assert!(!dir.path().join("store-0000000000000001").exists());
    assert!(dir.path().join(keep).exists());
}

#[cfg(not(any(target_os = "macos", windows)))]
#[test]
fn lost_key_keeps_old_stores() {
    let data = crate::test_support::isolate_user_dirs();
    let both = [super::cache_dir(), super::session_dir()];
    assert_eq!(super::old_store_dirs(), both);
    let keyrings = data.path().join("keyrings");
    std::fs::create_dir_all(&keyrings).expect("a folder");
    std::fs::write(keyrings.join("default.unreadable"), b"").expect("a file");
    assert_eq!(super::old_store_dirs(), both[..1]);
}

use super::{key_recipients, save_or_revoke, SessionError};
use matrix_sdk_base::crypto::CollectStrategy;

#[test]
fn switch_picks_room_key_receiver() {
    assert_eq!(key_recipients(false), CollectStrategy::AllDevices);
    assert_eq!(key_recipients(true), CollectStrategy::OnlyTrustedDevices);
}

#[test]
fn threading_on_subscriptions_off() {
    assert!(matches!(
        super::THREADING,
        matrix_sdk::ThreadingSupport::Enabled {
            with_subscriptions: false
        }
    ));
}

#[test]
fn failed_save_revokes_new_device() {
    let revoked = std::cell::Cell::new(false);
    let result = run(save_or_revoke(
        async { Err(SessionError::NoSession) },
        async { revoked.set(true) },
    ));
    assert!(matches!(result, Err(SessionError::NoSession)));
    assert!(revoked.get(), "device revoked");
}

#[test]
fn saved_session_is_not_revoked() {
    let revoked = std::cell::Cell::new(false);
    let result = run(save_or_revoke(async { Ok(()) }, async {
        revoked.set(true);
    }));
    assert!(result.is_ok());
    assert!(!revoked.get(), "device not revoked");
}

fn run<T>(work: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("rt")
        .block_on(work)
}

#[matrix_sdk_test::async_test]
async fn test_revoke_asks_homeserver_logout() {
    let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server.mock_logout().ok().mock_once().mount().await;
    super::revoke_on_server(&client)
        .await
        .expect("the homeserver logs the device out");
}

#[matrix_sdk_test::async_test]
async fn test_other_account_logged_out() {
    let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server.mock_logout().ok().mock_once().mount().await;
    let stored = matrix_sdk::ruma::user_id!("@stored:localhost");
    let device = client.device_id().expect("a device").to_owned();
    assert!(!super::owns_store(&client, stored, &device).await);

    let owner = client.user_id().expect("signed in").to_owned();
    assert!(
        super::owns_store(&client, &owner, &device).await,
        "owner owns store"
    );
}

// The store holds the keys of the old device. The new token goes.
#[matrix_sdk_test::async_test]
async fn test_new_device_logged_out() {
    let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server.mock_logout().ok().mock_once().mount().await;
    let owner = client.user_id().expect("signed in").to_owned();
    let stored = matrix_sdk::ruma::device_id!("STOREDDEVICE");
    assert!(!super::owns_store(&client, &owner, stored).await);
}

// An unknown session is already gone, and any other refusal is a failure the user must hear.
#[matrix_sdk_test::async_test]
async fn test_unknown_token_revoke_no_failure() {
    let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server
        .mock_logout()
        .error_unknown_token(false)
        .mock_once()
        .mount()
        .await;
    assert!(super::revoke_on_server(&client).await.is_ok());

    let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server
        .mock_logout()
        .respond_with(
            wiremock::ResponseTemplate::new(403)
                .set_body_json(serde_json::json!({ "errcode": "M_FORBIDDEN", "error": "no" })),
        )
        .mount()
        .await;
    assert!(super::revoke_on_server(&client).await.is_err());
}

#[test]
fn only_http_url_skips_discovery() {
    assert!(super::is_web_url("https://matrix-client.matrix.org/"));
    assert!(super::is_web_url("http://localhost:8008"));
    assert!(!super::is_web_url("matrix.org"));
    assert!(!super::is_web_url("localhost:8008"));
    assert!(!super::is_web_url("file:///tmp/store"));
}

#[test]
fn login_asks_before_replacing_saved() {
    use super::{blocks_new_login, SessionError};
    type Read = Result<Option<()>, SessionError>;
    let saved = || -> Read { Ok(Some(())) };
    let none = || -> Read { Ok(None) };
    let unknown = || -> Read { Err(SessionError::Io(std::io::Error::other("locked"))) };
    assert!(blocks_new_login(&saved(), &none(), false));
    assert!(blocks_new_login(&unknown(), &none(), false));
    assert!(!blocks_new_login(&none(), &none(), false));
    assert!(!blocks_new_login(&saved(), &saved(), true));
    assert!(!blocks_new_login(&unknown(), &unknown(), true));
}

// No Secret Service means no session to replace, so sign-in reports the keyring missing.
#[test]
fn missing_keyring_fails_sign_in() {
    use super::{FailureKind, SessionError};
    type Read = Result<Option<()>, SessionError>;
    let absent = || -> Read {
        let unknown = zbus::fdo::Error::ServiceUnknown("org.freedesktop.secrets".into());
        Err(SessionError::Keyring(oo7::Error::DBus(
            oo7::dbus::Error::ZBus(unknown.into()),
        )))
    };
    let locked = || -> Read { Err(SessionError::Io(std::io::Error::other("locked"))) };
    let refused = super::keyring_present(absent()).map(|_| ()).unwrap_err();
    assert_eq!(refused.kind(), FailureKind::NoKeyring);
    assert!(matches!(super::keyring_present(locked()), Ok(Err(_))));
    assert!(matches!(
        super::keyring_present(Ok(Some(()))),
        Ok(Ok(Some(())))
    ));
    assert!(matches!(
        super::keyring_present::<()>(Ok(None)),
        Ok(Ok(None))
    ));
}

#[test]
fn login_asks_before_replacing_parked() {
    use super::{blocks_new_login, SessionError};
    type Read = Result<Option<()>, SessionError>;
    let none = || -> Read { Ok(None) };
    let parked = || -> Read { Ok(Some(())) };
    let unknown = || -> Read { Err(SessionError::Io(std::io::Error::other("locked"))) };
    assert!(blocks_new_login(&none(), &parked(), false));
    assert!(blocks_new_login(&none(), &unknown(), false));
    assert!(!blocks_new_login(&none(), &parked(), true));
}

#[test]
fn store_config_caps_hides_keys() {
    use super::store_key::KeyPlan;
    let config = format!(
        "{:?}",
        super::store_config("/tmp/store", "secret", KeyPlan::Passphrase)
    );
    assert!(config.contains("max_size: 3,"), "{config}");
    assert!(!config.contains("secret"), "passphrase hidden in Debug");
    let passphrase = super::random_passphrase();
    let config = format!(
        "{:?}",
        super::store_config("/tmp/store", &passphrase, KeyPlan::Key)
    );
    assert!(config.contains("max_size: 3,"), "{config}");
    assert!(!config.contains(&passphrase), "key hidden in Debug");
}

#[test]
fn old_stores_convert_first_start() {
    use matrix_sdk::{SqliteCryptoStore, SqliteStateStore, SqliteStoreConfig};
    crate::test_support::on_app_runtime(async {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("store");
        let cache = dir.path().join("cache");
        let passphrase = super::random_passphrase();
        let homeserver = "http://localhost:1";
        let old = SqliteStoreConfig::new(&db).passphrase(Some(&passphrase));
        let client = matrix_sdk::Client::builder()
            .homeserver_url(homeserver)
            .sqlite_store_with_config_and_cache_path(old.clone(), Some(&cache))
            .build()
            .await
            .unwrap();
        drop(client);
        assert!(!db.join(super::store_key::MARKER).exists());

        let client = super::build_client(
            super::Homeserver::Known(homeserver),
            db.to_str().unwrap(),
            &cache,
            &passphrase,
            false,
        )
        .await
        .unwrap();
        drop(client);
        assert!(db.join(super::store_key::MARKER).exists());

        let key = super::store_key::key_bytes(&passphrase).unwrap();
        let by_key = SqliteStoreConfig::new(&db).key(Some(&key));
        assert!(SqliteStateStore::open_with_config(&by_key).await.is_ok());
        assert!(SqliteCryptoStore::open_with_config(&by_key).await.is_ok());
        assert!(
            SqliteStateStore::open_with_config(&old).await.is_err(),
            "old config rejected"
        );
        super::build_client(
            super::Homeserver::Known(homeserver),
            db.to_str().unwrap(),
            &cache,
            &passphrase,
            false,
        )
        .await
        .unwrap();
    });
}

#[test]
fn stores_take_no_disk_lease() {
    use matrix_sdk::cross_process_lock::CrossProcessLockConfig;
    crate::test_support::on_app_runtime(async {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("store");
        let client = super::build_client(
            super::Homeserver::Known("http://localhost:1"),
            db.to_str().unwrap(),
            &dir.path().join("cache"),
            &super::random_passphrase(),
            false,
        )
        .await
        .unwrap();
        assert!(matches!(
            client.cross_process_lock_config(),
            CrossProcessLockConfig::SingleProcess
        ));
    });
}

fn stored_at(homeserver: &str, dir: &std::path::Path) -> super::StoredSession {
    let session = serde_json::from_value(serde_json::json!({
        "access_token": "secret-token",
        "user_id": "@alice:example.org",
        "device_id": "DEVICE",
    }))
    .expect("MatrixSession fixture deserializes");
    super::StoredSession {
        homeserver: homeserver.to_owned(),
        db_path: dir.join("store").to_string_lossy().into_owned(),
        cache_path: Some(dir.join("cache").to_string_lossy().into_owned()),
        passphrase: "pp".to_owned(),
        auth: super::StoredAuth::Matrix(session),
    }
}

async fn homeserver_that_answers() -> wiremock::MockServer {
    let server = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path("/_matrix/client/versions"))
        .respond_with(
            wiremock::ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({ "versions": ["v1.11"] })),
        )
        .mount(&server)
        .await;
    server
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sign_in_follows_moved_url() {
    let server = homeserver_that_answers().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let stored = stored_at("http://127.0.0.1:9/", dir.path());
    let client = super::open_for_sign_in(&server.uri(), &stored)
        .await
        .expect("the stores open");
    assert_eq!(
        client.homeserver().as_str().trim_end_matches('/'),
        server.uri()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_discovery_uses_stored_url() {
    let server = homeserver_that_answers().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let stored = stored_at(&server.uri(), dir.path());
    let client = super::open_for_sign_in("http://127.0.0.1:9", &stored)
        .await
        .expect("the stores open");
    assert_eq!(
        client.homeserver().as_str().trim_end_matches('/'),
        server.uri()
    );
}

// MAS drops only the request's loopback port, so a registered port pins the client to it.
#[test]
fn registered_redirect_has_no_port() {
    let spawned = url::Url::parse("http://127.0.0.1:41234/").expect("a URL");
    let raw = super::client_metadata(&spawned).expect("metadata");
    let json: serde_json::Value = serde_json::from_str(raw.json().get()).expect("JSON");
    assert_eq!(
        json["redirect_uris"],
        serde_json::json!(["http://127.0.0.1/"])
    );
}
