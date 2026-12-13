//! Reads a homeserver's support contact (MSC1929) from `/.well-known/matrix/support` on its name.
//! The name comes from another user's room alias: no private address, no redirect, at most 64 KiB.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use crate::domain::directory::contact::SupportContact;

// Maximum bytes read from the file.
const BUDGET: usize = 64 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);

type Kept = HashMap<String, Option<SupportContact>>;

/// Each answer, failures too, is kept for the session.
static KEPT: LazyLock<Mutex<Kept>> = LazyLock::new(Mutex::default);

/// One fetch at a time, so two opens of the same host send one request.
static FETCH: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(tokio::sync::Mutex::default);

pub(crate) async fn support_contact(server: &str) -> Option<SupportContact> {
    let host = host_of(server)?;
    if let Some(known) = crate::support::locks::lock(&KEPT).get(&host) {
        return known.clone();
    }
    let _turn = FETCH.lock().await;
    if let Some(known) = crate::support::locks::lock(&KEPT).get(&host) {
        return known.clone();
    }
    let url = url_for(&host);
    let answer = match crate::support::net::public_client_without_redirects(&url).await {
        Ok(client) => fetch(client, &url, TIMEOUT).await,
        Err(error) => {
            tracing::debug!(%error, "support file not requested");
            None
        }
    };
    crate::support::locks::lock(&KEPT).insert(host, answer.clone());
    answer
}

// Lowercase host without port. `None` for a name with a path, user part or space.
fn host_of(server: &str) -> Option<String> {
    let server = matrix_sdk::ruma::ServerName::parse(server.trim()).ok()?;
    Some(server.host().to_ascii_lowercase())
}

fn url_for(host: &str) -> String {
    format!("https://{host}/.well-known/matrix/support")
}

// A non-success status, a slow or large answer, or an unparsable body gives `None`.
async fn fetch(client: &reqwest::Client, url: &str, timeout: Duration) -> Option<SupportContact> {
    let response = client.get(url).timeout(timeout).send().await;
    let response = match response.and_then(reqwest::Response::error_for_status) {
        Ok(response) => response,
        Err(error) => {
            tracing::debug!(error = %crate::support::net::describe(&error), "no support file");
            return None;
        }
    };
    let body = crate::support::net::read_capped(response, BUDGET)
        .await
        .ok()?;
    SupportContact::parse(std::str::from_utf8(&body).ok()?)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::{fetch, host_of, support_contact, url_for, BUDGET};

    async fn served(template: ResponseTemplate) -> (MockServer, String) {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/.well-known/matrix/support"))
            .respond_with(template)
            .mount(&server)
            .await;
        let url = format!("{}/.well-known/matrix/support", server.uri());
        (server, url)
    }

    fn plain() -> reqwest::Client {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("a client")
    }

    #[test]
    fn host_drops_port_rejects_bad() {
        assert_eq!(host_of("Example.org:8448").as_deref(), Some("example.org"));
        assert_eq!(host_of("[::1]:8448").as_deref(), Some("[::1]"));
        assert_eq!(host_of("a b"), None);
        assert_eq!(host_of("hs/path"), None);
        assert_eq!(host_of(""), None);
    }

    #[test]
    fn address_is_always_https() {
        assert_eq!(
            url_for("example.org"),
            "https://example.org/.well-known/matrix/support"
        );
    }

    #[tokio::test]
    async fn valid_file_is_read() {
        let (_server, url) = served(ResponseTemplate::new(200).set_body_json(json!({
            "contacts": [{"matrix_id": "@admin:example.org", "role": "m.role.admin"}]
        })))
        .await;
        let contact = fetch(&plain(), &url, Duration::from_secs(5))
            .await
            .expect("a contact");
        assert_eq!(
            contact.entries[0].matrix_id.as_deref(),
            Some("@admin:example.org")
        );
    }

    #[tokio::test]
    async fn bad_response_fetch_gives_none() {
        for template in [
            ResponseTemplate::new(404),
            ResponseTemplate::new(302).insert_header("location", "https://elsewhere.org/support"),
            ResponseTemplate::new(200).set_body_string("<html>not json</html>"),
            ResponseTemplate::new(200).set_body_string("{\"contacts\": [{\"matrix_id\": "),
        ] {
            let (_server, url) = served(template).await;
            assert_eq!(fetch(&plain(), &url, Duration::from_secs(5)).await, None);
        }
    }

    #[tokio::test]
    async fn body_over_budget_is_none() {
        let padding = "x".repeat(BUDGET + 1024);
        let body = format!(r#"{{"support_page": "https://hs.org", "pad": "{padding}"}}"#);
        let (_server, url) = served(ResponseTemplate::new(200).set_body_string(body)).await;
        assert_eq!(fetch(&plain(), &url, Duration::from_secs(5)).await, None);
    }

    #[tokio::test]
    async fn slow_answer_is_none() {
        let (_server, url) = served(
            ResponseTemplate::new(200)
                .set_body_json(json!({"support_page": "https://hs.org"}))
                .set_delay(Duration::from_millis(800)),
        )
        .await;
        assert_eq!(
            fetch(&plain(), &url, Duration::from_millis(100)).await,
            None
        );
    }

    #[tokio::test]
    async fn private_host_skipped_failure_kept() {
        assert_eq!(support_contact("127.0.0.1").await, None);
        assert_eq!(support_contact("192.168.1.1:8448").await, None);
        assert_eq!(support_contact("not a server").await, None);
        assert!(crate::support::locks::lock(&super::KEPT).contains_key("127.0.0.1"));
    }
}
