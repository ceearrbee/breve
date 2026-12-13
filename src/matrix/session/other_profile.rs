//! Signs out another profile's session when that profile is deleted, from its keyring items alone.
//! It opens no store: an in-memory client with the saved tokens revokes the session.

#[cfg(windows)]
use crate::support::windows_keyring as oo7;
use std::path::Path;

use matrix_sdk::config::RequestConfig;
use matrix_sdk::store::RoomLoadSettings;
use matrix_sdk::Client;

use matrix_sdk::authentication::SessionTokens;

use super::{
    has_refresh_token, keyring_attributes, keyring_label, revoke_on_server, SessionError,
    StoredAuth, StoredSession,
};
use crate::profile::ProfileName;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SignedOut {
    NoSession,
    Revoked,
    /// The stores are in another home sharing the keyring, so the session and its item stay.
    OtherHome,
}

/// Another home uses the keyring items. Deleting the profile keeps them.
pub(crate) fn retains_keyring(signed: &SignedOut) -> bool {
    matches!(signed, SignedOut::OtherHome)
}

/// An OAuth `invalid_grant`, which the SDK also reads as a session that is already gone.
pub(super) fn is_invalid_grant(error: &matrix_sdk::RefreshTokenError) -> bool {
    use matrix_sdk::authentication::oauth::error::{BasicErrorResponseType, RequestTokenError};
    use matrix_sdk::authentication::oauth::OAuthError;
    let matrix_sdk::RefreshTokenError::OAuth(error) = error else {
        return false;
    };
    matches!(
        &**error,
        OAuthError::RefreshToken(RequestTokenError::ServerResponse(response))
            if *response.error() == BasicErrorResponseType::InvalidGrant
    )
}

fn of_this_home(db_path: &str, session_dir: &Path) -> bool {
    Path::new(db_path).starts_with(session_dir)
}

/// The caller holds the profile's lock, and the profile is not running.
pub(crate) async fn sign_out_profile(name: &ProfileName) -> Result<SignedOut, SessionError> {
    let keyring = crate::profile::keyring::open().await?;
    let Some(stored) = stored_of(&keyring, name).await? else {
        return Ok(SignedOut::NoSession);
    };
    let session_dir = crate::profile::store::Roots::live()
        .data
        .join(crate::profile::storage_key_of(Some(name)))
        .join("session");
    if !of_this_home(&stored.db_path, &session_dir) {
        return Ok(SignedOut::OtherHome);
    }
    let (revoked, renewed) = revoke_stored(stored).await;
    // A refresh in a failed sign-out spent the refresh token. The new tokens go back.
    if let Some(renewed) = renewed {
        crate::logging::warn_err(
            "failed to save refreshed tokens of profile",
            save_back(&keyring, name, &renewed).await,
        );
    }
    revoked?;
    Ok(SignedOut::Revoked)
}

fn with_tokens(saved: &StoredSession, tokens: Option<SessionTokens>) -> Option<StoredSession> {
    let tokens = tokens?;
    let mut renewed = saved.clone();
    let slot = match &mut renewed.auth {
        StoredAuth::Matrix(session) => &mut session.tokens,
        StoredAuth::OAuth(stored) => &mut stored.user.tokens,
    };
    if *slot == tokens {
        return None;
    }
    *slot = tokens;
    Some(renewed)
}

async fn save_back(
    keyring: &oo7::Keyring,
    name: &ProfileName,
    renewed: &StoredSession,
) -> Result<(), SessionError> {
    let user = match &renewed.auth {
        StoredAuth::Matrix(session) => session.meta.user_id.to_string(),
        StoredAuth::OAuth(stored) => stored.user.meta.user_id.to_string(),
    };
    crate::profile::keyring::store_for(
        keyring,
        &keyring_label(Some(&user)),
        keyring_attributes(),
        serde_json::to_vec(renewed)?,
        Some(name.as_str()),
    )
    .await?;
    Ok(())
}

async fn stored_of(
    keyring: &oo7::Keyring,
    name: &ProfileName,
) -> Result<Option<StoredSession>, SessionError> {
    let items =
        crate::profile::keyring::search_for(keyring, keyring_attributes(), Some(name.as_str()))
            .await?;
    let Some(item) = items.first() else {
        return Ok(None);
    };
    let secret = item.secret().await?;
    Ok(Some(serde_json::from_slice(&secret)?))
}

// After a failure, returns the session with renewed tokens if a refresh changed them.
async fn revoke_stored(stored: StoredSession) -> (Result<(), SessionError>, Option<StoredSession>) {
    let saved = stored.clone();
    let client = match revoke_client(stored).await {
        Ok(client) => client,
        Err(error) => return (Err(error), None),
    };
    let revoked = revoke_open(&client, &saved).await;
    let renewed = revoked
        .is_err()
        .then(|| with_tokens(&saved, client.session_tokens()))
        .flatten();
    (revoked, renewed)
}

async fn revoke_client(stored: StoredSession) -> Result<Client, SessionError> {
    let refreshable = has_refresh_token(&stored.auth);
    let mut builder = Client::builder()
        .homeserver_url(&stored.homeserver)
        .request_config(RequestConfig::new().retry_limit(1));
    if refreshable {
        builder = builder.handle_refresh_tokens();
    }
    if let Some(client) = crate::support::net::sdk_http_client().map_err(SessionError::Proxy)? {
        builder = builder.http_client(client);
    }
    let client = builder.build().await?;
    match stored.auth {
        StoredAuth::Matrix(session) => {
            client
                .matrix_auth()
                .restore_session(session, RoomLoadSettings::default())
                .await?;
        }
        StoredAuth::OAuth(stored) => {
            let session = matrix_sdk::authentication::oauth::OAuthSession {
                client_id: matrix_sdk::authentication::oauth::ClientId::new(stored.client_id),
                user: stored.user,
            };
            client
                .oauth()
                .restore_session(session, RoomLoadSettings::default())
                .await?;
        }
    }
    Ok(client)
}

async fn revoke_open(client: &Client, saved: &StoredSession) -> Result<(), SessionError> {
    let refreshable = has_refresh_token(&saved.auth);
    let oauth = matches!(saved.auth, StoredAuth::OAuth(_));
    // Let the encryption setup finish: a task that outlives the call could use a revoked token.
    client
        .encryption()
        .wait_for_e2ee_initialization_tasks()
        .await;
    // The OAuth revoke sends the saved access token as is, and a server can accept a token it no
    // longer knows, so refresh first.
    if oauth && refreshable {
        match client.oauth().refresh_access_token().await {
            Ok(()) => {}
            Err(error) if is_invalid_grant(&error) => return Ok(()),
            Err(error) => {
                return Err(SessionError::Http(matrix_sdk::HttpError::RefreshToken(
                    error,
                )))
            }
        }
    }
    revoke_on_server(client).await
}

#[cfg(test)]
mod tests {
    use matrix_sdk::authentication::matrix::MatrixSession;
    use matrix_sdk::authentication::SessionTokens;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk::SessionMeta;
    use matrix_sdk_test::async_test;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;

    fn stored(homeserver: String) -> StoredSession {
        stored_with(homeserver, None)
    }

    fn stored_with(homeserver: String, refresh: Option<&str>) -> StoredSession {
        StoredSession {
            homeserver,
            db_path: "/nowhere/store".to_owned(),
            cache_path: None,
            passphrase: "secret".to_owned(),
            auth: StoredAuth::Matrix(MatrixSession {
                meta: SessionMeta {
                    user_id: matrix_sdk::ruma::owned_user_id!("@work:example.org"),
                    device_id: matrix_sdk::ruma::owned_device_id!("WORKDEVICE"),
                },
                tokens: SessionTokens {
                    access_token: "1234".to_owned(),
                    refresh_token: refresh.map(str::to_owned),
                },
            }),
        }
    }

    fn name(text: &str) -> ProfileName {
        ProfileName::parse(text).unwrap().named().unwrap()
    }

    async fn file_keyring() -> oo7::Keyring {
        let file = oo7::file::Keyring::temporary(oo7::Secret::text("test"))
            .await
            .expect("a keyring");
        oo7::Keyring::File(std::sync::Arc::new(file))
    }

    #[async_test]
    async fn test_saved_session_is_revoked() {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/logout"))
            .and(header("authorization", "Bearer 1234"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(1)
            .mount(server.server())
            .await;
        revoke_stored(stored(server.uri()))
            .await
            .0
            .expect("revoked");
    }

    #[async_test]
    async fn test_soft_logout_not_sign_out() {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/logout"))
            .respond_with(ResponseTemplate::new(401).set_body_json(serde_json::json!({
                "errcode": "M_UNKNOWN_TOKEN", "error": "expired", "soft_logout": true
            })))
            .mount(server.server())
            .await;
        assert!(revoke_stored(stored(server.uri())).await.0.is_err());
    }

    #[test]
    fn other_home_not_signed_out() {
        let here = Path::new("/home/a/.local/share/app/profiles/work/session");
        assert!(of_this_home(
            "/home/a/.local/share/app/profiles/work/session/store-1",
            here
        ));
        assert!(!of_this_home(
            "/home/a/.toolbox/x/.local/share/app/profiles/work/session/store-1",
            here
        ));
        assert!(!of_this_home(
            "/home/a/.local/share/app/profiles/work/sessionx/store",
            here
        ));
        assert!(retains_keyring(&SignedOut::OtherHome));
        assert!(!retains_keyring(&SignedOut::Revoked));
        assert!(!retains_keyring(&SignedOut::NoSession));
    }

    #[async_test]
    async fn test_forgotten_session_counts_revoked() {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/logout"))
            .respond_with(ResponseTemplate::new(401).set_body_json(serde_json::json!({
                "errcode": "M_UNKNOWN_TOKEN", "error": "gone"
            })))
            .expect(1)
            .mount(server.server())
            .await;
        revoke_stored(stored(server.uri()))
            .await
            .0
            .expect("no failure");
    }

    #[async_test]
    async fn test_refused_sign_out_is_error() {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/logout"))
            .respond_with(ResponseTemplate::new(500).set_body_json(serde_json::json!({
                "errcode": "M_UNKNOWN", "error": "down"
            })))
            .mount(server.server())
            .await;
        let (revoked, renewed) = revoke_stored(stored(server.uri())).await;
        assert!(revoked.is_err());
        assert!(renewed.is_none(), "nothing to save");
    }

    #[async_test]
    async fn test_refresh_survives_failed_sign_out() {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/logout"))
            .and(header("authorization", "Bearer 1234"))
            .respond_with(ResponseTemplate::new(401).set_body_json(serde_json::json!({
                "errcode": "M_UNKNOWN_TOKEN", "error": "expired", "soft_logout": true
            })))
            .mount(server.server())
            .await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/refresh"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "5678", "refresh_token": "second"
            })))
            .expect(1)
            .mount(server.server())
            .await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/logout"))
            .and(header("authorization", "Bearer 5678"))
            .respond_with(ResponseTemplate::new(500).set_body_json(serde_json::json!({
                "errcode": "M_UNKNOWN", "error": "down"
            })))
            .mount(server.server())
            .await;
        let (revoked, renewed) = revoke_stored(stored_with(server.uri(), Some("first"))).await;
        assert!(revoked.is_err());
        let renewed = renewed.expect("the new tokens");
        let StoredAuth::Matrix(session) = &renewed.auth else {
            panic!("a Matrix session");
        };
        assert_eq!(session.tokens.access_token, "5678");
        assert_eq!(session.tokens.refresh_token.as_deref(), Some("second"));
        assert_eq!(renewed.db_path, "/nowhere/store", "the rest stays");
    }

    #[async_test]
    async fn test_new_tokens_saved_to_profile() {
        let keyring = file_keyring().await;
        for (tag, home) in [
            (None, "default"),
            (Some("work"), "work"),
            (Some("home"), "home"),
        ] {
            let text = serde_json::to_vec(&stored(format!("https://{home}.example"))).unwrap();
            crate::profile::keyring::store_for(&keyring, "x", keyring_attributes(), text, tag)
                .await
                .unwrap();
        }
        let mut renewed = stored("https://work.example".to_owned());
        renewed.passphrase = "renewed".to_owned();
        save_back(&keyring, &name("work"), &renewed).await.unwrap();
        let work = stored_of(&keyring, &name("work")).await.unwrap().unwrap();
        assert_eq!(work.passphrase, "renewed");
        let home = stored_of(&keyring, &name("home")).await.unwrap().unwrap();
        assert_eq!(home.passphrase, "secret");
        let default = crate::profile::keyring::search_for(&keyring, keyring_attributes(), None)
            .await
            .unwrap();
        assert_eq!(default.len(), 1);
        let secret = default[0].secret().await.unwrap();
        let default: StoredSession = serde_json::from_slice(&secret).unwrap();
        assert_eq!(default.homeserver, "https://default.example");
    }

    #[test]
    fn equal_tokens_save_nothing() {
        let saved = stored("https://x.example".to_owned());
        let same = SessionTokens {
            access_token: "1234".to_owned(),
            refresh_token: None,
        };
        assert!(with_tokens(&saved, Some(same)).is_none());
        assert!(with_tokens(&saved, None).is_none());
    }

    #[test]
    fn only_invalid_grant_ends_session() {
        use matrix_sdk::authentication::oauth::error::{
            BasicErrorResponseType, RequestTokenError, StandardErrorResponse,
        };
        use matrix_sdk::authentication::oauth::OAuthError;
        let refused = |kind| {
            matrix_sdk::RefreshTokenError::OAuth(std::sync::Arc::new(OAuthError::RefreshToken(
                RequestTokenError::ServerResponse(StandardErrorResponse::new(kind, None, None)),
            )))
        };
        assert!(is_invalid_grant(&refused(
            BasicErrorResponseType::InvalidGrant
        )));
        assert!(!is_invalid_grant(&refused(
            BasicErrorResponseType::InvalidClient
        )));
        assert!(!is_invalid_grant(
            &matrix_sdk::RefreshTokenError::RefreshTokenRequired
        ));
    }

    #[async_test]
    async fn test_only_profile_session_read() {
        let keyring = file_keyring().await;
        for (tag, home) in [
            (None, "default"),
            (Some("work"), "work"),
            (Some("home"), "home"),
        ] {
            let text = serde_json::to_vec(&stored(format!("https://{home}.example"))).unwrap();
            crate::profile::keyring::store_for(&keyring, "x", keyring_attributes(), text, tag)
                .await
                .unwrap();
        }
        let work = stored_of(&keyring, &name("work")).await.unwrap().unwrap();
        assert_eq!(work.homeserver, "https://work.example");
        assert!(stored_of(&keyring, &name("other")).await.unwrap().is_none());
    }
}
