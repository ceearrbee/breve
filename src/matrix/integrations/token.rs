//! Manager token, kept in the keyring per account and API URL. `Debug` never prints the text.

use super::Error;

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Token(String);

impl Token {
    pub(crate) fn new(token: String) -> Self {
        Self(token)
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Token(..)")
    }
}

const KEYRING_TYPE: &str = "integration-manager-token";
const KEYRING_LABEL: &str = "Breve integration manager token";

// With no `api_url` the attributes match every token of `user`.
fn attributes<'a>(
    user: &'a str,
    api_url: Option<&'a str>,
) -> std::collections::HashMap<&'a str, &'a str> {
    let mut attributes = std::collections::HashMap::from([
        ("application", crate::config::APP_ID),
        ("type", KEYRING_TYPE),
        ("user", user),
    ]);
    if let Some(api_url) = api_url {
        attributes.insert("manager", api_url);
    }
    attributes
}

/// Run on the tokio runtime.
pub(crate) async fn load(user: &str, api_url: &str) -> Result<Option<Token>, Error> {
    let keyring = crate::profile::keyring::open().await.map_err(fail)?;
    let items = crate::profile::keyring::search(
        &keyring,
        attributes(user, Some(api_url)),
        crate::profile::keyring::Scope::Own,
    )
    .await
    .map_err(fail)?;
    let Some(item) = items.first() else {
        return Ok(None);
    };
    let secret = item.secret().await.map_err(fail)?;
    Ok(usable(&String::from_utf8_lossy(&secret)))
}

/// Run on the tokio runtime.
pub(crate) async fn save(user: &str, api_url: &str, token: &Token) -> Result<(), Error> {
    let keyring = crate::profile::keyring::open().await.map_err(fail)?;
    crate::profile::keyring::store(
        &keyring,
        KEYRING_LABEL,
        attributes(user, Some(api_url)),
        token.expose().as_bytes(),
        crate::profile::keyring::Scope::Own,
    )
    .await
    .map_err(fail)
}

/// Run on the tokio runtime.
pub(crate) async fn forget(user: &str, api_url: &str) -> Result<(), Error> {
    let keyring = crate::profile::keyring::open().await.map_err(fail)?;
    crate::profile::keyring::delete(
        &keyring,
        attributes(user, Some(api_url)),
        crate::profile::keyring::Scope::Own,
    )
    .await
    .map_err(fail)
}

/// Called at sign-out, and it runs on the tokio runtime.
pub(crate) async fn forget_account(user: &str) -> Result<(), Error> {
    let keyring = crate::profile::keyring::open().await.map_err(fail)?;
    crate::profile::keyring::delete(
        &keyring,
        attributes(user, None),
        crate::profile::keyring::Scope::Own,
    )
    .await
    .map_err(fail)
}

fn fail(error: impl std::fmt::Display) -> Error {
    Error::Keyring(error.to_string())
}

fn usable(text: &str) -> Option<Token> {
    let text = text.trim();
    (!text.is_empty()).then(|| Token::new(text.to_owned()))
}

// Keyed by `super::consent_key`.
#[cfg(test)]
type Tokens = std::collections::BTreeMap<String, String>;

#[cfg(test)]
fn with_token(mut tokens: Tokens, user: &str, api_url: &str, token: Option<&Token>) -> Tokens {
    let key = super::consent_key(user, api_url);
    match token {
        Some(token) => tokens.insert(key, token.expose().to_owned()),
        None => tokens.remove(&key),
    };
    tokens
}

#[cfg(test)]
fn without_account(mut tokens: Tokens, user: &str) -> Tokens {
    let prefix = super::consent_key(user, "");
    tokens.retain(|key, _| !key.starts_with(&prefix));
    tokens
}

#[cfg(test)]
fn token_in(tokens: &Tokens, user: &str, api_url: &str) -> Option<Token> {
    tokens
        .get(&super::consent_key(user, api_url))
        .and_then(|text| usable(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "@me:example.org";

    #[test]
    fn token_hidden_in_debug() {
        let token = Token::new("secret-value".to_owned());
        assert_eq!(format!("{token:?}"), "Token(..)");
        assert!(!format!("{:?}", Some(&token)).contains("secret"));
    }

    #[test]
    fn blank_text_is_no_token() {
        assert_eq!(usable(" \n"), None);
        assert_eq!(
            usable(" t ").map(|t| t.expose().to_owned()).as_deref(),
            Some("t")
        );
    }

    #[test]
    fn tokens_of_other_managers_stay() {
        let a = Token::new("a".to_owned());
        let b = Token::new("b".to_owned());
        let tokens = with_token(Tokens::new(), ME, "https://a", Some(&a));
        let tokens = with_token(tokens, ME, "https://b", Some(&b));
        let tokens = with_token(tokens, ME, "https://a", Some(&b));
        assert_eq!(token_in(&tokens, ME, "https://a"), Some(b.clone()));
        let tokens = with_token(tokens, ME, "https://a", None);
        assert_eq!(tokens.len(), 1);
        assert_eq!(token_in(&tokens, ME, "https://b"), Some(b));
    }

    #[test]
    fn token_belongs_to_its_account() {
        let a = Token::new("a".to_owned());
        let tokens = with_token(Tokens::new(), ME, "https://a", Some(&a));
        assert_eq!(token_in(&tokens, "@other:example.org", "https://a"), None);
        assert_eq!(token_in(&tokens, ME, "https://a"), Some(a));
        let tokens = with_token(tokens, "@other:example.org", "https://a", None);
        assert_eq!(tokens.len(), 1);
    }

    // Must not remove tokens of another account whose user ID starts with the same text.
    #[test]
    fn sign_out_forgets_account_tokens() {
        let t = Token::new("t".to_owned());
        let tokens = with_token(Tokens::new(), ME, "https://a", Some(&t));
        let tokens = with_token(tokens, ME, "https://b", Some(&t));
        let tokens = with_token(tokens, "@me:example.org.evil", "https://a", Some(&t));
        let tokens = with_token(tokens, "@other:example.org", "https://a", Some(&t));
        let left = without_account(tokens, ME);
        assert_eq!(left.len(), 2);
        assert_eq!(token_in(&left, ME, "https://a"), None);
        assert!(token_in(&left, "@me:example.org.evil", "https://a").is_some());
        assert!(token_in(&left, "@other:example.org", "https://a").is_some());
        assert!(without_account(Tokens::new(), ME).is_empty());
    }

    #[test]
    fn keyring_item_names_account() {
        let one = attributes(ME, Some("https://a"));
        assert_eq!(one.get("user"), Some(&ME));
        assert_eq!(one.get("manager"), Some(&"https://a"));
        let all = attributes(ME, None);
        assert_eq!(all.get("user"), Some(&ME));
        assert!(!all.contains_key("manager"));
    }
}
