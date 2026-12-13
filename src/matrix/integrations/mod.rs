//! Integration manager client. A manager is a third party, so each function that sends to one
//! requires a [`Consent`]. Tokens never reach the log.

pub(crate) mod discovery;
pub(crate) mod register;
pub(crate) mod terms;
pub(crate) mod token;
pub(crate) mod ui_url;
#[cfg(any(test, feature = "web-embed"))]
pub(crate) mod widget_url;

use discovery::Manager;

/// No variant holds a URL or a token.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Error {
    #[error(transparent)]
    Stopped(#[from] crate::support::runtime::Panicked),
    #[error("the integration manager's address is not secure")]
    Insecure,
    #[error("the homeserver gave no OpenID token: {0}")]
    OpenId(String),
    #[error("the integration manager refused the token")]
    Unauthorized,
    #[error("the user hasn't accepted the integration manager's terms")]
    TermsNotSigned,
    #[error("the integration manager failed: {0}")]
    Request(String),
    #[error("the integration manager's answer can't be read")]
    Malformed,
    #[error("failed to read or write the account data: {0}")]
    AccountData(String),
    #[error("the keyring failed: {0}")]
    Keyring(String),
}

/// Stored as `user|api_url`. A user ID never contains `|`.
pub(crate) fn consent_key(user: &str, api_url: &str) -> String {
    format!("{user}|{api_url}")
}

/// Only [`Consent::given`] makes one, so no request goes out before consent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Consent {
    user: String,
    api_url: String,
}

impl Consent {
    /// `Some` if `consents` (stored [`consent_key`]s) holds the key for this user and manager.
    pub(crate) fn given(manager: &Manager, user: &str, consents: &[String]) -> Option<Self> {
        let key = consent_key(user, &manager.api_url);
        consents.contains(&key).then(|| Self {
            user: user.to_owned(),
            api_url: manager.api_url.clone(),
        })
    }

    fn covers(&self, manager: &Manager) -> bool {
        self.api_url == manager.api_url
    }

    pub(crate) fn user(&self) -> &str {
        &self.user
    }
}

fn consented(manager: &Manager, consent: &Consent) -> Result<(), Error> {
    if consent.covers(manager) {
        Ok(())
    } else {
        Err(Error::Request("no consent for this manager".to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manager(api: &str) -> Manager {
        Manager {
            api_url: api.to_owned(),
            ui_url: api.to_owned(),
            home: false,
        }
    }

    const ME: &str = "@me:example.org";

    #[test]
    fn consent_counts_for_manager_only() {
        let a = manager("https://a.example/api");
        let b = manager("https://b.example/api");
        assert_eq!(Consent::given(&a, ME, &[]), None);
        let list = vec![consent_key(ME, "https://a.example/api")];
        let consent = Consent::given(&a, ME, &list).expect("a consent for a");
        assert_eq!(consent.user(), ME);
        assert!(consented(&a, &consent).is_ok());
        assert!(consented(&b, &consent).is_err());
        assert_eq!(Consent::given(&b, ME, &list), None);
    }

    // An entry with no account (from an older build) counts for none.
    #[test]
    fn consent_counts_for_account_only() {
        let a = manager("https://a.example/api");
        let list = vec![
            consent_key(ME, "https://a.example/api"),
            "https://a.example/api".to_owned(),
        ];
        assert!(Consent::given(&a, ME, &list).is_some());
        assert_eq!(Consent::given(&a, "@other:example.org", &list), None);
        assert_eq!(Consent::given(&a, "", &list[1..]), None);
        assert_eq!(
            consent_key(ME, "https://a.example/api"),
            "@me:example.org|https://a.example/api"
        );
    }
}
