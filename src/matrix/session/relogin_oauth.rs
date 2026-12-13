//! OAuth sign-in on the saved session's device, which keeps the store's megolm keys and the
//! encrypted history. [`login_browser`] tries it before making a new device.

use matrix_sdk::ruma::OwnedDeviceId;

use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SameDevice {
    pub device: OwnedDeviceId,
    pub user: String,
}

/// `None` if the saved session isn't OAuth or is for another homeserver.
pub(super) fn same_device_target(stored: &StoredSession, entered: &str) -> Option<SameDevice> {
    let StoredAuth::OAuth(oauth) = &stored.auth else {
        return None;
    };
    let user_id = oauth.user.meta.user_id.as_str();
    server_matches(user_id, &stored.homeserver, entered).then(|| SameDevice {
        device: oauth.user.meta.device_id.clone(),
        user: user_id.to_owned(),
    })
}

/// True only for a homeserver refusal (at its page or the code exchange) or a store of another
/// account. Transport failure, cancel or no browser end the sign-in and keep the store.
pub(super) fn tries_a_new_device(error: &SessionError) -> bool {
    use matrix_sdk::authentication::oauth::error::OAuthAuthorizationCodeError as Code;
    use matrix_sdk::authentication::oauth::OAuthError as E;
    let refused = |error: &E| match error {
        E::AuthorizationCode(Code::Authorization(_)) | E::SessionMismatch => true,
        E::AuthorizationCode(Code::RequestToken(error)) => {
            use matrix_sdk::authentication::oauth::error::RequestTokenError;
            matches!(error, RequestTokenError::ServerResponse(_))
        }
        _ => false,
    };
    match error {
        SessionError::OAuth(error) => refused(error),
        SessionError::Sdk(matrix_sdk::Error::OAuth(error)) => refused(error),
        SessionError::Sdk(matrix_sdk::Error::OlmError(error)) => matches!(
            **error,
            matrix_sdk_base::crypto::OlmError::Store(
                matrix_sdk_base::crypto::store::CryptoStoreError::MismatchedAccount { .. }
            )
        ),
        _ => false,
    }
}

/// `Ok(None)` if no saved session fits, its store doesn't open or the homeserver refused the old
/// device, and the caller then makes a new device.
pub(super) async fn relogin_oauth<F, Fut>(
    homeserver: &str,
    open_url: F,
) -> Result<Option<Client>, SessionError>
where
    F: FnOnce(String) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = bool> + Send,
{
    let Some(stored) = stored_or_parked().await else {
        return Ok(None);
    };
    let Some(target) = same_device_target(&stored, homeserver) else {
        return Ok(None);
    };
    let Some(client) = super::login::open_for_sign_in(homeserver, &stored).await else {
        return Ok(None);
    };
    // A new client: one registered before the portless redirect fails on every new port.
    let register = Some(super::login::client_metadata as Register);
    if let Err(error) = authorize(
        &client,
        Some(target.device.clone()),
        register,
        false,
        open_url,
    )
    .await
    {
        return failed(&client, error).await;
    }
    if client.user_id().map(AsRef::as_ref) != Some(target.user.as_str()) {
        tracing::warn!("signed-in account does not own stored session");
        revoke_unkept(&client).await;
        return Ok(None);
    }
    persist(&client, &stored.db_path, &stored.passphrase).await?;
    install_session_persistence(
        &client,
        stored.db_path,
        stored.passphrase,
        TokenOrigin::Fresh,
    );
    discard_parked().await;
    tracing::info!("signed in again through OAuth on account's existing device");
    Ok(Some(client))
}

// A failure after the code exchange leaves a live token that nothing keeps, so this revokes it.
// Only a refusal lets a new device try.
async fn failed(client: &Client, error: SessionError) -> Result<Option<Client>, SessionError> {
    revoke_unkept(client).await;
    if tries_a_new_device(&error) {
        tracing::warn!(%error, "homeserver refused to sign old device in again");
        return Ok(None);
    }
    Err(error)
}

// No-op before the code exchange, while `client` holds no tokens.
async fn revoke_unkept(client: &Client) {
    if client.session_tokens().is_none() {
        return;
    }
    if let Err(error) = client.oauth().logout().await {
        tracing::warn!(%error, "refused sign-in token left on homeserver");
    }
}

pub(super) type Register = fn(&Url) -> Result<Raw<ClientMetadata>, SessionError>;

/// Authorization-code flow: loopback redirect server, homeserver page, code exchange. `device`
/// requests that device; `register` is `Some` for a client not yet registered.
pub(super) async fn authorize<F, Fut>(
    client: &Client,
    device: Option<OwnedDeviceId>,
    register: Option<Register>,
    create: bool,
    open_url: F,
) -> Result<(), SessionError>
where
    F: FnOnce(String) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = bool> + Send,
{
    let (redirect_url, redirect_handle) = LocalServerBuilder::new().spawn().await?;
    let registration = match register {
        Some(metadata) => Some(ClientRegistrationData::new(metadata(&redirect_url)?)),
        None => None,
    };
    let mut login = client
        .oauth()
        .login(redirect_url, device, registration, None);
    if create {
        use matrix_sdk::ruma::api::client::discovery::get_authorization_server_metadata::v1::Prompt;
        login = login.prompt(vec![Prompt::Create]);
    }
    let auth_data = login.build().await?;
    if !open_url(auth_data.url.to_string()).await {
        // Dropping the handle shuts the redirect server down.
        return Err(SessionError::NoBrowser);
    }
    let query = redirect_handle.await.ok_or(SessionError::Cancelled)?;
    client
        .oauth()
        .finish_login(UrlOrQuery::Query(query.0))
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use matrix_sdk::authentication::oauth::error::OAuthAuthorizationCodeError;
    use matrix_sdk::authentication::oauth::OAuthError;

    use super::*;

    fn stored(auth: &serde_json::Value) -> StoredSession {
        serde_json::from_value(serde_json::json!({
            "homeserver": "https://matrix.example.org/",
            "db_path": "/tmp/none",
            "passphrase": "p",
            "auth": auth,
        }))
        .expect("a stored session")
    }

    fn oauth() -> StoredSession {
        stored(&serde_json::json!({"OAuth": {
            "client_id": "cid",
            "user": {
                "user_id": "@alice:example.org", "device_id": "OLDDEVICE",
                "access_token": "a", "refresh_token": "r",
            },
        }}))
    }

    #[test]
    fn oauth_same_server_reuses_device() {
        let target = same_device_target(&oauth(), "matrix.example.org").expect("same server");
        assert_eq!(target.device.as_str(), "OLDDEVICE");
        assert_eq!(target.user, "@alice:example.org");
        assert!(
            same_device_target(&oauth(), "example.org").is_some(),
            "the server name"
        );
        assert!(same_device_target(&oauth(), "https://MATRIX.example.org").is_some());
    }

    #[test]
    fn other_server_makes_new_device() {
        assert!(same_device_target(&oauth(), "other.org").is_none());
        let password = stored(&serde_json::json!({"Matrix": {
            "user_id": "@alice:example.org", "device_id": "D", "access_token": "a",
        }}));
        assert!(same_device_target(&password, "example.org").is_none());
    }

    #[test]
    fn refusal_or_mismatch_new_device() {
        assert!(!tries_a_new_device(&SessionError::Cancelled));
        assert!(!tries_a_new_device(&SessionError::NoBrowser));
        let io = std::io::Error::other("the network went");
        assert!(
            !tries_a_new_device(&SessionError::Io(io)),
            "a transport failure"
        );
        let declined = OAuthError::AuthorizationCode(OAuthAuthorizationCodeError::Cancelled);
        assert!(!tries_a_new_device(&SessionError::OAuth(declined)));
        let declined = OAuthError::AuthorizationCode(OAuthAuthorizationCodeError::Cancelled);
        assert!(!tries_a_new_device(&SessionError::Sdk(
            matrix_sdk::Error::OAuth(Box::new(declined))
        )));
        let other = OAuthError::AuthorizationCode(OAuthAuthorizationCodeError::InvalidState);
        assert!(
            !tries_a_new_device(&SessionError::OAuth(other)),
            "state mismatch not refusal"
        );
        assert!(tries_a_new_device(&SessionError::OAuth(
            OAuthError::SessionMismatch
        )));
        assert!(!tries_a_new_device(&SessionError::NoSession));
        let mismatch = matrix_sdk_base::crypto::store::CryptoStoreError::MismatchedAccount {
            expected: ("@a:h".try_into().expect("an id"), "D".into()),
            got: ("@b:h".try_into().expect("an id"), "D".into()),
        };
        assert!(
            tries_a_new_device(&SessionError::Sdk(matrix_sdk::Error::OlmError(Box::new(
                matrix_sdk_base::crypto::OlmError::Store(mismatch)
            )))),
            "mismatch tries new device"
        );
    }

    #[matrix_sdk_test::async_test]
    async fn test_sign_in_requests_old_device() {
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        server.oauth().mock_server_metadata().ok().mount().await;
        server.oauth().mock_registration().ok().mount().await;
        let client = server.client_builder().unlogged().build().await;
        let (sender, receiver) = tokio::sync::oneshot::channel::<String>();
        let device: OwnedDeviceId = "OLDDEVICE".into();
        let register = Some(crate::matrix::session::login::client_metadata as Register);
        let result = authorize(&client, Some(device), register, false, move |url| {
            let _ = sender.send(url);
            async { false }
        })
        .await;
        assert!(matches!(result, Err(SessionError::NoBrowser)));
        let url = Url::parse(&receiver.await.expect("the page")).expect("a URL");
        let scope = url
            .query_pairs()
            .find(|(key, _)| key == "scope")
            .map(|(_, value)| value.into_owned())
            .expect("a scope");
        assert!(
            scope
                .split(' ')
                .any(|part| part.ends_with(":device:OLDDEVICE")),
            "{scope}"
        );
        let client_id = url.query_pairs().find(|(key, _)| key == "client_id");
        assert_eq!(
            client_id.map(|(_, value)| value.into_owned()).as_deref(),
            Some("test_client_id")
        );
    }
}
