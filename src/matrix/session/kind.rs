//! Classifies a [`SessionError`] so the login page can say it in plain words instead of
//! showing SDK error text.

use matrix_sdk::ruma::api::error::ErrorKind;

use super::SessionError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FailureKind {
    WrongCredentials,
    Deactivated,
    /// Locked by a homeserver admin (`M_USER_LOCKED`).
    Locked,
    /// Suspended by a homeserver admin (`M_USER_SUSPENDED`).
    Suspended,
    /// The server name or URL names no homeserver, or discovery found none.
    UnknownServer,
    Network,
    ServerDown,
    RateLimited,
    Unsupported,
    Keyring,
    /// No Secret Service on the session bus, or no bus at all.
    NoKeyring,
    /// The saved session could not be read.
    StoredSession,
    Cancelled,
    NoBrowser,
    /// A new login would replace the saved session on this device.
    SavedSessionPresent,
    /// The proxy setting gives no usable client.
    Proxy,
    Other,
}

impl SessionError {
    pub(crate) fn kind(&self) -> FailureKind {
        match self {
            // A request that reached no homeserver is an `Error::Http` too.
            Self::Sdk(matrix_sdk::Error::Http(error)) => http_kind(error),
            Self::Sdk(error) => api_kind(error.client_api_error_kind()),
            Self::Http(error) => http_kind(error),
            Self::Build(error) => build_kind(error),
            Self::OAuth(matrix_sdk::authentication::oauth::OAuthError::Discovery(_)) => {
                FailureKind::Unsupported
            }
            Self::Keyring(error) => keyring_kind(error),
            Self::Decode(_) | Self::Io(_) => FailureKind::StoredSession,
            Self::Cancelled => FailureKind::Cancelled,
            Self::NoBrowser => FailureKind::NoBrowser,
            Self::SavedSessionPresent => FailureKind::SavedSessionPresent,
            Self::Proxy(_) => FailureKind::Proxy,
            _ => FailureKind::Other,
        }
    }
}

fn http_kind(error: &matrix_sdk::HttpError) -> FailureKind {
    if let matrix_sdk::HttpError::Reqwest(inner) = error {
        if inner.is_connect() || inner.is_timeout() {
            return FailureKind::Network;
        }
    }
    if error
        .as_client_api_error()
        .is_some_and(|api| api.status_code.is_server_error())
    {
        return FailureKind::ServerDown;
    }
    api_kind(error.client_api_error_kind())
}

fn build_kind(error: &matrix_sdk::ClientBuildError) -> FailureKind {
    use matrix_sdk::ClientBuildError as E;
    match error {
        E::InvalidServerName | E::AutoDiscovery(_) | E::Url(_) | E::MissingHomeserver => {
            FailureKind::UnknownServer
        }
        E::Http(inner) => http_kind(inner),
        _ => FailureKind::Other,
    }
}

// Only an absent keyring needs a service started, and an unserved Secret portal counts as absent.
#[cfg(unix)]
fn keyring_kind(error: &oo7::Error) -> FailureKind {
    use oo7::ashpd::{Error as A, PortalError};
    use oo7::dbus::{Error as D, ServiceError};
    let bus = match error {
        oo7::Error::DBus(D::ZBus(inner) | D::Service(ServiceError::ZBus(inner))) => Some(inner),
        oo7::Error::File(error) => match &**error {
            oo7::file::Error::Portal(A::Zbus(inner) | A::Portal(PortalError::ZBus(inner))) => {
                Some(inner)
            }
            _ => None,
        },
        oo7::Error::DBus(_) => None,
    };
    if bus.is_some_and(no_service) {
        FailureKind::NoKeyring
    } else {
        FailureKind::Keyring
    }
}

// Breve's own keyring file is never absent.
#[cfg(windows)]
fn keyring_kind(_error: &crate::support::windows_keyring::Error) -> FailureKind {
    FailureKind::Keyring
}

// No bus, or nothing owns the Secret Service name.
#[cfg(unix)]
fn no_service(error: &zbus::Error) -> bool {
    use zbus::fdo::Error as F;
    match error {
        // A service that is slow to start exists.
        zbus::Error::InputOutput(error) => error.kind() != std::io::ErrorKind::TimedOut,
        zbus::Error::Address(_) | zbus::Error::Connection(..) => true,
        zbus::Error::MethodError(name, ..) => matches!(
            name.as_str(),
            "org.freedesktop.DBus.Error.ServiceUnknown"
                | "org.freedesktop.DBus.Error.NameHasNoOwner"
        ),
        zbus::Error::FDO(inner) => {
            matches!(**inner, F::ServiceUnknown(_) | F::NameHasNoOwner(_))
        }
        _ => false,
    }
}

fn api_kind(kind: Option<&ErrorKind>) -> FailureKind {
    match kind {
        Some(
            ErrorKind::Forbidden | ErrorKind::InvalidUsername | ErrorKind::UnknownToken { .. },
        ) => FailureKind::WrongCredentials,
        Some(ErrorKind::UserDeactivated) => FailureKind::Deactivated,
        Some(ErrorKind::UserLocked) => FailureKind::Locked,
        Some(ErrorKind::UserSuspended) => FailureKind::Suspended,
        Some(ErrorKind::LimitExceeded { .. }) => FailureKind::RateLimited,
        Some(ErrorKind::Unrecognized) => FailureKind::Unsupported,
        _ => FailureKind::Other,
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::api::error::ErrorKind;

    use super::{api_kind, FailureKind, SessionError};

    #[test]
    fn refused_password_is_wrong_credentials() {
        assert_eq!(
            api_kind(Some(&ErrorKind::Forbidden)),
            FailureKind::WrongCredentials
        );
        assert_eq!(
            api_kind(Some(&ErrorKind::UserDeactivated)),
            FailureKind::Deactivated
        );
        assert_eq!(
            api_kind(Some(&ErrorKind::Unrecognized)),
            FailureKind::Unsupported
        );
        assert_eq!(api_kind(None), FailureKind::Other);
        assert_eq!(api_kind(Some(&ErrorKind::UserLocked)), FailureKind::Locked);
        assert_eq!(
            api_kind(Some(&ErrorKind::UserSuspended)),
            FailureKind::Suspended
        );
    }

    #[test]
    fn local_failures_have_own_kind() {
        assert_eq!(SessionError::Cancelled.kind(), FailureKind::Cancelled);
        assert_eq!(SessionError::NoBrowser.kind(), FailureKind::NoBrowser);
        assert_eq!(
            SessionError::Proxy("the proxy address is empty".to_owned()).kind(),
            FailureKind::Proxy
        );
        assert_eq!(
            SessionError::SavedSessionPresent.kind(),
            FailureKind::SavedSessionPresent
        );
        let io = std::io::Error::other("gone");
        assert_eq!(SessionError::Io(io).kind(), FailureKind::StoredSession);
        let decode = serde_json::from_str::<u8>("x").expect_err("not a number");
        assert_eq!(
            SessionError::Decode(decode).kind(),
            FailureKind::StoredSession
        );
        let url = url::Url::parse("not a url").expect_err("not a url");
        assert_eq!(
            SessionError::Build(url.into()).kind(),
            FailureKind::UnknownServer
        );
    }

    #[test]
    fn absent_keyring_not_locked() {
        use oo7::dbus::{Error as D, ServiceError};
        let kind = |error: D| SessionError::Keyring(oo7::Error::DBus(error)).kind();
        let no_bus = zbus::Error::Address("no address".into());
        assert_eq!(kind(D::ZBus(no_bus)), FailureKind::NoKeyring);
        let io = zbus::Error::InputOutput(std::sync::Arc::new(std::io::Error::other("refused")));
        assert_eq!(kind(D::ZBus(io)), FailureKind::NoKeyring);
        let refused = zbus::Error::Connection(
            std::sync::Arc::new(std::io::ErrorKind::NotFound.into()),
            Box::new("unix:path=/nowhere".parse().expect("an address")),
        );
        assert_eq!(kind(D::ZBus(refused)), FailureKind::NoKeyring);
        let slow =
            zbus::Error::InputOutput(std::sync::Arc::new(std::io::ErrorKind::TimedOut.into()));
        assert_eq!(kind(D::ZBus(slow)), FailureKind::Keyring, "no answer yet");
        let unknown = zbus::fdo::Error::ServiceUnknown("org.freedesktop.secrets".into());
        assert_eq!(kind(D::ZBus(unknown.into())), FailureKind::NoKeyring);
        let no_owner = zbus::fdo::Error::NameHasNoOwner("org.freedesktop.secrets".into());
        assert_eq!(
            kind(D::Service(ServiceError::ZBus(no_owner.into()))),
            FailureKind::NoKeyring
        );
        assert_eq!(
            kind(D::Service(ServiceError::IsLocked("login".into()))),
            FailureKind::Keyring
        );
        assert_eq!(kind(D::Dismissed), FailureKind::Keyring);
        let denied = zbus::fdo::Error::AccessDenied("no".into());
        assert_eq!(kind(D::ZBus(denied.into())), FailureKind::Keyring);
    }

    // A Secret portal with no service behind it is no keyring.
    #[test]
    fn missing_portal_means_no_keyring() {
        use oo7::ashpd::{Error as A, PortalError};
        let kind = |error: A| SessionError::Keyring(oo7::file::Error::Portal(error).into()).kind();
        let unknown = || zbus::fdo::Error::ServiceUnknown("org.freedesktop.portal.Desktop".into());
        assert_eq!(
            kind(A::Portal(PortalError::ZBus(unknown().into()))),
            FailureKind::NoKeyring
        );
        assert_eq!(kind(A::Zbus(unknown().into())), FailureKind::NoKeyring);
        assert_eq!(
            kind(A::Portal(PortalError::NotAllowed("no".into()))),
            FailureKind::Keyring
        );
    }

    #[tokio::test]
    async fn server_error_is_server_down() {
        use wiremock::{matchers::any, Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
        let client = matrix_sdk::Client::builder()
            .homeserver_url(server.uri())
            .request_config(matrix_sdk::config::RequestConfig::new().disable_retry())
            .server_versions([matrix_sdk::ruma::api::MatrixVersion::V1_1])
            .build()
            .await
            .expect("a client");
        let error = client
            .matrix_auth()
            .get_login_types()
            .await
            .expect_err("503");
        assert_eq!(SessionError::Http(error).kind(), FailureKind::ServerDown);
    }

    #[tokio::test]
    async fn unreachable_request_is_network_failure() {
        let refused = reqwest::Client::new()
            .get("http://127.0.0.1:9")
            .send()
            .await
            .expect_err("nothing listens on the discard port");
        let error = matrix_sdk::Error::Http(Box::new(matrix_sdk::HttpError::Reqwest(refused)));
        assert_eq!(SessionError::Sdk(error).kind(), FailureKind::Network);
    }
}
