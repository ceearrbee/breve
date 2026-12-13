//! Manager terms (MSC2140). Accepted URLs are kept in account data `m.accepted_terms`, as Element
//! does, so acceptance on one client counts on all.

use matrix_sdk::ruma::events::{AnyGlobalAccountDataEventContent, GlobalAccountDataEventType};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::Client;
use serde_json::{Map, Value};

use super::discovery::{secure_url, Manager};
use super::register::{call, endpoint};
use super::token::Token;
use super::{consented, Consent, Error};

const TERMS: &str = "/_matrix/integrations/v1/terms";
const ACCEPTED_TERMS: &str = "m.accepted_terms";
const FALLBACK_LANGUAGE: &str = "en";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Policy {
    /// Key in the terms document, such as `terms_of_service`.
    pub(crate) id: String,
    pub(crate) version: String,
    pub(crate) name: String,
    pub(crate) url: String,
    /// One URL per language, and accepting one counts for all.
    pub(crate) all_urls: Vec<String>,
}

/// Ordered by key. Text language falls back from `language` to English to the first one, and a
/// policy with no `https` document is dropped.
pub(crate) fn parse_terms(document: &Value, language: &str) -> Vec<Policy> {
    let Some(policies) = document.get("policies").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut ids: Vec<&String> = policies.keys().collect();
    ids.sort();
    ids.into_iter()
        .filter_map(|id| policy(id, policies.get(id)?.as_object()?, language))
        .collect()
}

fn policy(id: &str, entry: &Map<String, Value>, language: &str) -> Option<Policy> {
    let version = entry.get("version").and_then(Value::as_str)?.to_owned();
    let texts: Vec<(&String, String, String)> = entry
        .iter()
        .filter(|(key, _)| key.as_str() != "version")
        .filter_map(|(lang, text)| {
            let url = secure_url(text.get("url")?.as_str()?)?;
            let name = text.get("name").and_then(Value::as_str).unwrap_or(id);
            Some((lang, name.to_owned(), url))
        })
        .collect();
    let chosen = texts
        .iter()
        .find(|(lang, ..)| lang.as_str() == language)
        .or_else(|| {
            texts
                .iter()
                .find(|(lang, ..)| lang.as_str() == FALLBACK_LANGUAGE)
        })
        .or_else(|| texts.first())?;
    Some(Policy {
        id: id.to_owned(),
        version,
        name: chosen.1.clone(),
        url: chosen.2.clone(),
        all_urls: texts.iter().map(|(_, _, url)| url.clone()).collect(),
    })
}

pub(crate) fn pending(policies: &[Policy], accepted: &[String]) -> Vec<Policy> {
    policies
        .iter()
        .filter(|p| !p.all_urls.iter().any(|url| accepted.contains(url)))
        .cloned()
        .collect()
}

/// Malformed content accepts nothing.
pub(crate) fn parse_accepted(content: &Value) -> Vec<String> {
    content
        .get("accepted")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// Keeps other URLs and keys, and no URL appears twice.
pub(crate) fn merge_accepted(content: &Value, urls: &[String]) -> Value {
    let mut object = content.as_object().cloned().unwrap_or_default();
    let mut accepted = parse_accepted(content);
    for url in urls {
        if !accepted.contains(url) {
            accepted.push(url.clone());
        }
    }
    object.insert(
        "accepted".to_owned(),
        Value::Array(accepted.into_iter().map(Value::String).collect()),
    );
    Value::Object(object)
}

fn accept_body(urls: &[String]) -> Value {
    serde_json::json!({ "user_accepts": urls })
}

pub(crate) async fn terms(
    manager: &Manager,
    consent: &Consent,
    language: &str,
) -> Result<Vec<Policy>, Error> {
    consented(manager, consent)?;
    let body = call(manager, &endpoint(manager, TERMS)?, None, None).await?;
    let document: Value = serde_json::from_slice(&body).map_err(|_| Error::Malformed)?;
    Ok(parse_terms(&document, language))
}

async fn accepted_content(client: &Client) -> Result<Value, Error> {
    let raw = client
        .account()
        .fetch_account_data(GlobalAccountDataEventType::from(ACCEPTED_TERMS))
        .await
        .map_err(|error| Error::AccountData(crate::support::net::describe_sdk(&error)))?;
    Ok(raw
        .and_then(|raw| serde_json::from_str(raw.json().get()).ok())
        .unwrap_or_else(|| Value::Object(Map::new())))
}

pub(crate) async fn accepted_terms(client: &Client) -> Result<Vec<String>, Error> {
    Ok(parse_accepted(&accepted_content(client).await?))
}

/// The manager goes first, so account data never records an acceptance the manager refused.
pub(crate) async fn accept(
    client: &Client,
    manager: &Manager,
    consent: &Consent,
    token: &Token,
    urls: &[String],
) -> Result<(), Error> {
    consented(manager, consent)?;
    let body = serde_json::to_vec(&accept_body(urls)).map_err(|_| Error::Malformed)?;
    call(manager, &endpoint(manager, TERMS)?, Some(token), Some(body)).await?;
    // Read just before the write so URLs added by another client survive.
    let merged = merge_accepted(&accepted_content(client).await?, urls);
    let raw: Raw<AnyGlobalAccountDataEventContent> =
        Raw::from_json(serde_json::value::to_raw_value(&merged).map_err(|_| Error::Malformed)?);
    client
        .account()
        .set_account_data_raw(GlobalAccountDataEventType::from(ACCEPTED_TERMS), raw)
        .await
        .map_err(|error| Error::AccountData(crate::support::net::describe_sdk(&error)))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn document() -> Value {
        json!({"policies": {
            "terms_of_service": {
                "version": "2.0",
                "en": {"name": "Terms of Service", "url": "https://im.example/terms-en"},
                "fr": {"name": "Conditions", "url": "https://im.example/terms-fr"},
            },
            "privacy_policy": {
                "version": "1.2",
                "de": {"name": "Datenschutz", "url": "https://im.example/privacy-de"},
            },
        }})
    }

    #[test]
    fn policy_takes_best_language() {
        let fr = parse_terms(&document(), "fr");
        assert_eq!(fr.len(), 2);
        let privacy = &fr[0];
        assert_eq!(privacy.id, "privacy_policy");
        assert_eq!(privacy.url, "https://im.example/privacy-de");
        let terms = &fr[1];
        assert_eq!(terms.version, "2.0");
        assert_eq!(terms.name, "Conditions");
        assert_eq!(terms.all_urls.len(), 2);
        let it = parse_terms(&document(), "it");
        assert_eq!(it[1].url, "https://im.example/terms-en");
    }

    #[test]
    fn malformed_document_gives_no_policy() {
        assert!(parse_terms(&json!({}), "en").is_empty());
        assert!(parse_terms(&json!({"policies": []}), "en").is_empty());
        let bad = json!({"policies": {
            "a": {"en": {"name": "A", "url": "https://a.example"}},
            "b": {"version": "1", "en": {"name": "B", "url": "http://b.example"}},
            "c": {"version": "1", "en": "text"},
            "d": "text",
        }});
        assert!(parse_terms(&bad, "en").is_empty());
    }

    #[test]
    fn policy_without_name_takes_key() {
        let doc =
            json!({"policies": {"tos": {"version": "1", "en": {"url": "https://a.example"}}}});
        assert_eq!(parse_terms(&doc, "en")[0].name, "tos");
    }

    // An acceptance in any language counts.
    #[test]
    fn policy_without_accepted_url_waits() {
        let policies = parse_terms(&document(), "en");
        let waiting = pending(&policies, &[]);
        assert_eq!(waiting.len(), 2);
        let accepted = vec!["https://im.example/terms-fr".to_owned()];
        let waiting = pending(&policies, &accepted);
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].id, "privacy_policy");
    }

    #[test]
    fn accepted_list_reads_strings_only() {
        assert_eq!(
            parse_accepted(&json!({"accepted": ["https://a", 7, null]})),
            ["https://a"]
        );
        assert!(parse_accepted(&json!({"accepted": "https://a"})).is_empty());
        assert!(parse_accepted(&json!([])).is_empty());
    }

    #[test]
    fn merge_adds_accepted_urls() {
        let content = json!({"accepted": ["https://other/terms"], "x.custom": 1});
        let merged = merge_accepted(
            &content,
            &[
                "https://other/terms".to_owned(),
                "https://im/terms".to_owned(),
            ],
        );
        assert_eq!(
            merged,
            json!({"accepted": ["https://other/terms", "https://im/terms"], "x.custom": 1})
        );
        assert_eq!(
            merge_accepted(&json!("broken"), &["https://a".to_owned()]),
            json!({"accepted": ["https://a"]})
        );
    }

    #[test]
    fn acceptance_body_names_addresses() {
        assert_eq!(
            accept_body(&["https://a".to_owned()]),
            json!({"user_accepts": ["https://a"]})
        );
    }
}
