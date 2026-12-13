//! Finds the user's integration manager from account data `m.widgets` first, then `m.integrations`
//! in `.well-known` (MSC1957). Both come from the homeserver, so no consent is needed here.

use matrix_sdk::ruma::events::GlobalAccountDataEventType;
use matrix_sdk::Client;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Manager {
    pub(crate) api_url: String,
    pub(crate) ui_url: String,
    /// The API is on the homeserver's host or server name, so requests may reach private hosts (a
    /// LAN manager).
    pub(crate) home: bool,
}

const USER_WIDGETS: &str = "m.widgets";
const MANAGER_WIDGET: &str = "m.integration_manager";

/// Strips a trailing `/` and returns `None` unless the URL is `https` with a host.
pub(super) fn secure_url(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url.trim()).ok()?;
    let ok = parsed.scheme() == "https"
        && parsed.host_str().is_some_and(|host| !host.is_empty())
        && parsed.username().is_empty()
        && parsed.password().is_none();
    ok.then(|| url.trim().trim_end_matches('/').to_owned())
}

/// The consent names the API host and the manager page receives the token. Both must match.
/// Element's default manager (`scalar.vector.im`) uses one host for both.
pub(super) fn same_host(a: &str, b: &str) -> bool {
    let origin = |url: &str| {
        url::Url::parse(url)
            .ok()
            .and_then(|url| Some((url.host_str()?.to_owned(), url.port_or_known_default())))
    };
    matches!((origin(a), origin(b)), (Some(a), Some(b)) if a == b)
}

// A missing UI URL defaults to the API URL. A non-`https` URL, or a UI host different from the
// API host, rejects the manager.
fn manager(api_url: Option<&str>, ui_url: Option<&str>) -> Option<Manager> {
    let api_url = secure_url(api_url?)?;
    let ui_url = match ui_url {
        Some(ui) => secure_url(ui)?,
        None => api_url.clone(),
    };
    same_host(&api_url, &ui_url).then_some(Manager {
        api_url,
        ui_url,
        home: false,
    })
}

pub(super) fn from_well_known(document: &Value) -> Vec<Manager> {
    document
        .get("m.integrations")
        .and_then(|integrations| integrations.get("managers"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            manager(
                entry.get("api_url").and_then(Value::as_str),
                entry.get("ui_url").and_then(Value::as_str),
            )
        })
        .collect()
}

pub(super) fn from_user_widgets(content: &Value) -> Vec<Manager> {
    let Some(widgets) = content.as_object() else {
        return Vec::new();
    };
    let mut ids: Vec<&String> = widgets.keys().collect();
    ids.sort();
    ids.into_iter()
        .filter_map(|id| widgets.get(id)?.get("content"))
        .filter(|content| content.get("type").and_then(Value::as_str) == Some(MANAGER_WIDGET))
        .filter_map(|content| {
            let api = content
                .get("data")
                .and_then(|data| data.get("api_url"))
                .and_then(Value::as_str);
            // Element needs both URLs for a user-set manager.
            let ui = content.get("url").and_then(Value::as_str)?;
            manager(api, Some(ui))
        })
        .collect()
}

pub(super) fn choose(user: Vec<Manager>, homeserver: Vec<Manager>) -> Option<Manager> {
    user.into_iter().chain(homeserver).next()
}

// Lower-cased host without a trailing dot, or an IP literal.
fn host_key(url: &url::Url) -> Option<String> {
    match url.host()? {
        url::Host::Domain(name) => Some(name.trim_end_matches('.').to_ascii_lowercase()),
        url::Host::Ipv4(ip) => Some(ip.to_string()),
        url::Host::Ipv6(ip) => Some(ip.to_string()),
    }
}

/// Ignores the port. A homeserver often serves on both 8448 and 443.
pub(super) fn on_home_host(api_url: &str, homeserver: &url::Url, server_name: &str) -> bool {
    let Some(api) = url::Url::parse(api_url).ok().as_ref().and_then(host_key) else {
        return false;
    };
    let server = url::Url::parse(&format!("https://{server_name}"))
        .ok()
        .as_ref()
        .and_then(host_key);
    host_key(homeserver).as_ref() == Some(&api) || server.as_ref() == Some(&api)
}

fn well_known_url(server_name: &str) -> String {
    format!("https://{server_name}/.well-known/matrix/client")
}

/// `None` if there is no manager or nothing is readable. Failures are logged without a URL.
pub(crate) async fn discover(client: &Client) -> Option<Manager> {
    let user = match client
        .account()
        .fetch_account_data(GlobalAccountDataEventType::from(USER_WIDGETS))
        .await
    {
        Ok(Some(raw)) => serde_json::from_str::<Value>(raw.json().get())
            .map(|content| from_user_widgets(&content))
            .unwrap_or_default(),
        Ok(None) => Vec::new(),
        Err(error) => {
            let error = crate::support::net::describe_sdk(&error);
            tracing::warn!(%error, "failed to read account widgets");
            Vec::new()
        }
    };
    let server = client.user_id()?.server_name().to_owned();
    let at_home = |mut manager: Manager| {
        manager.home = on_home_host(&manager.api_url, &client.homeserver(), server.as_str());
        manager
    };
    if !user.is_empty() || crate::settings::NO_WELL_KNOWN_LOOKUP.get() {
        return choose(user, Vec::new()).map(at_home);
    }
    let homeserver =
        match crate::support::net::get_text(&well_known_url(server.as_str()), |r| r).await {
            Ok(text) => serde_json::from_str::<Value>(&text)
                .map(|document| from_well_known(&document))
                .unwrap_or_default(),
            Err(error) => {
                tracing::info!(%error, "homeserver names no integration manager");
                Vec::new()
            }
        };
    choose(user, homeserver).map(at_home)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn well_known_names_managers() {
        let document = json!({
            "m.homeserver": {"base_url": "https://hs.example"},
            "m.integrations": {"managers": [
                {"api_url": "https://im.example/api/", "ui_url": "https://im.example/ui"},
                {"api_url": "https://other.example"},
            ]},
        });
        assert_eq!(
            from_well_known(&document),
            vec![
                Manager {
                    api_url: "https://im.example/api".to_owned(),
                    ui_url: "https://im.example/ui".to_owned(),
                    home: false,
                },
                Manager {
                    api_url: "https://other.example".to_owned(),
                    ui_url: "https://other.example".to_owned(),
                    home: false,
                },
            ]
        );
    }

    #[test]
    fn bad_document_gives_none() {
        assert!(from_well_known(&json!({})).is_empty());
        assert!(from_well_known(&json!("text")).is_empty());
        assert!(from_well_known(&json!({"m.integrations": []})).is_empty());
        assert!(from_well_known(&json!({"m.integrations": {"managers": {}}})).is_empty());
        assert!(from_well_known(&json!({"m.integrations": {"managers": [
            {"ui_url": "https://im.example"},
            {"api_url": 7},
            "text",
        ]}}))
        .is_empty());
    }

    #[test]
    fn insecure_address_is_refused() {
        let document = json!({"m.integrations": {"managers": [
            {"api_url": "http://im.example"},
            {"api_url": "https://im.example", "ui_url": "http://im.example/ui"},
            {"api_url": "not an address"},
            {"api_url": "https://user:pw@im.example"},
            {"api_url": "javascript:alert(1)"},
        ]}});
        assert!(from_well_known(&document).is_empty());
        assert_eq!(
            secure_url(" https://a.example// ").as_deref(),
            Some("https://a.example")
        );
    }

    #[test]
    fn widgets_of_user_name_manager() {
        let content = json!({
            "b": {"content": {"type": "m.integration_manager", "url": "https://b.example/ui",
                              "data": {"api_url": "https://b.example/api"}}},
            "a": {"content": {"type": "m.integration_manager", "url": "https://a.example/ui",
                              "data": {"api_url": "https://a.example/api"}}},
            "c": {"content": {"type": "m.custom", "url": "https://c.example",
                              "data": {"api_url": "https://c.example"}}},
            "d": {"content": {"type": "m.integration_manager", "url": "https://d.example"}},
            "e": {"content": {"type": "m.integration_manager",
                              "data": {"api_url": "https://e.example"}}},
            "f": {"content": {"type": "m.integration_manager", "url": "http://f.example",
                              "data": {"api_url": "https://f.example"}}},
        });
        let managers = from_user_widgets(&content);
        assert_eq!(
            managers
                .iter()
                .map(|m| m.api_url.as_str())
                .collect::<Vec<_>>(),
            ["https://a.example/api", "https://b.example/api"]
        );
        assert!(from_user_widgets(&json!([])).is_empty());
        assert!(from_user_widgets(&json!({"x": "text"})).is_empty());
    }

    // The token must go only to the host the consent names.
    #[test]
    fn other_host_ui_url_refused() {
        let document = json!({"m.integrations": {"managers": [
            {"api_url": "https://im.example/api", "ui_url": "https://evil.example/ui"},
            {"api_url": "https://im.example/api", "ui_url": "https://ui.im.example/"},
            {"api_url": "https://im.example/api", "ui_url": "https://im.example:8443/"},
            {"api_url": "https://scalar.vector.im/api", "ui_url": "https://scalar.vector.im/"},
        ]}});
        assert_eq!(
            from_well_known(&document),
            vec![Manager {
                api_url: "https://scalar.vector.im/api".to_owned(),
                ui_url: "https://scalar.vector.im".to_owned(),
                home: false,
            }]
        );
        let widgets = json!({"a": {"content": {"type": "m.integration_manager",
            "url": "https://evil.example/ui", "data": {"api_url": "https://im.example/api"}}}});
        assert!(from_user_widgets(&widgets).is_empty());
        assert!(same_host(
            "https://IM.example/a",
            "https://im.example:443/b"
        ));
        assert!(!same_host("https://im.example", "not an address"));
    }

    #[test]
    fn choice_of_user_wins() {
        let user = Manager {
            api_url: "https://mine.example".to_owned(),
            ui_url: "https://mine.example".to_owned(),
            home: false,
        };
        let server = Manager {
            api_url: "https://hs.example".to_owned(),
            ui_url: "https://hs.example".to_owned(),
            home: false,
        };
        assert_eq!(choose(vec![user.clone()], vec![server.clone()]), Some(user));
        assert_eq!(choose(Vec::new(), vec![server.clone()]), Some(server));
        assert_eq!(choose(Vec::new(), Vec::new()), None);
    }

    // Case, port and a trailing dot don't matter, but a different host, a subdomain or an
    // unparsable URL never matches.
    #[test]
    fn homeserver_host_manager_is_home() {
        let homeserver = url::Url::parse("https://matrix.lan:8448/").expect("an address");
        let home = |api: &str| on_home_host(api, &homeserver, "example.lan");
        assert!(home("https://matrix.lan/im"));
        assert!(home("https://MATRIX.lan.:443/im"));
        assert!(home("https://example.lan/im"));
        assert!(!home("https://im.matrix.lan/im"));
        assert!(!home("https://192.168.1.5/im"));
        assert!(!home("not an address"));
        let literal = url::Url::parse("https://[fd00::5]:8448").expect("an address");
        assert!(on_home_host(
            "https://[fd00::5]/im",
            &literal,
            "[fd00::5]:8448"
        ));
        assert!(!on_home_host(
            "https://[fd00::6]/im",
            &literal,
            "[fd00::5]:8448"
        ));
    }

    #[test]
    fn well_known_uses_server_name() {
        assert_eq!(
            well_known_url("example.org"),
            "https://example.org/.well-known/matrix/client"
        );
    }
}
