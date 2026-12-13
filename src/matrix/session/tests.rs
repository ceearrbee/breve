use super::{
    account_matches, browser_failure, has_refresh_token, host_of, keyring_attributes,
    random_passphrase, rotation_step, session_active, session_can_refresh, set_session_active,
    RotationStep, SessionError, SessionTokens, StoredAuth, StoredOAuth, StoredSession,
    KEYRING_ATTR_TYPE, PASSPHRASE_LEN,
};
use crate::config::APP_ID;

#[test]
fn store_without_crypto_db_gone() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let store = dir.path().join("store");
    assert!(super::stores_are_gone(&store), "missing");
    std::fs::create_dir(&store).expect("the store directory");
    assert!(super::stores_are_gone(&store), "empty");
    std::fs::write(store.join("matrix-sdk-state.sqlite3"), b"x").expect("a store file");
    assert!(super::stores_are_gone(&store), "no crypto database");
    std::fs::write(store.join("matrix-sdk-crypto.sqlite3"), b"x").expect("a store file");
    assert!(!super::stores_are_gone(&store));
}

#[test]
fn unreadable_store_is_not_gone() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let blocker = dir.path().join("store");
    std::fs::write(&blocker, b"x").expect("a file");
    assert!(!super::stores_are_gone(&blocker));
}

#[test]
fn other_home_store_spares_session() {
    let here = tempfile::tempdir().expect("this home");
    let there = tempfile::tempdir().expect("another home");
    let session_dir = here.path().join("sessions");
    let ours = session_dir.join("store-1");
    let theirs = there.path().join("sessions").join("store-1");
    assert!(super::is_own_store_gone(&ours, &session_dir));
    assert!(!super::is_own_store_gone(&theirs, &session_dir));
}

async fn file_keyring() -> oo7::Keyring {
    let file = oo7::file::Keyring::temporary(oo7::Secret::text("test"))
        .await
        .expect("a keyring");
    oo7::Keyring::File(std::sync::Arc::new(file))
}

// The keyring item stays for the next sign-in to replace.
#[matrix_sdk_test::async_test]
async fn test_storeless_session_not_restored() {
    let keyring = file_keyring().await;
    let home = tempfile::tempdir().expect("a home");
    let session_dir = home.path().join("session");
    let stored = stored_at(
        "https://example.org/",
        &session_dir,
        StoredAuth::Matrix(matrix_session()),
    );
    let secret = serde_json::to_vec(&stored).expect("json");
    crate::profile::keyring::store_for(&keyring, "Breve", keyring_attributes(), secret, None)
        .await
        .expect("stored");
    let read = || super::saved_in(&keyring, None, &session_dir);
    let items = || async {
        crate::profile::keyring::search_for(&keyring, keyring_attributes(), None)
            .await
            .expect("a search")
            .len()
    };

    assert!(read().await.expect("a read").is_none(), "no directory");
    let store = session_dir.join("store");
    std::fs::create_dir_all(&store).expect("a store");
    std::fs::write(store.join("matrix-sdk-state.sqlite3"), b"x").expect("a file");
    assert!(
        read().await.expect("a read").is_none(),
        "no crypto database"
    );
    assert_eq!(items().await, 1, "the keyring item stays");

    std::fs::write(store.join("matrix-sdk-crypto.sqlite3"), b"x").expect("a file");
    assert!(read().await.expect("a read").is_some());
}

#[test]
fn unopened_page_becomes_browser_failure() {
    let error = matrix_sdk::Error::UnknownError(Box::new(std::io::Error::other("callback")));
    let failure = browser_failure(false, error);
    assert!(matches!(failure, SessionError::NoBrowser));
    assert!(failure.to_string().contains("browser"));
}

#[test]
fn opened_page_returns_sdk_error() {
    let error = matrix_sdk::Error::UnknownError(Box::new(std::io::Error::other("refused")));
    let failure = browser_failure(true, error);
    assert!(matches!(failure, SessionError::Sdk(_)));
    assert!(failure.to_string().contains("refused"));
}

#[test]
fn host_ignores_scheme_port_path() {
    for value in [
        "example.org",
        "https://example.org",
        "https://example.org/",
        "http://example.org:8448",
        "https://example.org/_matrix/",
    ] {
        assert_eq!(host_of(value), "example.org", "{value:?}");
    }
    for value in ["[::1]", "https://[::1]:8008/", "[::1]:8448"] {
        assert_eq!(host_of(value), "[::1]", "{value:?}");
    }
}

#[test]
fn host_matches_case_and_ipv6() {
    assert!(account_matches(
        "@alice:example.org",
        "https://example.org/",
        "Example.ORG",
        "alice"
    ));
    assert!(account_matches(
        "@alice:[::1]",
        "https://[::1]:8008/",
        "https://[::1]:8008",
        "alice"
    ));
    assert!(!account_matches(
        "@alice:[::1]",
        "https://[::1]:8008/",
        "https://[::2]:8008",
        "alice"
    ));
}

// The exact user ID is checked after sign-in (`owns_store`).
#[test]
fn localpart_matches_case_insensitively() {
    for username in ["Alice", "ALICE", "@Alice:example.org", "@alice:EXAMPLE.org"] {
        assert!(
            account_matches(
                "@alice:example.org",
                "https://example.org/",
                "example.org",
                username
            ),
            "{username:?}"
        );
    }
    for username in [
        "Alic",
        "Alicee",
        "Bob",
        "@Alice:example.com",
        "Alice:example.org",
    ] {
        assert!(
            !account_matches(
                "@alice:example.org",
                "https://example.org/",
                "example.org",
                username
            ),
            "{username:?}"
        );
    }
}

#[test]
fn device_reused_only_for_owner() {
    let user = "@alice:example.org";
    let stored = "https://example.org/";

    for (homeserver, username) in [
        ("example.org", "alice"),
        ("example.org", "@alice:example.org"),
        ("https://example.org", "alice"),
        ("https://example.org/", "@alice:example.org"),
    ] {
        assert!(
            account_matches(user, stored, homeserver, username),
            "{homeserver:?} {username:?}"
        );
    }

    for (homeserver, username) in [
        ("example.org", "bob"),
        ("example.org", "@bob:example.org"),
        ("example.com", "alice"),
        ("https://evil.example.org", "alice"),
        ("example.org", "@alice:example.com"),
        ("example.org", ""),
    ] {
        assert!(
            !account_matches(user, stored, homeserver, username),
            "{homeserver:?} {username:?} wrongly matched"
        );
    }
}

#[test]
fn session_active_follows_login_logout() {
    assert!(!session_active());
    set_session_active(true);
    assert!(session_active());
    set_session_active(false);
    assert!(!session_active());
}

#[test]
fn wipe_dir_removes_then_noops() {
    let root = tempfile::tempdir().expect("tempdir");
    let dir = root.path().join("store");
    std::fs::create_dir_all(dir.join("nested")).expect("create nested dir");
    std::fs::write(dir.join("nested").join("db.sqlite"), b"x").expect("write file");

    crate::support::files::remove_dir_if_present(&dir).expect("wipe existing dir");
    assert!(!dir.exists());

    crate::support::files::remove_dir_if_present(&dir).expect("wipe missing dir is a no-op");
}

#[test]
fn failed_wipe_continues_with_others() {
    use std::os::unix::fs::PermissionsExt;
    if !crate::test_support::mode_bits_bind() {
        return;
    }

    let root = tempfile::tempdir().expect("tempdir");
    let locked = root.path().join("locked");
    let stuck = locked.join("store");
    let other = root.path().join("other");
    std::fs::create_dir_all(stuck.join("nested")).expect("create stuck store");
    std::fs::create_dir_all(&other).expect("create other store");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o500))
        .expect("lock the parent");

    let result = super::wipe_dirs([stuck.clone(), other.clone()].into_iter());

    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700))
        .expect("unlock the parent");
    assert!(result.is_err(), "failure not returned");
    assert!(!other.exists(), "next store kept");
}

fn matrix_session() -> matrix_sdk::authentication::matrix::MatrixSession {
    serde_json::from_value(serde_json::json!({
        "access_token": "secret-token",
        "user_id": "@alice:example.org",
        "device_id": "DEVICE",
    }))
    .expect("MatrixSession fixture deserializes")
}

#[test]
fn matrix_session_json_round_trip() {
    let stored = StoredSession {
        homeserver: "https://example.org/".to_owned(),
        db_path: "/data/store".to_owned(),
        cache_path: Some("/cache/store".to_owned()),
        passphrase: "passphrase".to_owned(),
        auth: StoredAuth::Matrix(matrix_session()),
    };

    let json = serde_json::to_vec(&stored).expect("serializes");
    let back: StoredSession = serde_json::from_slice(&json).expect("deserializes");

    assert_eq!(back.homeserver, stored.homeserver);
    assert_eq!(back.db_path, stored.db_path);
    assert_eq!(back.cache_path, stored.cache_path);
    assert_eq!(back.passphrase, stored.passphrase);
    assert!(matches!(back.auth, StoredAuth::Matrix(_)));
}

#[test]
fn session_debug_names_no_secret() {
    let stored = StoredSession {
        homeserver: "https://example.org/".to_owned(),
        db_path: "/data/store".to_owned(),
        cache_path: None,
        passphrase: "store-passphrase".to_owned(),
        auth: StoredAuth::Matrix(matrix_session()),
    };
    let printed = format!("{stored:?}");
    assert!(!printed.contains("store-passphrase"), "{printed}");
    assert!(!printed.contains("secret-token"), "{printed}");
    assert!(printed.contains("example.org"));
}

#[test]
fn no_cache_path_uses_home() {
    let mut json = serde_json::to_value(StoredSession {
        homeserver: "https://example.org/".to_owned(),
        db_path: "/data/store".to_owned(),
        cache_path: None,
        passphrase: "pp".to_owned(),
        auth: StoredAuth::Matrix(matrix_session()),
    })
    .expect("serializes");
    json.as_object_mut()
        .expect("an object")
        .remove("cache_path");
    let back: StoredSession = serde_json::from_value(json).expect("an old session reads");
    assert_eq!(back.cache_path, None);
    assert_eq!(super::cache_store(None), super::cache_dir().join("store"));
}

#[test]
fn stored_cache_path_used_unchanged() {
    for path in [
        format!("/other/home/.cache/{APP_ID}/session/store"),
        format!("/other/home/.cache/{APP_ID}/profiles/work/session/store-00000000000000ab"),
    ] {
        assert_eq!(
            super::cache_store(Some(path.as_str())),
            std::path::PathBuf::from(&path)
        );
        assert!(super::is_breve_cache_store(std::path::Path::new(&path)));
    }
}

// The path comes from the keyring. A tampered item must not make sign-out delete another
// directory.
#[test]
fn outside_cache_path_not_wiped() {
    for path in [
        "/home/a/Documents".to_owned(),
        "/".to_owned(),
        "/other/home/cache/store".to_owned(),
        format!("/other/home/.cache/{APP_ID}/session"),
        format!("/other/home/.cache/{APP_ID}/session/store-"),
        format!("/other/home/.cache/{APP_ID}/session/store-zz"),
        format!("/other/home/.cache/{APP_ID}/session/mystore"),
        format!("/other/home/.cache/{APP_ID}x/session/store"),
        format!("{APP_ID}/session/store"),
        String::new(),
        // The app ID is a component, but `..` leaves it.
        format!("/other/home/.cache/{APP_ID}/../../../Documents/store"),
        format!("/other/home/.cache/{APP_ID}/session/../../store"),
        format!("/other/home/.cache/{APP_ID}/./session/store"),
        format!("/other/home/.cache/{APP_ID}/session/./store"),
        format!("/other/home/.cache/{APP_ID}/session/store/.."),
    ] {
        assert!(
            !super::is_breve_cache_store(std::path::Path::new(&path)),
            "{path:?}"
        );
    }
}

#[test]
fn oauth_session_json_round_trip() {
    let user = serde_json::from_value(serde_json::json!({
        "access_token": "tok",
        "user_id": "@bob:example.org",
        "device_id": "DEV2",
    }))
    .expect("UserSession fixture deserializes");

    let stored = StoredSession {
        homeserver: "https://example.org/".to_owned(),
        db_path: "/data/store".to_owned(),
        cache_path: None,
        passphrase: "pp".to_owned(),
        auth: StoredAuth::OAuth(StoredOAuth {
            client_id: "client-123".to_owned(),
            user,
        }),
    };

    let json = serde_json::to_vec(&stored).expect("serializes");
    let back: StoredSession = serde_json::from_slice(&json).expect("deserializes");

    match back.auth {
        StoredAuth::OAuth(oauth) => assert_eq!(oauth.client_id, "client-123"),
        StoredAuth::Matrix(_) => panic!("expected OAuth variant"),
    }
}

#[test]
fn matrix_and_oauth_tags_differ() {
    let json = serde_json::to_string(&StoredAuth::Matrix(matrix_session())).unwrap();
    assert!(json.contains("Matrix"), "got {json}");
    assert!(!json.contains("\"OAuth\""), "got {json}");
}

// Without SDK refresh enabled, the session ends when the access token expires.
#[test]
fn refresh_follows_stored_token() {
    assert!(!has_refresh_token(&StoredAuth::Matrix(matrix_session())));

    let refreshing: matrix_sdk::authentication::matrix::MatrixSession =
        serde_json::from_value(serde_json::json!({
            "access_token": "tok",
            "refresh_token": "refresh",
            "user_id": "@alice:example.org",
            "device_id": "DEVICE",
        }))
        .expect("MatrixSession fixture deserializes");
    assert!(has_refresh_token(&StoredAuth::Matrix(refreshing)));

    let oauth_plain = serde_json::from_value(serde_json::json!({
        "access_token": "tok",
        "user_id": "@bob:example.org",
        "device_id": "DEV2",
    }))
    .expect("UserSession fixture deserializes");
    assert!(!has_refresh_token(&StoredAuth::OAuth(StoredOAuth {
        client_id: "c".to_owned(),
        user: oauth_plain,
    })));

    let oauth_refreshing = serde_json::from_value(serde_json::json!({
        "access_token": "tok",
        "refresh_token": "refresh",
        "user_id": "@bob:example.org",
        "device_id": "DEV2",
    }))
    .expect("UserSession fixture deserializes");
    assert!(has_refresh_token(&StoredAuth::OAuth(StoredOAuth {
        client_id: "c".to_owned(),
        user: oauth_refreshing,
    })));
}

#[test]
fn rotation_stops_at_session_end() {
    assert_eq!(rotation_step(true, false), RotationStep::Refresh);
    assert_eq!(rotation_step(true, true), RotationStep::Skip);
    assert_eq!(rotation_step(false, false), RotationStep::Stop);
    // A dead session outranks the throttle, as nothing is left to rotate.
    assert_eq!(rotation_step(false, true), RotationStep::Stop);
}

#[test]
fn refresh_validation_needs_token() {
    assert!(!session_can_refresh(None));

    assert!(!session_can_refresh(Some(SessionTokens {
        access_token: "tok".to_owned(),
        refresh_token: None,
    })));

    assert!(session_can_refresh(Some(SessionTokens {
        access_token: "tok".to_owned(),
        refresh_token: Some("refresh".to_owned()),
    })));
}

#[test]
fn keyring_attributes_identify_our_secret() {
    let attrs = keyring_attributes();
    assert_eq!(attrs.get("application"), Some(&APP_ID));
    assert_eq!(attrs.get("type"), Some(&KEYRING_ATTR_TYPE));
    assert_eq!(attrs.len(), 2);
}

#[test]
fn random_passphrase_long_alphanumeric() {
    let pp = random_passphrase();
    assert_eq!(pp.len(), PASSPHRASE_LEN);
    assert!(pp.chars().all(|c| c.is_ascii_alphanumeric()), "{pp}");
    assert_ne!(random_passphrase(), random_passphrase());
}

// `matrix_auth().session()` is `Some` for every signed-in client, OAuth included.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn oauth_session_stored_as_oauth() {
    let dir = tempfile::tempdir().expect("tempdir");
    let client = matrix_sdk::Client::builder()
        .homeserver_url("https://localhost:1")
        .sqlite_store(dir.path(), Some("pp"))
        .build()
        .await
        .expect("build offline client");

    let user: matrix_sdk::authentication::oauth::UserSession =
        serde_json::from_value(serde_json::json!({
            "access_token": "tok",
            "refresh_token": "refresh",
            "user_id": "@carol:example.org",
            "device_id": "DEV3",
        }))
        .expect("UserSession fixture deserializes");
    let session = matrix_sdk::authentication::oauth::OAuthSession {
        client_id: matrix_sdk::authentication::oauth::ClientId::new("cid".to_owned()),
        user,
    };
    client
        .oauth()
        .restore_session(session, matrix_sdk::store::RoomLoadSettings::default())
        .await
        .expect("restore oauth session offline");

    // Any other variant makes `restore` use the wrong API.
    assert!(
        matches!(super::stored_auth(&client), Ok(super::StoredAuth::OAuth(_))),
        "persists as StoredAuth::OAuth"
    );
}

// The SDK accepts callbacks once. A later `set_session_callbacks` must fail. This needs several
// runtime threads for `block_in_place`. The client has no tokens and stays offline.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn persistence_registers_save_callback() {
    let dir = tempfile::tempdir().expect("tempdir");
    // A homeserver URL skips `.well-known`.
    let client = matrix_sdk::Client::builder()
        .homeserver_url("https://localhost:1")
        .sqlite_store(dir.path(), Some("pp"))
        .build()
        .await
        .expect("build offline client");

    super::install_session_persistence(
        &client,
        dir.path().to_string_lossy().into_owned(),
        "pp".to_owned(),
        super::TokenOrigin::Stored,
    );

    let again = client.set_session_callbacks(
        Box::new(|client: matrix_sdk::Client| {
            client.session_tokens().ok_or_else(|| {
                Box::<dyn std::error::Error + Send + Sync>::from("no session tokens")
            })
        }),
        Box::new(|_client: matrix_sdk::Client| Ok(())),
    );
    assert!(again.is_err(), "callbacks already registered");
}

fn stored_at(homeserver: &str, dir: &std::path::Path, auth: StoredAuth) -> StoredSession {
    StoredSession {
        homeserver: homeserver.to_owned(),
        db_path: dir.join("store").to_string_lossy().into_owned(),
        cache_path: Some(dir.join("cache").to_string_lossy().into_owned()),
        passphrase: "pp".to_owned(),
        auth,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn saved_session_opens_without_request() {
    let server = wiremock::MockServer::start().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let stored = stored_at(
        &server.uri(),
        dir.path(),
        StoredAuth::Matrix(matrix_session()),
    );

    let client = super::open_stored(stored).await.expect("the session opens");

    assert_eq!(
        client.homeserver().as_str().trim_end_matches('/'),
        server.uri()
    );
    assert!(client.user_id().is_some());
    let requests = server.received_requests().await.unwrap_or_default();
    assert!(requests.is_empty(), "{requests:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn saved_oauth_sends_no_request() {
    let server = wiremock::MockServer::start().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let user = serde_json::from_value(serde_json::json!({
        "access_token": "tok",
        "refresh_token": "refresh",
        "user_id": "@carol:example.org",
        "device_id": "DEV3",
    }))
    .expect("UserSession fixture deserializes");
    let auth = StoredAuth::OAuth(StoredOAuth {
        client_id: "cid".to_owned(),
        user,
    });

    let client = super::open_stored(stored_at(&server.uri(), dir.path(), auth))
        .await
        .expect("the session opens");

    assert!(client.oauth().full_session().is_some());
    let requests = server.received_requests().await.unwrap_or_default();
    assert!(requests.is_empty(), "{requests:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn saved_session_opens_without_answer() {
    let dir = tempfile::tempdir().expect("tempdir");
    let stored = stored_at(
        "http://127.0.0.1:9/",
        dir.path(),
        StoredAuth::Matrix(matrix_session()),
    );
    assert!(super::open_stored(stored).await.is_ok());
}

#[test]
fn keyring_item_names_breve_account() {
    assert_eq!(
        super::keyring_label(Some("@alice:example.org")),
        "Breve (@alice:example.org)"
    );
    assert_eq!(super::keyring_label(None), "Breve");
}

// A token refresh during the revoke can save the session again, hence the second delete.
#[test]
fn saved_session_forgotten_around_revoke() {
    let steps = std::cell::RefCell::new(Vec::new());
    let (server, saved) = futures_util::FutureExt::now_or_never(super::revoke_between_forgets(
        async {
            steps.borrow_mut().push("revoke");
            7
        },
        || async {
            steps.borrow_mut().push("forget");
            Ok(())
        },
    ))
    .expect("no step waits");
    assert_eq!(server, 7);
    assert!(saved.is_ok());
    assert_eq!(*steps.borrow(), ["forget", "revoke", "forget"]);
}

#[test]
fn quit_during_revoke_saves_none() {
    let steps = std::cell::RefCell::new(Vec::new());
    let cut = futures_util::FutureExt::now_or_never(super::revoke_between_forgets(
        std::future::pending::<()>(),
        || async {
            steps.borrow_mut().push("forget");
            Ok(())
        },
    ));
    assert!(cut.is_none());
    assert_eq!(*steps.borrow(), ["forget"]);
}

#[test]
fn failed_second_delete_is_failure() {
    let calls = std::cell::Cell::new(0);
    let ((), saved) =
        futures_util::FutureExt::now_or_never(super::revoke_between_forgets(async {}, || {
            calls.set(calls.get() + 1);
            let call = calls.get();
            async move {
                if call == 2 {
                    Err(SessionError::Io(std::io::Error::other("locked")))
                } else {
                    Ok(())
                }
            }
        }))
        .expect("no step waits");
    assert!(saved.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ended_session_save_writes_nothing() {
    let client = matrix_sdk::Client::builder()
        .homeserver_url("https://localhost:1")
        .build()
        .await
        .expect("build offline client");
    let ended = super::begin_session_generation();
    super::retire_session_generation();
    assert!(super::save_rotated(&client, "store", "pp", ended).is_ok());
    let current = super::begin_session_generation();
    assert!(super::save_rotated(&client, "store", "pp", current).is_err());
    super::retire_session_generation();
}

// The spec keeps the old refresh token valid until the new access token is used.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lost_refresh_retries_with_old_token() {
    use wiremock::matchers::{body_partial_json, method, path};
    let server = wiremock::MockServer::start().await;
    // `/refresh` is gated on the homeserver's advertised versions.
    wiremock::Mock::given(method("GET"))
        .and(path("/_matrix/client/versions"))
        .respond_with(
            wiremock::ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({ "versions": ["v1.11"] })),
        )
        .mount(&server)
        .await;
    wiremock::Mock::given(method("POST"))
        .and(path("/_matrix/client/v3/refresh"))
        .respond_with(wiremock::ResponseTemplate::new(502))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    wiremock::Mock::given(method("POST"))
        .and(path("/_matrix/client/v3/refresh"))
        .and(body_partial_json(
            serde_json::json!({ "refresh_token": "r1" }),
        ))
        .respond_with(
            wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "a2",
                "refresh_token": "r2",
            })),
        )
        .expect(1)
        .mount(&server)
        .await;
    let client = matrix_sdk::Client::builder()
        .homeserver_url(server.uri())
        .handle_refresh_tokens()
        // Allow one try, as the SDK would retry the 502 by itself.
        .request_config(matrix_sdk::config::RequestConfig::new().retry_limit(1))
        .build()
        .await
        .expect("client");
    let session: matrix_sdk::authentication::matrix::MatrixSession =
        serde_json::from_value(serde_json::json!({
            "access_token": "a1",
            "refresh_token": "r1",
            "user_id": "@alice:example.org",
            "device_id": "DEVICE",
        }))
        .expect("MatrixSession fixture deserializes");
    client.restore_session(session).await.expect("restore");

    let lost = client.refresh_access_token().await.expect_err("502");
    assert!(!super::tokens::refresh_failure_is_final(&lost));
    let kept = client.session_tokens().and_then(|t| t.refresh_token);
    assert_eq!(kept.as_deref(), Some("r1"));

    super::tokens::rotate_once(&client, "rotated").await;
    let tokens = client.session_tokens().expect("tokens");
    assert_eq!(tokens.access_token, "a2");
    assert_eq!(tokens.refresh_token.as_deref(), Some("r2"));
}

async fn oauth_client(server: &wiremock::MockServer, refresh: Option<&str>) -> matrix_sdk::Client {
    let client = matrix_sdk::Client::builder()
        .homeserver_url(server.uri())
        .handle_refresh_tokens()
        .build()
        .await
        .expect("client");
    let mut user = serde_json::json!({
        "access_token": "tok",
        "user_id": "@carol:example.org",
        "device_id": "DEV3",
    });
    if let Some(refresh) = refresh {
        user["refresh_token"] = refresh.into();
    }
    let session = matrix_sdk::authentication::oauth::OAuthSession {
        client_id: matrix_sdk::authentication::oauth::ClientId::new("cid".to_owned()),
        user: serde_json::from_value(user).expect("UserSession fixture deserializes"),
    };
    client
        .oauth()
        .restore_session(session, matrix_sdk::store::RoomLoadSettings::default())
        .await
        .expect("restore oauth session offline");
    client
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn oauth_sign_out_refreshes_first() {
    let server = wiremock::MockServer::start().await;
    let refreshing = oauth_client(&server, Some("refresh")).await;
    assert!(super::refreshes_before_revoke(&refreshing));
    let plain = oauth_client(&server, None).await;
    assert!(!super::refreshes_before_revoke(&plain));

    let matrix = matrix_sdk::Client::builder()
        .homeserver_url(server.uri())
        .build()
        .await
        .expect("client");
    let session: matrix_sdk::authentication::matrix::MatrixSession =
        serde_json::from_value(serde_json::json!({
            "access_token": "a1",
            "refresh_token": "r1",
            "user_id": "@alice:example.org",
            "device_id": "DEVICE",
        }))
        .expect("MatrixSession fixture deserializes");
    matrix.restore_session(session).await.expect("restore");
    assert!(!super::refreshes_before_revoke(&matrix));
}

async fn oauth_homeserver(token: wiremock::ResponseTemplate) -> wiremock::MockServer {
    use wiremock::matchers::{body_string_contains, method, path, path_regex};
    use wiremock::{Mock, ResponseTemplate};
    let server = wiremock::MockServer::start().await;
    let base = server.uri();
    Mock::given(method("GET"))
        .and(path("/_matrix/client/versions"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "versions": ["v1.15"] })),
        )
        .mount(&server)
        .await;
    // The versions decide the stable or unstable metadata path.
    Mock::given(method("GET"))
        .and(path_regex(r"auth_metadata$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "issuer": format!("{base}/"),
            "authorization_endpoint": format!("{base}/authorize"),
            "token_endpoint": format!("{base}/token"),
            "revocation_endpoint": format!("{base}/revoke"),
            "response_types_supported": ["code"],
            "grant_types_supported": ["authorization_code", "refresh_token"],
            "code_challenge_methods_supported": ["S256"],
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(token)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/revoke"))
        .and(body_string_contains("token=tok"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    server
}

async fn revokes_received(server: &wiremock::MockServer) -> usize {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|request| request.url.path() == "/revoke")
        .count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_refresh_revokes_anyway() {
    let token = wiremock::ResponseTemplate::new(500)
        .set_body_json(serde_json::json!({ "error": "server_error" }));
    let server = oauth_homeserver(token).await;
    let client = oauth_client(&server, Some("refresh")).await;
    let revoked = super::revoke_live(&client).await;
    // oauth2 revokes only over https and the mock is http. The `InsecureUrl` refusal proves
    // the revoke was tried.
    assert!(
        format!("{revoked:?}").contains("InsecureUrl(\"revocation\")"),
        "{revoked:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gone_session_sends_no_revoke() {
    let token = wiremock::ResponseTemplate::new(400)
        .set_body_json(serde_json::json!({ "error": "invalid_grant" }));
    let server = oauth_homeserver(token).await;
    let client = oauth_client(&server, Some("refresh")).await;
    let revoked = super::revoke_live(&client).await;
    assert!(revoked.is_ok(), "{revoked:?}");
    assert_eq!(revokes_received(&server).await, 0);
}

#[test]
fn new_session_ends_old_wait() {
    super::set_session_active(false);
    let ended = super::current_session_generation();
    assert!(super::no_session_since(ended));
    super::begin_session_generation();
    assert!(!super::no_session_since(ended), "a sign-in began");
    let ended = super::current_session_generation();
    super::set_session_active(true);
    assert!(!super::no_session_since(ended), "a session runs");
    super::set_session_active(false);
}
