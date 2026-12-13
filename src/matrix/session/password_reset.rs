//! Email password reset (`m.login.email.identity` stage of `POST /account/password`). It holds no
//! store and no session.

use matrix_sdk::config::RequestConfig;
use matrix_sdk::ruma::api::client::account::request_password_change_token_via_email;
use matrix_sdk::ruma::api::client::uiaa::{AuthData, AuthFlow, AuthType};
use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::ruma::{ClientSecret, OwnedClientSecret, OwnedSessionId, UInt};
use matrix_sdk::Client;

use super::SessionError;

#[derive(Debug, thiserror::Error)]
pub(crate) enum ResetError {
    #[error("the homeserver doesn't reset passwords by email")]
    NoEmailReset,
    #[error("no account uses this email address")]
    UnknownEmail,
    #[error("the homeserver refuses this email address")]
    EmailDenied,
    #[error("the homeserver says the password is too weak")]
    WeakPassword,
    #[error("the link in the email isn't opened yet")]
    NotVerified,
    #[error("the reset session ended")]
    SessionExpired,
    #[error("the reset failed: {0}")]
    Failed(String),
}

from_panicked!(ResetError, |panicked| Self::Failed(panicked.to_string()));

#[derive(Clone)]
pub(crate) struct PendingReset {
    client: Client,
    secret: OwnedClientSecret,
    sid: OwnedSessionId,
    session: Option<String>,
}

impl std::fmt::Debug for PendingReset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingReset").finish_non_exhaustive()
    }
}

pub(crate) fn offers_email_reset(flows: &[AuthFlow]) -> bool {
    flows
        .iter()
        .any(|flow| flow.stages == [AuthType::EmailIdentity])
}

fn refusal(kind: Option<&ErrorKind>) -> Option<ResetError> {
    match kind? {
        ErrorKind::ThreepidNotFound => Some(ResetError::UnknownEmail),
        ErrorKind::ThreepidDenied => Some(ResetError::EmailDenied),
        ErrorKind::WeakPassword => Some(ResetError::WeakPassword),
        _ => None,
    }
}

fn failed(error: &matrix_sdk::Error) -> ResetError {
    refusal(error.client_api_error_kind()).unwrap_or_else(|| ResetError::Failed(error.to_string()))
}

async fn bare_client(homeserver: &str) -> Result<Client, SessionError> {
    // This makes one attempt, as the SDK default retries a rate limit for minutes.
    let mut builder = Client::builder()
        .server_name_or_homeserver_url(homeserver)
        .request_config(RequestConfig::new().retry_limit(1));
    if let Some(client) = crate::support::net::sdk_http_client().map_err(SessionError::Proxy)? {
        builder = builder.http_client(client);
    }
    Ok(builder.build().await?)
}

/// The first password change request starts the UIAA session and shows whether the server
/// resets by email. [`finish_password_reset`] sets the password.
pub(crate) async fn begin_password_reset(
    homeserver: &str,
    email: &str,
    new_password: &str,
) -> Result<PendingReset, ResetError> {
    let client = bare_client(homeserver)
        .await
        .map_err(|error| ResetError::Failed(error.to_string()))?;
    let session = match client.account().change_password(new_password, None).await {
        // Accepting the change with no proof would let anyone reset any password.
        Ok(_) => return Err(ResetError::NoEmailReset),
        Err(error) => {
            let Some(info) = error.as_uiaa_response() else {
                return Err(failed(&error));
            };
            if !offers_email_reset(&info.flows) {
                return Err(ResetError::NoEmailReset);
            }
            info.session.clone()
        }
    };
    let secret = ClientSecret::new();
    let request = request_password_change_token_via_email::v3::Request::new(
        secret.clone(),
        email.trim().to_owned(),
        UInt::from(1u8),
    );
    let response = client.send(request).await.map_err(|error| {
        let error: matrix_sdk::Error = error.into();
        failed(&error)
    })?;
    Ok(PendingReset {
        client,
        secret,
        sid: response.sid,
        session,
    })
}

pub(crate) async fn finish_password_reset(
    pending: &PendingReset,
    new_password: &str,
) -> Result<(), ResetError> {
    let credentials = serde_json::json!({
        "threepid_creds": { "sid": pending.sid, "client_secret": pending.secret },
    });
    let serde_json::Value::Object(data) = credentials else {
        return Err(ResetError::Failed("no credentials".to_owned()));
    };
    let auth = AuthData::new("m.login.email.identity", pending.session.clone(), data)
        .map_err(|error| ResetError::Failed(error.to_string()))?;
    match pending
        .client
        .account()
        .change_password(new_password, Some(auth))
        .await
    {
        Ok(_) => Ok(()),
        Err(error) => match error.as_uiaa_response() {
            Some(info) => Err(unanswered(
                pending.session.as_deref(),
                info.session.as_deref(),
            )),
            None => Err(failed(&error)),
        },
    }
}

// The same or a missing session ID means the link isn't opened yet. A different one means
// the server dropped ours, and opening the link can't help.
fn unanswered(held: Option<&str>, answered: Option<&str>) -> ResetError {
    match (held, answered) {
        (Some(held), Some(answered)) if answered != held => ResetError::SessionExpired,
        _ => ResetError::NotVerified,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flow(stages: &[AuthType]) -> AuthFlow {
        AuthFlow::new(stages.to_vec())
    }

    #[test]
    fn email_only_flow_offers_reset() {
        assert!(offers_email_reset(&[flow(&[AuthType::EmailIdentity])]));
        assert!(offers_email_reset(&[
            flow(&[AuthType::Password]),
            flow(&[AuthType::EmailIdentity]),
        ]));
        assert!(!offers_email_reset(&[]));
        assert!(!offers_email_reset(&[flow(&[AuthType::Password])]));
        assert!(!offers_email_reset(&[flow(&[
            AuthType::EmailIdentity,
            AuthType::Msisdn
        ])]));
    }

    #[test]
    fn repeat_reset_waits_for_link() {
        assert!(matches!(
            unanswered(Some("s1"), Some("s1")),
            ResetError::NotVerified
        ));
        assert!(matches!(unanswered(None, None), ResetError::NotVerified));
        assert!(matches!(
            unanswered(None, Some("new")),
            ResetError::NotVerified
        ));
    }

    #[test]
    fn other_session_means_first_ended() {
        assert!(matches!(
            unanswered(Some("s1"), Some("s2")),
            ResetError::SessionExpired
        ));
    }

    #[test]
    fn reset_without_session_waits() {
        assert!(matches!(
            unanswered(Some("s1"), None),
            ResetError::NotVerified
        ));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn failing_server_is_asked_once() {
        use wiremock::matchers::{method, path};
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(method("GET"))
            .and(path("/_matrix/client/versions"))
            .respond_with(
                wiremock::ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({ "versions": ["v1.11"] })),
            )
            .mount(&server)
            .await;
        wiremock::Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/account/password"))
            .respond_with(wiremock::ResponseTemplate::new(502))
            .expect(1)
            .mount(&server)
            .await;
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            begin_password_reset(&server.uri(), "dana@example.org", "new"),
        )
        .await
        .expect("one try ends the call");
        assert!(matches!(result, Err(ResetError::Failed(_))));
    }

    #[test]
    fn server_refusal_has_own_error() {
        assert!(matches!(
            refusal(Some(&ErrorKind::ThreepidNotFound)),
            Some(ResetError::UnknownEmail)
        ));
        assert!(matches!(
            refusal(Some(&ErrorKind::ThreepidDenied)),
            Some(ResetError::EmailDenied)
        ));
        assert!(matches!(
            refusal(Some(&ErrorKind::WeakPassword)),
            Some(ResetError::WeakPassword)
        ));
        assert!(refusal(Some(&ErrorKind::Forbidden)).is_none());
        assert!(refusal(None).is_none());
    }

    #[test]
    fn email_stage_carries_session_credentials() {
        let data = serde_json::json!({
            "threepid_creds": { "sid": "s1", "client_secret": "secret" },
        });
        let serde_json::Value::Object(data) = data else {
            panic!("an object");
        };
        let auth = AuthData::new("m.login.email.identity", Some("sess".to_owned()), data)
            .expect("the stage reads");
        assert!(matches!(auth, AuthData::EmailIdentity(_)));
        assert_eq!(auth.session(), Some("sess"));
    }
}
