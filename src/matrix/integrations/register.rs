//! Registers with a manager (MSC1961) by exchanging a homeserver `OpenID` token for a manager
//! token, which the keyring keeps per API URL.

use matrix_sdk::ruma::api::client::account::request_openid_token;
use matrix_sdk::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::discovery::Manager;
use super::token::{self, Token};
use super::{consented, Consent, Error};

const MAX_RESPONSE_BYTES: usize = 1024 * 1024;

const REGISTER: &str = "/_matrix/integrations/v1/account/register";
const ACCOUNT: &str = "/_matrix/integrations/v1/account";

#[derive(Debug, Serialize)]
pub(super) struct RegisterBody {
    pub(super) access_token: String,
    pub(super) token_type: String,
    pub(super) matrix_server_name: String,
    pub(super) expires_in: u64,
}

// Old Scalar names the token `scalar_token`.
#[derive(Debug, Deserialize)]
struct RegisterResponse {
    token: Option<String>,
    scalar_token: Option<String>,
}

pub(super) fn endpoint(manager: &Manager, path: &str) -> Result<String, Error> {
    let base = super::discovery::secure_url(&manager.api_url).ok_or(Error::Insecure)?;
    Ok(format!("{base}{path}"))
}

pub(super) fn parse_token(body: &[u8]) -> Result<Token, Error> {
    let answer: RegisterResponse = serde_json::from_slice(body).map_err(|_| Error::Malformed)?;
    answer
        .token
        .or(answer.scalar_token)
        .filter(|token| !token.trim().is_empty())
        .map(Token::new)
        .ok_or(Error::Malformed)
}

/// `M_TERMS_NOT_SIGNED` means terms first. A 401 or 403 means the token was refused.
pub(super) fn refusal(status: u16, body: &[u8]) -> Error {
    let code = serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|v| v.get("errcode").and_then(Value::as_str).map(str::to_owned));
    match (status, code.as_deref()) {
        (_, Some("M_TERMS_NOT_SIGNED")) => Error::TermsNotSigned,
        (401 | 403, _) => Error::Unauthorized,
        _ => Error::Request(format!("the manager refused the request ({status})")),
    }
}

/// `body` is JSON for a POST and `None` makes a GET. Success returns bytes.
/// A manager away from the homeserver host can't reach private addresses.
pub(super) async fn call(
    manager: &Manager,
    url: &str,
    token: Option<&Token>,
    body: Option<Vec<u8>>,
) -> Result<Vec<u8>, Error> {
    use crate::support::net;

    net::secure(url).map_err(|_| Error::Insecure)?;
    // Don't follow redirects. A 307 or 308 could forward the OpenID token to another host.
    let client = if manager.home {
        net::client_without_redirects()
    } else {
        net::public_client_without_redirects(url).await
    }
    .map_err(Error::Request)?;
    let mut request = match body {
        Some(body) => client
            .post(url)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body),
        None => client.get(url),
    };
    if let Some(token) = token {
        request = request.bearer_auth(token.expose());
    }
    let response = request
        .send()
        .await
        .map_err(|error| Error::Request(net::describe(&error)))?;
    let status = response.status();
    let bytes = net::read_capped(response, MAX_RESPONSE_BYTES)
        .await
        .map_err(Error::Request)?;
    if status.is_success() {
        Ok(bytes)
    } else {
        Err(refusal(status.as_u16(), &bytes))
    }
}

pub(crate) async fn register(
    client: &Client,
    manager: &Manager,
    consent: &Consent,
) -> Result<Token, Error> {
    consented(manager, consent)?;
    let url = endpoint(manager, REGISTER)?;
    let user_id = client
        .user_id()
        .ok_or_else(|| Error::OpenId("no session".to_owned()))?
        .to_owned();
    if user_id.as_str() != consent.user() {
        return Err(Error::Request("no consent for this account".to_owned()));
    }
    let openid = client
        .send(request_openid_token::v3::Request::new(user_id))
        .await
        .map_err(|error| Error::OpenId(crate::support::net::describe_http(&error)))?;
    let body = RegisterBody {
        access_token: openid.access_token,
        token_type: openid.token_type.as_str().to_owned(),
        matrix_server_name: openid.matrix_server_name.to_string(),
        expires_in: openid.expires_in.as_secs(),
    };
    let body = serde_json::to_vec(&body).map_err(|_| Error::Malformed)?;
    let token = parse_token(&call(manager, &url, None, Some(body)).await?)?;
    token::save(consent.user(), &manager.api_url, &token).await?;
    Ok(token)
}

/// A missing or different user ID in the `GET /account` answer means another account's token.
pub(super) fn account_is(body: &[u8], user: &str) -> bool {
    serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|v| v.get("user_id").and_then(Value::as_str).map(str::to_owned))
        .is_some_and(|id| id == user)
}

/// `Ok(false)` if the manager refused the token or names another account, and the caller then
/// forgets it and registers again.
pub(crate) async fn check(
    manager: &Manager,
    consent: &Consent,
    token: &Token,
) -> Result<bool, Error> {
    consented(manager, consent)?;
    match call(manager, &endpoint(manager, ACCOUNT)?, Some(token), None).await {
        Ok(body) => Ok(account_is(&body, consent.user())),
        Err(Error::Unauthorized) => Ok(false),
        Err(error) => Err(error),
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

    #[test]
    fn endpoint_is_under_api_address() {
        assert_eq!(
            endpoint(&manager("https://im.example/api/"), REGISTER).as_deref(),
            Ok("https://im.example/api/_matrix/integrations/v1/account/register")
        );
        assert_eq!(
            endpoint(&manager("https://im.example"), ACCOUNT).as_deref(),
            Ok("https://im.example/_matrix/integrations/v1/account")
        );
    }

    #[test]
    fn insecure_api_makes_no_endpoint() {
        assert_eq!(
            endpoint(&manager("http://im.example"), REGISTER),
            Err(Error::Insecure)
        );
        assert_eq!(endpoint(&manager("nothing"), ACCOUNT), Err(Error::Insecure));
    }

    #[test]
    fn answer_gives_token() {
        let token = parse_token(br#"{"token":"abc"}"#).expect("a token");
        assert_eq!(token.expose(), "abc");
        let token = parse_token(br#"{"scalar_token":"old"}"#).expect("a token");
        assert_eq!(token.expose(), "old");
    }

    #[test]
    fn tokenless_answer_is_malformed() {
        assert_eq!(parse_token(b"{}").map(|_| ()), Err(Error::Malformed));
        assert_eq!(
            parse_token(br#"{"token":"  "}"#).map(|_| ()),
            Err(Error::Malformed)
        );
        assert_eq!(parse_token(b"<html>").map(|_| ()), Err(Error::Malformed));
        assert_eq!(
            parse_token(br#"{"token":7}"#).map(|_| ()),
            Err(Error::Malformed)
        );
    }

    #[test]
    fn redirect_is_refusal() {
        for status in [301, 302, 307, 308] {
            assert_eq!(
                refusal(status, b""),
                Error::Request(format!("the manager refused the request ({status})"))
            );
        }
    }

    // The terms code wins over the status. Other statuses keep only their code.
    #[test]
    fn refusal_is_typed() {
        let terms = br#"{"errcode":"M_TERMS_NOT_SIGNED","error":"sign"}"#;
        assert_eq!(refusal(403, terms), Error::TermsNotSigned);
        assert_eq!(refusal(401, b""), Error::Unauthorized);
        assert_eq!(
            refusal(403, br#"{"errcode":"M_FORBIDDEN"}"#),
            Error::Unauthorized
        );
        assert_eq!(
            refusal(500, b"secret text"),
            Error::Request("the manager refused the request (500)".to_owned())
        );
    }

    #[test]
    fn registration_body_has_openid_fields() {
        let body = RegisterBody {
            access_token: "o".to_owned(),
            token_type: "Bearer".to_owned(),
            matrix_server_name: "example.org".to_owned(),
            expires_in: 3600,
        };
        assert_eq!(
            serde_json::to_value(&body).expect("json"),
            serde_json::json!({
                "access_token": "o",
                "token_type": "Bearer",
                "matrix_server_name": "example.org",
                "expires_in": 3600,
            })
        );
    }

    #[test]
    fn account_answer_names_account() {
        let me = "@me:example.org";
        assert!(account_is(br#"{"user_id":"@me:example.org"}"#, me));
        assert!(!account_is(br#"{"user_id":"@other:example.org"}"#, me));
        assert!(!account_is(b"{}", me));
        assert!(!account_is(br#"{"user_id":7}"#, me));
        assert!(!account_is(b"<html>", me));
    }

    #[tokio::test]
    async fn no_check_without_consent() {
        let a = manager("https://a.example");
        let b = manager("https://b.example");
        let consent = Consent::given(
            &b,
            "@me:example.org",
            &[super::super::consent_key(
                "@me:example.org",
                "https://b.example",
            )],
        )
        .expect("consent");
        let token = Token::new("t".to_owned());
        assert!(check(&a, &consent, &token).await.is_err());
    }
}
