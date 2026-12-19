//! Queries the homeserver's sign-in methods so the form shows only those that work.

use matrix_sdk::ruma::api::client::session::get_login_types::v3::LoginType;
use matrix_sdk::Client;

use super::SessionError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools)]
pub(crate) struct SignInMethods {
    pub password: bool,
    /// OAuth or legacy SSO.
    pub browser: bool,
    pub register: bool,
    // The homeserver lists simplified sliding sync (MSC4186), which the room list needs.
    pub sync: bool,
}

impl SignInMethods {
    /// Homeserver didn't answer: offer everything and let sign-in report the failure.
    pub(crate) const UNKNOWN: Self = Self {
        password: true,
        browser: true,
        register: false,
        sync: true,
    };
}

/// An OAuth homeserver counts as browser sign-in whatever else it lists.
pub(crate) fn methods(oauth: bool, types: &[LoginType]) -> SignInMethods {
    let password = types
        .iter()
        .any(|kind| matches!(kind, LoginType::Password(_)));
    let sso = types.iter().any(|kind| matches!(kind, LoginType::Sso(_)));
    SignInMethods {
        password,
        browser: oauth || sso,
        register: oauth,
        sync: true,
    }
}

/// Only an explicit "no OAuth" answer gives `false`. A failed request is an error, so a brief
/// outage of an OAuth homeserver doesn't fall back to legacy SSO.
pub(crate) async fn has_oauth(client: &Client) -> Result<bool, SessionError> {
    oauth_verdict(client.oauth().server_metadata().await.map(|_| ()))
}

fn oauth_verdict(
    oauth_discovery: Result<(), matrix_sdk::authentication::oauth::error::OAuthDiscoveryError>,
) -> Result<bool, SessionError> {
    use matrix_sdk::authentication::oauth::error::OAuthDiscoveryError;
    match oauth_discovery {
        Ok(()) => Ok(true),
        Err(OAuthDiscoveryError::NotSupported) => Ok(false),
        Err(OAuthDiscoveryError::Http(error)) => Err(SessionError::Http(error)),
        // Unparsable or insecure metadata counts as no OAuth.
        Err(error) => {
            tracing::warn!(%error, "homeserver OAuth metadata unusable");
            Ok(false)
        }
    }
}

pub(crate) async fn probe(homeserver: &str) -> Result<SignInMethods, SessionError> {
    let mut builder = Client::builder().server_name_or_homeserver_url(homeserver);
    if let Some(client) = crate::support::net::sdk_http_client().map_err(SessionError::Proxy)? {
        builder = builder.http_client(client);
    }
    let client = builder.build().await?;
    let oauth = has_oauth(&client).await?;
    let types = client.matrix_auth().get_login_types().await?.flows;
    let supported = client.supported_versions().await?;
    let sync = matrix_sdk::sliding_sync::VersionBuilder::DiscoverUnstable
        .build(Some(&supported))
        .is_ok();
    Ok(SignInMethods {
        sync,
        ..methods(oauth, &types)
    })
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::api::client::session::get_login_types::v3::{
        LoginType, PasswordLoginType, SsoLoginType, TokenLoginType,
    };

    use super::{methods, oauth_verdict};
    use matrix_sdk::authentication::oauth::error::OAuthDiscoveryError;

    #[test]
    fn no_oauth_picks_legacy() {
        assert!(oauth_verdict(Ok(())).unwrap());
        assert!(!oauth_verdict(Err(OAuthDiscoveryError::NotSupported)).unwrap());
        let json = serde_json::from_str::<u8>("x").unwrap_err();
        assert!(!oauth_verdict(Err(OAuthDiscoveryError::Json(json))).unwrap());
        let failed = crate::matrix::media_limiter::fixtures::api_error(
            matrix_sdk::ruma::exports::http::StatusCode::SERVICE_UNAVAILABLE,
            matrix_sdk::ruma::api::error::ErrorKind::Unknown,
            "down",
        );
        let matrix_sdk::Error::Http(http) = failed else {
            panic!("an HTTP error");
        };
        assert!(oauth_verdict(Err(OAuthDiscoveryError::Http(*http))).is_err());
    }

    #[test]
    fn browser_only_offers_no_password() {
        let types = [
            LoginType::Sso(SsoLoginType::default()),
            LoginType::Token(TokenLoginType::default()),
        ];
        let found = methods(true, &types);
        assert!(!found.password);
        assert!(found.browser);
    }

    #[test]
    fn password_homeserver_offers_password_alone() {
        let found = methods(false, &[LoginType::Password(PasswordLoginType::default())]);
        assert!(found.password);
        assert!(!found.browser);
    }

    #[test]
    fn oauth_homeserver_means_browser() {
        assert!(methods(true, &[]).browser);
    }

    // Only OAuth supports `prompt=create`, while password and SSO homeservers use their own page.
    #[test]
    fn oauth_homeserver_offers_account_creation() {
        assert!(methods(true, &[]).register);
        assert!(!methods(false, &[LoginType::Sso(SsoLoginType::default())]).register);
        let unknown = super::SignInMethods::UNKNOWN;
        assert!(!unknown.register);
    }
}
