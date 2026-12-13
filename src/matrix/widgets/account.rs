//! Account widgets in `m.widgets` account data, keyed by widget ID. A write sends the whole event
//! back after reading the homeserver. The SDK store lags until sync.

use std::collections::HashSet;

use matrix_sdk::ruma::events::{AnyGlobalAccountDataEventContent, GlobalAccountDataEventType};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::Client;
use serde_json::{Map, Value};

use super::parse::{changed_content, parse_widget, RoomWidget};

const ACCOUNT_TYPE: &str = "m.widgets";
const ENTRY_TYPE: &str = "m.widget";
const STICKER_PICKER_TYPE: &str = "m.stickerpicker";

/// A widget of the account that shows in every room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AccountWidget {
    pub widget: RoomWidget,
}

#[cfg(test)]
impl AccountWidget {
    pub(crate) fn is_sticker_picker(&self) -> bool {
        is_sticker_picker(&self.widget)
    }
}

pub(crate) fn is_sticker_picker(widget: &RoomWidget) -> bool {
    widget.widget_type == STICKER_PICKER_TYPE
}

/// Skips malformed, other-type and removed entries and sorts the rest by name.
pub(crate) fn parse_account_widgets(content: &Value) -> Vec<AccountWidget> {
    let Some(entries) = content.as_object() else {
        return Vec::new();
    };
    let mut out: Vec<AccountWidget> = entries
        .iter()
        .filter_map(|(id, entry)| {
            let entry_type = entry.get("type").and_then(Value::as_str);
            if entry_type.is_some_and(|t| t != ENTRY_TYPE) {
                return None;
            }
            let sender = entry.get("sender").and_then(Value::as_str);
            let widget = parse_widget(id, sender, None, entry.get("content")?)?;
            Some(AccountWidget { widget })
        })
        .collect();
    out.sort_by_cached_key(|item| item.widget.name.to_lowercase());
    out
}

/// Other entries and keys stay. A change keeps the entry's `data` and unknown keys.
pub(crate) fn with_widget(
    raw: Value,
    id: &str,
    url: &str,
    name: &str,
    widget_type: &str,
    sender: &str,
) -> Value {
    let mut root = into_object(raw);
    let mut entry = root.remove(id).map(into_object).unwrap_or_default();
    let content = changed_content(entry.get("content"), id, url, name, widget_type, sender);
    entry.insert("content".into(), content);
    entry.insert("sender".into(), sender.into());
    entry.insert("state_key".into(), id.into());
    entry.insert("type".into(), ENTRY_TYPE.into());
    entry.insert("id".into(), id.into());
    root.insert(id.to_owned(), Value::Object(entry));
    Value::Object(root)
}

pub(crate) fn without_widget(raw: Value, id: &str) -> Value {
    let mut root = into_object(raw);
    root.remove(id);
    Value::Object(root)
}

fn into_object(raw: Value) -> Map<String, Value> {
    match raw {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

// User IDs whose store lags behind a write from this app in this session.
static AHEAD: crate::support::session_scope::Scoped<HashSet<String>> =
    crate::support::session_scope::Scoped::new(HashSet::new);

fn ahead() -> std::sync::MutexGuard<'static, HashSet<String>> {
    AHEAD.lock()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Store,
    Homeserver,
}

fn source(stored: bool, written: bool) -> Source {
    if stored && !written {
        Source::Store
    } else {
        Source::Homeserver
    }
}

/// Reads the store, else the homeserver. After our own write, it reads the homeserver until the
/// store holds the same content. A failed read is an error, never an empty list.
pub(crate) async fn load_account_widgets(client: &Client) -> Result<Vec<AccountWidget>, String> {
    let user = client.user_id().map(ToString::to_string);
    let written = user.as_ref().is_some_and(|user| ahead().contains(user));
    let stored = client
        .account()
        .account_data_raw(account_type())
        .await
        .map_err(|error| crate::domain::error_text::Failure::from(error).to_string())?
        .and_then(|raw| serde_json::from_str::<Value>(raw.json().get()).ok());
    let content = match (source(stored.is_some(), written), stored) {
        (Source::Store, Some(stored)) => stored,
        (_, stored) => {
            let fresh = fetch_fresh(client).await.map_err(|failure| failure.text)?;
            if written && stored.as_ref() == Some(&fresh) {
                if let Some(user) = &user {
                    ahead().remove(user);
                }
            }
            fresh
        }
    };
    Ok(parse_account_widgets(&content))
}

pub(crate) async fn save_account_widget(
    client: &Client,
    id: &str,
    url: &str,
    name: &str,
    widget_type: &str,
) -> Result<(), crate::domain::error_text::Failure> {
    let sender = client
        .user_id()
        .ok_or_else(|| crate::domain::error_text::Failure::text("no session"))?
        .to_string();
    let _turn = super::lock::hold(super::lock::account_key(&sender)).await;
    let current = fetch_fresh(client).await?;
    write(
        client,
        with_widget(current, id, url, name, widget_type, &sender),
    )
    .await
}

pub(crate) async fn remove_account_widget(
    client: &Client,
    id: &str,
) -> Result<(), crate::domain::error_text::Failure> {
    let user = client
        .user_id()
        .ok_or_else(|| crate::domain::error_text::Failure::text("no session"))?
        .to_string();
    let _turn = super::lock::hold(super::lock::account_key(&user)).await;
    let current = fetch_fresh(client).await?;
    write(client, without_widget(current, id)).await
}

fn account_type() -> GlobalAccountDataEventType {
    GlobalAccountDataEventType::from(ACCOUNT_TYPE)
}

// Fetched: the store can lag behind another device's write. No event gives an empty object.
async fn fetch_fresh(client: &Client) -> Result<Value, crate::domain::error_text::Failure> {
    let raw = client.account().fetch_account_data(account_type()).await?;
    match raw {
        Some(raw) => Ok(serde_json::from_str(raw.json().get())?),
        None => Ok(Value::Object(Map::new())),
    }
}

async fn write(client: &Client, content: Value) -> Result<(), crate::domain::error_text::Failure> {
    let raw: Raw<AnyGlobalAccountDataEventContent> = Raw::new(&content)?.cast_unchecked();
    client
        .account()
        .set_account_data_raw(account_type(), raw)
        .await?;
    if let Some(user) = client.user_id() {
        ahead().insert(user.to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const BOARD_URL: &str = "https://board.example.org/";
    const PICKER_URL: &str = "https://stickers.example.org/";

    fn entry(widget_type: &str, url: &str, name: &str) -> Value {
        json!({
            "content": { "type": widget_type, "url": url, "name": name, "data": {} },
            "sender": "@alice:example.org",
            "state_key": "x",
            "type": "m.widget",
            "id": "x",
        })
    }

    #[test]
    fn bad_content_lists_nothing() {
        assert!(parse_account_widgets(&json!({})).is_empty());
        assert!(parse_account_widgets(&Value::Null).is_empty());
        assert!(parse_account_widgets(&json!([1, 2])).is_empty());
    }

    #[test]
    fn malformed_foreign_entries_skipped() {
        let content = json!({
            "text": "no",
            "no_content": { "type": "m.widget" },
            "no_url": { "type": "m.widget", "content": { "name": "x" } },
            "removed": { "type": "m.widget", "content": {} },
            "foreign": { "type": "m.other", "content": { "url": BOARD_URL } },
            "": entry("m.custom", BOARD_URL, "Empty id"),
            "board": entry("m.custom", BOARD_URL, "Board"),
        });
        let widgets = parse_account_widgets(&content);
        assert_eq!(widgets.len(), 1);
        assert_eq!(widgets[0].widget.state_key, "board");
        assert_eq!(widgets[0].widget.name, "Board");
        assert_eq!(
            widgets[0].widget.sender.as_deref(),
            Some("@alice:example.org")
        );
        assert!(!widgets[0].is_sticker_picker());
    }

    #[test]
    fn sticker_picker_is_recognized() {
        let content = json!({
            "picker": entry("m.stickerpicker", PICKER_URL, "Stickers"),
            "board": entry("m.custom", BOARD_URL, "Board"),
        });
        let widgets = parse_account_widgets(&content);
        let pickers: Vec<_> = widgets.iter().filter(|w| w.is_sticker_picker()).collect();
        assert_eq!(pickers.len(), 1);
        assert_eq!(pickers[0].widget.state_key, "picker");
    }

    #[test]
    fn id_comes_from_key() {
        let mut item = entry("m.custom", BOARD_URL, "Board");
        item["content"]["id"] = json!("spoofed");
        let widgets = parse_account_widgets(&json!({ "real": item }));
        assert_eq!(widgets[0].widget.state_key, "real");
    }

    #[test]
    fn add_leaves_other_entries_alone() {
        let raw = json!({
            "picker": entry("m.stickerpicker", PICKER_URL, "Stickers"),
            "odd": 5,
        });
        let out = with_widget(
            raw.clone(),
            "board",
            BOARD_URL,
            "Board",
            "m.custom",
            "@me:example.org",
        );
        assert_eq!(out["picker"], raw["picker"]);
        assert_eq!(out["odd"], 5);
        assert_eq!(out["board"]["type"], "m.widget");
        assert_eq!(out["board"]["state_key"], "board");
        assert_eq!(out["board"]["id"], "board");
        assert_eq!(out["board"]["sender"], "@me:example.org");
        assert_eq!(out["board"]["content"]["url"], BOARD_URL);
        assert_eq!(parse_account_widgets(&out).len(), 2);
    }

    #[test]
    fn change_rewrites_url_and_name_only() {
        let mut old = entry("m.custom", BOARD_URL, "Board");
        old["content"]["data"] = json!({ "theme": "dark" });
        old["content"]["extra"] = json!(1);
        old["origin"] = json!("kept");
        let out = with_widget(
            json!({ "board": old }),
            "board",
            PICKER_URL,
            "Board 2",
            "m.custom",
            "@me:example.org",
        );
        let content = &out["board"]["content"];
        assert_eq!(content["url"], PICKER_URL);
        assert_eq!(content["name"], "Board 2");
        assert_eq!(content["data"], json!({ "theme": "dark" }));
        assert_eq!(content["extra"], 1);
        assert_eq!(out["board"]["origin"], "kept");
        assert_eq!(out["board"]["state_key"], "board");
    }

    #[test]
    fn bad_content_add_starts_empty() {
        let out = with_widget(
            Value::Null,
            "w",
            BOARD_URL,
            "Board",
            "m.custom",
            "@me:example.org",
        );
        assert_eq!(out.as_object().map(Map::len), Some(1));
    }

    #[test]
    fn remove_drops_only_named_widget() {
        let raw = json!({
            "picker": entry("m.stickerpicker", PICKER_URL, "Stickers"),
            "board": entry("m.custom", BOARD_URL, "Board"),
            "odd": 5,
        });
        let out = without_widget(raw.clone(), "board");
        assert!(out.get("board").is_none());
        assert_eq!(out["picker"], raw["picker"]);
        assert_eq!(out["odd"], 5);
        assert_eq!(without_widget(raw.clone(), "missing"), raw);
        assert_eq!(without_widget(Value::Null, "x"), json!({}));
    }

    #[matrix_sdk_test::async_test]
    async fn test_save_merges_into_existing_widgets() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use wiremock::matchers::{method, path_regex};
        use wiremock::{Mock, ResponseTemplate};

        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let path = r"/user/[^/]+/account_data/m\.widgets$";
        let picker = entry("m.stickerpicker", PICKER_URL, "Stickers");
        Mock::given(method("GET"))
            .and(path_regex(path))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "picker": picker })))
            .expect(1)
            .mount(server.server())
            .await;
        Mock::given(method("PUT"))
            .and(path_regex(path))
            .and(move |request: &wiremock::Request| {
                let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
                body["picker"]["content"]["url"] == PICKER_URL
                    && body["board"]["content"]["url"] == BOARD_URL
            })
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(server.server())
            .await;

        save_account_widget(&client, "board", BOARD_URL, "Board", "m.custom")
            .await
            .expect("the account data goes out");
    }

    #[test]
    fn store_serves_until_own_write() {
        assert_eq!(source(true, false), Source::Store);
        assert_eq!(source(true, true), Source::Homeserver);
        assert_eq!(source(false, false), Source::Homeserver);
        assert_eq!(source(false, true), Source::Homeserver);
    }

    // The SDK stores our write only after sync. The list after a save must read the homeserver.
    #[matrix_sdk_test::async_test]
    async fn test_list_after_save_has_widget() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use wiremock::matchers::{method, path_regex};
        use wiremock::{Mock, ResponseTemplate};

        crate::support::session_scope::end();
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let picker = entry("m.stickerpicker", PICKER_URL, "Stickers");
        let board = entry("m.custom", BOARD_URL, "Board");
        let stored = json!({ "type": ACCOUNT_TYPE, "content": { "picker": picker } });
        server
            .mock_sync()
            .ok_and_run(&client, move |builder| {
                builder.add_custom_global_account_data(stored);
            })
            .await;
        assert_eq!(
            load_account_widgets(&client).await.map(|w| w.len()),
            Ok(1),
            "store serves first read"
        );
        let path = r"/user/[^/]+/account_data/m\.widgets$";
        Mock::given(method("GET"))
            .and(path_regex(path))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "picker": picker })))
            .up_to_n_times(1)
            .mount(server.server())
            .await;
        Mock::given(method("GET"))
            .and(path_regex(path))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "picker": picker, "board": board })),
            )
            .mount(server.server())
            .await;
        Mock::given(method("PUT"))
            .and(path_regex(path))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .mount(server.server())
            .await;

        save_account_widget(&client, "board", BOARD_URL, "Board", "m.custom")
            .await
            .expect("the account data goes out");
        let widgets = load_account_widgets(&client)
            .await
            .expect("the homeserver answers");
        assert!(widgets.iter().any(|w| w.widget.state_key == "board"));
        crate::support::session_scope::end();
    }

    #[matrix_sdk_test::async_test]
    async fn test_failed_read_sends_nothing() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use wiremock::matchers::{method, path_regex};
        use wiremock::{Mock, ResponseTemplate};

        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let path = r"/user/[^/]+/account_data/m\.widgets$";
        Mock::given(method("GET"))
            .and(path_regex(path))
            .respond_with(ResponseTemplate::new(500))
            .mount(server.server())
            .await;
        Mock::given(method("PUT"))
            .and(path_regex(path))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(0)
            .mount(server.server())
            .await;

        assert!(remove_account_widget(&client, "board").await.is_err());
    }
}
