//! Third-party IDs of the account. An email gets a link from the homeserver, and a phone gets a
//! code for its `submit_url`. The add then asks for the password.

use matrix_sdk::ruma::thirdparty::Medium;
use matrix_sdk::ruma::{ClientSecret, OwnedClientSecret, OwnedSessionId, UInt};
use matrix_sdk::Client;

use super::sessions::{auth_data, confirm_for, Confirm, Proof};
use crate::domain::error_text::Failure;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Threepid {
    pub(crate) medium: Medium,
    pub(crate) address: String,
}

impl Threepid {
    pub(crate) fn is_email(&self) -> bool {
        self.medium == Medium::Email
    }
}

/// The client secret Breve made and the session ID the homeserver gave go with the add. A phone
/// check also holds the `submit_url` that takes the SMS code.
#[derive(Clone, Debug)]
pub(crate) struct ContactCheck {
    secret: OwnedClientSecret,
    sid: OwnedSessionId,
    phone: bool,
    submit_url: Option<String>,
}

impl ContactCheck {
    pub(crate) fn is_phone(&self) -> bool {
        self.phone
    }

    /// True if the user types the SMS code into Breve. Without a `submit_url` the SMS says how to
    /// confirm.
    pub(crate) fn takes_code(&self) -> bool {
        self.submit_url.is_some()
    }
}

pub(crate) async fn list_threepids(client: &Client) -> Result<Vec<Threepid>, Failure> {
    let response = client.account().get_3pids().await.map_err(Failure::from)?;
    Ok(response
        .threepids
        .into_iter()
        .map(|threepid| Threepid {
            medium: threepid.medium,
            address: threepid.address,
        })
        .collect())
}

pub(crate) async fn remove_threepid(client: &Client, contact: &Threepid) -> Result<(), Failure> {
    client
        .account()
        .delete_3pid(&contact.address, contact.medium.clone(), None)
        .await
        .map(|_| ())
        .map_err(Failure::from)
}

pub(crate) async fn send_email_check(
    client: &Client,
    email: &str,
) -> Result<ContactCheck, Failure> {
    let secret = ClientSecret::new();
    let response = client
        .account()
        .request_3pid_email_token(&secret, email.trim(), UInt::from(1u8))
        .await
        .map_err(Failure::from)?;
    Ok(ContactCheck {
        secret,
        sid: response.sid,
        phone: false,
        submit_url: None,
    })
}

/// The form a homeserver parses without a country: `+`, then 6 to 15 digits, the first not 0.
/// Spaces, dots, dashes and brackets go, and so does a trunk zero written "(0)".
pub(crate) fn phone_number(text: &str) -> Option<String> {
    let kept: String = text
        .replacen("(0)", "", 1)
        .chars()
        .filter(|c| {
            !c.is_whitespace() && !matches!(c, '.' | '-' | '\u{2010}' | '\u{2011}' | '(' | ')')
        })
        .collect();
    let digits = kept.strip_prefix('+')?;
    ((6..=15).contains(&digits.len())
        && digits.bytes().all(|b| b.is_ascii_digit())
        && !digits.starts_with('0'))
    .then(|| format!("+{digits}"))
}

/// `number` is in [`phone_number`] form. `country` is a two-letter code, and with the `+` form it
/// is only a hint. A `submit_url` must be secure.
pub(crate) async fn send_phone_check(
    client: &Client,
    country: &str,
    number: &str,
) -> Result<ContactCheck, Failure> {
    let secret = ClientSecret::new();
    let response = client
        .account()
        .request_3pid_msisdn_token(&secret, country, number, UInt::from(1u8))
        .await
        .map_err(Failure::from)?;
    if let Some(url) = &response.submit_url {
        crate::support::net::secure(url).map_err(Failure::text)?;
    }
    Ok(ContactCheck {
        secret,
        sid: response.sid,
        phone: true,
        submit_url: response.submit_url,
    })
}

/// `Ok(false)` is a wrong code.
pub(crate) async fn submit_phone_code(
    client: &Client,
    check: &ContactCheck,
    code: &str,
) -> Result<bool, Failure> {
    use crate::support::net;
    let Some(url) = check.submit_url.as_deref() else {
        return Err(Failure::text("no submit_url"));
    };
    let body = serde_json::json!({
        "sid": check.sid,
        "client_secret": check.secret,
        "token": code.trim(),
    });
    // No redirect: the body holds the secret of the check. A host other than the homeserver
    // reaches no private address.
    let target = url::Url::parse(url).map_err(|_| Failure::text("a submit_url that is no URL"))?;
    let home = client.homeserver().host_str() == target.host_str();
    let http = if home {
        net::client_without_redirects()
    } else {
        net::public_client_without_redirects(url).await
    }
    .map_err(Failure::text)?;
    let response = http
        .post(url)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(body.to_string())
        .send()
        .await
        .map_err(|error| Failure::text(net::describe(&error)))?;
    let status = response.status().as_u16();
    let bytes = net::read_capped(response, 64 * 1024)
        .await
        .map_err(Failure::text)?;
    parse_code_response(status, &bytes)
}

// `success`, or `M_THREEPID_AUTH_FAILED` for a wrong code.
fn parse_code_response(status: u16, bytes: &[u8]) -> Result<bool, Failure> {
    let answer: serde_json::Value = serde_json::from_slice(bytes).unwrap_or_default();
    if (200..300).contains(&status) {
        return Ok(answer["success"].as_bool().unwrap_or(false));
    }
    let code = answer["errcode"].as_str().unwrap_or_default();
    if code == "M_THREEPID_AUTH_FAILED" {
        return Ok(false);
    }
    Err(Failure::text(format!("{code} ({status})")))
}

/// Tries the add with no proof. Before the link in the email is opened, the homeserver answers
/// `M_THREEPID_AUTH_FAILED`.
pub(crate) async fn begin_add(client: &Client, check: &ContactCheck) -> Result<Confirm, Failure> {
    let Err(error) = client
        .account()
        .add_3pid(&check.secret, &check.sid, None)
        .await
    else {
        return Ok(Confirm::Done);
    };
    match error.as_uiaa_response() {
        Some(info) => Ok(confirm_for(client, info)),
        None => Err(Failure::from(error)),
    }
}

pub(crate) async fn finish_add(
    client: &Client,
    check: &ContactCheck,
    proof: Proof,
) -> Result<(), Failure> {
    client
        .account()
        .add_3pid(&check.secret, &check.sid, Some(auth_data(client, proof)))
        .await
        .map(|_| ())
        .map_err(Failure::from)
}

pub(crate) fn link_not_opened(failure: &Failure) -> bool {
    failure.text.contains("M_THREEPID_AUTH_FAILED")
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum WaitAgain {
    Link,
    Text,
}

pub(crate) fn wait_again(check: &ContactCheck, failure: &Failure) -> Option<WaitAgain> {
    if !link_not_opened(failure) {
        return None;
    }
    match (check.is_phone(), check.takes_code()) {
        (false, _) => Some(WaitAgain::Link),
        (true, false) => Some(WaitAgain::Text),
        // The code went in already. A second wait gets the same answer.
        (true, true) => None,
    }
}

#[cfg(test)]
#[path = "threepid_tests.rs"]
mod tests;
