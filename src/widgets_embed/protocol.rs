//! Pure widget bridge rules (page scripts, origin filter, message sorting). No GTK, no SDK.

use serde_json::Value;
use url::Url;

pub(crate) const HANDLER: &str = "breveWidget";

/// Script world that holds the handler. Page scripts and frames run in the page world and can't
/// reach it.
#[cfg(feature = "web-embed")]
pub(crate) const WORLD: &str = "breve-widget";

// DOM event that carries a widget API message from the page world to Breve's world. Only a script
// that can reach the top window (the widget, or a frame of its origin) can send it.
const EVENT: &str = "breve-widget-message";

/// Largest accepted widget message, in bytes of JSON text. Valid requests fit well below it. A
/// Matrix event holds at most 64 KiB.
pub(crate) const MESSAGE_CAP: usize = 1024 * 1024;

/// Top-frame document-start script. It forwards widget API posts as JSON on `EVENT`, passes other
/// posts through, and defines `__breveDeliver` to post replies with the page's origin. Rust
/// enforces `MESSAGE_CAP`. The page can send the event itself, and the script's size check only
/// answers early.
pub(crate) fn page_script() -> String {
    format!(
        r#"(function () {{
  "use strict";
  if (window.top !== window) return;
  var origin = window.location.origin;
  var post = window.postMessage.bind(window);
  var dispatch = window.dispatchEvent.bind(window);
  var Custom = window.CustomEvent;
  var encoder = new window.TextEncoder();
  var isApi = function (m) {{
    return m !== null && typeof m === "object" &&
      (m.api === "fromWidget" || m.api === "toWidget");
  }};
  window.postMessage = function (message, target, transfer) {{
    if (!isApi(message)) return post(message, target, transfer);
    var text;
    try {{ text = JSON.stringify(message); }} catch (e) {{ return; }}
    if (text.length > {MESSAGE_CAP} / 3 &&
        encoder.encode(text).length > {MESSAGE_CAP}) {{
      if (message.api === "fromWidget" && !("response" in message)) {{
        var reply = Object.assign({{}}, message,
          {{ response: {{ error: {{ message: "The message is too large." }} }} }});
        dispatch(new MessageEvent("message",
          {{ data: reply, origin: origin, source: window }}));
      }}
      return;
    }}
    dispatch(new Custom("{EVENT}", {{ detail: text }}));
  }};
  Object.defineProperty(window, "__breveDeliver", {{
    value: function (json) {{
      var data;
      try {{ data = JSON.parse(json); }} catch (e) {{ return; }}
      window.dispatchEvent(new MessageEvent("message",
        {{ data: data, origin: origin, source: window }}));
    }},
    writable: false,
    configurable: false
  }});
}})();"#
    )
}

/// Document-start script for the top frame, run in `WORLD`. It passes the text of each `EVENT` on
/// the top window to the handler. A frame of another origin can't send that event and has no
/// handler in its world.
pub(crate) fn bridge_script() -> String {
    format!(
        r#"(function () {{
  "use strict";
  if (window.top !== window) return;
  var handler = window.webkit.messageHandlers.{HANDLER};
  window.addEventListener("{EVENT}", function (event) {{
    if (typeof event.detail !== "string") return;
    try {{ handler.postMessage(event.detail); }} catch (e) {{}}
  }});
}})();"#
    )
}

/// Call that delivers `message` to the page. The message goes in as a JSON string literal and
/// can't run as code.
pub(crate) fn deliver_call(message: &str) -> String {
    let literal = serde_json::to_string(message).unwrap_or_else(|_| "\"\"".to_owned());
    format!("window.__breveDeliver && window.__breveDeliver({literal});")
}

/// Compares scheme, host and port. A missing or unparsable `page` is never the same origin.
pub(crate) fn same_origin(widget: &Url, page: Option<&str>) -> bool {
    let Some(page) = page.and_then(|page| Url::parse(page).ok()) else {
        return false;
    };
    let origin = widget.origin();
    origin.is_tuple() && origin == page.origin()
}

/// `WebKit` pattern limiting the bridge scripts to the widget's scheme and host. Patterns carry no
/// port. Other ports of the host get the scripts, and `same_origin` drops their messages. Only
/// `http` and `https` URLs with a host get a pattern.
pub(crate) fn origin_pattern(widget: &Url) -> Option<String> {
    let host = widget.host_str().filter(|host| !host.is_empty())?;
    matches!(widget.scheme(), "https" | "http").then(|| format!("{}://{host}/*", widget.scheme()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Inbound {
    Forward(String),
    /// `OpenID` request, held for the user's consent.
    Openid(String),
    /// `m.sticker` from the picker. The SDK driver has no such action; Breve answers it and sends
    /// the sticker itself.
    Sticker(String),
    Drop,
}

/// Sorts a page message. The SDK reads `fromWidget` as a request and `toWidget` as an answer. A
/// `fromWidget` with a `response` and a `toWidget` without one are dropped, and `get_openid` is
/// held. The forwarded text is reserialized to keep duplicate keys from changing the action.
pub(crate) fn inbound(message: &str) -> Inbound {
    if message.len() > MESSAGE_CAP {
        tracing::debug!(bytes = message.len(), "widget message over cap dropped");
        return Inbound::Drop;
    }
    let Ok(value) = serde_json::from_str::<Value>(message) else {
        return Inbound::Drop;
    };
    let Some(object) = value.as_object() else {
        return Inbound::Drop;
    };
    let answer = object.contains_key("response");
    let action = match (object.get("api").and_then(Value::as_str), answer) {
        (Some("fromWidget"), false) => object.get("action").and_then(Value::as_str),
        (Some("toWidget"), true) => None,
        _ => return Inbound::Drop,
    };
    let Ok(text) = serde_json::to_string(&value) else {
        return Inbound::Drop;
    };
    match action {
        Some("get_openid") => Inbound::Openid(text),
        Some("m.sticker") => Inbound::Sticker(text),
        _ => Inbound::Forward(text),
    }
}

/// `OpenID` requests of one driver waiting on the user, asked one question at a time.
#[derive(Debug, Default)]
pub(crate) struct OpenidQueue {
    asking: bool,
    waiting: Vec<String>,
}

impl OpenidQueue {
    /// True if this request opens the question.
    pub(crate) fn hold(&mut self, request: String) -> bool {
        self.waiting.push(request);
        !std::mem::replace(&mut self.asking, true)
    }

    /// Ends the question and returns the held requests in order. The next request opens a new
    /// question.
    pub(crate) fn release_held(&mut self) -> Vec<String> {
        self.asking = false;
        std::mem::take(&mut self.waiting)
    }
}

/// Sticker from the picker. `info` is the raw image info object.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Picked {
    pub(crate) body: String,
    pub(crate) url: String,
    pub(crate) info: Value,
}

/// Reads the sticker of an `m.sticker` request. `data.content` holds `url`, `info` and maybe
/// `body`. Without a body, `data.description` or `data.name` names it. Only an `mxc://` URL counts.
pub(crate) fn sticker_of(message: &str) -> Option<Picked> {
    let value = serde_json::from_str::<Value>(message).ok()?;
    let data = value.get("data")?;
    let content = data.get("content")?;
    let url = content.get("url")?.as_str()?;
    if !url.starts_with("mxc://") {
        return None;
    }
    let text = |value: Option<&Value>| {
        value
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    let body = text(content.get("body"))
        .or_else(|| text(data.get("description")))
        .or_else(|| text(data.get("name")))
        .unwrap_or_else(|| "Sticker".to_owned());
    let info = content
        .get("info")
        .filter(|info| info.is_object())
        .cloned()
        .unwrap_or_else(|| Value::Object(serde_json::Map::new()));
    Some(Picked {
        body,
        url: url.to_owned(),
        info,
    })
}

pub(crate) fn reply(message: &str, response: Value) -> Option<String> {
    let mut value = serde_json::from_str::<Value>(message).ok()?;
    let object = value.as_object_mut()?;
    object.insert("response".to_owned(), response);
    serde_json::to_string(&value).ok()
}

/// Reply to an `OpenID` request the user didn't allow, with `response: {"state": "blocked"}`.
pub(crate) fn openid_blocked_reply(message: &str) -> Option<String> {
    let mut value = serde_json::from_str::<Value>(message).ok()?;
    let object = value.as_object_mut()?;
    object.insert(
        "response".to_owned(),
        serde_json::json!({ "state": "blocked" }),
    );
    serde_json::to_string(&value).ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Load {
    Started,
    Redirected,
    /// A new document replaces the old one (first load, reload or navigation).
    Committed,
    Finished,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Driver {
    Keep,
    /// Stop the old document's driver and make a new one, which waits.
    Renew,
    /// Start the waiting driver, or do nothing when none is waiting.
    Start,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OnLoad {
    /// Stop the load when the main frame left the widget's origin.
    pub(crate) leave: bool,
    /// Open the URL in the browser when the load left and a user gesture started it. A script with
    /// no gesture opens nothing.
    pub(crate) open: bool,
    pub(crate) driver: Driver,
}

/// Rule for `step`. `inside` means the main frame is on the widget's origin, `gesture` that a user
/// click or key started the load. Each document gets a fresh driver, which reruns the handshake on
/// reload. Drivers start only on the widget's pages.
pub(crate) fn on_load(step: Load, inside: bool, gesture: bool) -> OnLoad {
    let driver = match step {
        Load::Committed => Driver::Renew,
        Load::Finished if inside => Driver::Start,
        Load::Started | Load::Redirected | Load::Finished => Driver::Keep,
    };
    let leave = !inside && step != Load::Finished;
    OnLoad {
        leave,
        open: leave && gesture,
        driver,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Navigation {
    /// Stays in the window (a load of the widget or of a frame).
    Stay,
    Browser,
    /// Leaves without a user gesture, such as a script that clicks a link in a loop. Goes nowhere.
    Drop,
}

#[cfg(any(test, feature = "web-embed"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Move {
    NewWindow,
    Link,
    /// A form submission. Its data would reach the other origin before a load can stop.
    Form,
    /// A script, a frame, a reload or history. The main frame stops at its load.
    Other,
}

#[cfg(any(test, feature = "web-embed"))]
pub(crate) fn navigates_away(step: Move, same_origin: bool) -> bool {
    match step {
        Move::NewWindow => true,
        Move::Link | Move::Form => !same_origin,
        Move::Other => false,
    }
}

pub(crate) fn on_navigation(leaves: bool, gesture: bool) -> Navigation {
    match (leaves, gesture) {
        (false, _) => Navigation::Stay,
        (true, true) => Navigation::Browser,
        (true, false) => Navigation::Drop,
    }
}

/// True when the widget sends `content_loaded` itself, which it declares with
/// `waitForIframeLoad: false` in its data. Otherwise the driver starts after the page loads.
pub(crate) fn waits_for_content_loaded(data: &Value) -> bool {
    data.get("waitForIframeLoad").and_then(Value::as_bool) == Some(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigates_away_by_move_origin() {
        assert!(navigates_away(Move::Form, false));
        assert!(!navigates_away(Move::Form, true));
        assert!(navigates_away(Move::Link, false));
        assert!(navigates_away(Move::NewWindow, true));
        assert!(!navigates_away(Move::Other, false), "other origin stays");
    }

    fn widget() -> Url {
        Url::parse("https://pad.example.org/p/room?x=1").unwrap()
    }

    fn at(script: &str, needle: &str) -> usize {
        script
            .find(needle)
            .unwrap_or_else(|| panic!("{needle} is not in the script"))
    }

    // The page script rejects an over-cap message itself and counts bytes like the bridge.
    #[test]
    fn message_over_cap_is_dropped() {
        let pad = "x".repeat(MESSAGE_CAP);
        let big = format!(r#"{{"api":"fromWidget","action":"send_event","data":"{pad}"}}"#);
        assert_eq!(inbound(&big), Inbound::Drop);
        let small = r#"{"api":"fromWidget","action":"send_event","data":"x"}"#;
        assert!(matches!(inbound(small), Inbound::Forward(_)));
        let script = page_script();
        assert!(script.contains(&format!("encode(text).length > {MESSAGE_CAP}")));
        assert!(script.contains("response"));
    }

    #[test]
    fn page_script_never_touches_handler() {
        let script = page_script();
        assert!(!script.contains("webkit"));
        assert!(!script.contains(HANDLER));
        assert!(bridge_script().contains(&format!("messageHandlers.{HANDLER};")));
    }

    #[test]
    fn scripts_guard_frame_first() {
        for script in [page_script(), bridge_script()] {
            let guard = at(&script, "if (window.top !== window) return;");
            let first = at(&script, "var ");
            assert!(guard < first, "{script}");
        }
    }

    #[test]
    fn page_bridge_share_event_text() {
        let page = page_script();
        let bridge = bridge_script();
        let sent = format!("dispatch(new Custom(\"{EVENT}\", {{ detail: text }}));");
        assert!(page.contains(&sent));
        assert!(page.contains("text = JSON.stringify(message);"));
        assert!(bridge.contains(&format!("window.addEventListener(\"{EVENT}\", ")));
        assert!(bridge.contains("if (typeof event.detail !== \"string\") return;"));
        assert!(bridge.contains("handler.postMessage(event.detail);"));
    }

    #[test]
    fn other_posts_pass_through() {
        let script = page_script();
        let pass = at(
            &script,
            "if (!isApi(message)) return post(message, target, transfer);",
        );
        let send = at(&script, "dispatch(new Custom(");
        assert!(pass < send);
        assert_eq!(script.matches("post(message").count(), 1);
        assert!(script.contains("(m.api === \"fromWidget\" || m.api === \"toWidget\")"));
    }

    #[test]
    fn delivery_function_cannot_be_replaced() {
        let script = page_script();
        let define = at(&script, "Object.defineProperty(window, \"__breveDeliver\"");
        let tail = &script[define..];
        assert!(tail.contains("writable: false"));
        assert!(tail.contains("configurable: false"));
        assert!(tail.contains("new MessageEvent(\"message\""));
    }

    #[test]
    fn scripts_have_balanced_braces() {
        for script in [page_script(), bridge_script()] {
            assert_eq!(script.matches('{').count(), script.matches('}').count());
            assert_eq!(script.matches('(').count(), script.matches(')').count());
        }
    }

    #[test]
    fn delivered_message_is_string_literal() {
        let call = deliver_call(r#"{"a":"</script>\"); alert(1); //"}"#);
        assert!(call.starts_with("window.__breveDeliver && window.__breveDeliver(\""));
        assert!(call.ends_with("\");"));
        // The message's quote is escaped and can't end the literal.
        assert!(call.contains(r#"\"); alert(1)"#));
    }

    #[test]
    fn same_origin_passes() {
        assert!(same_origin(
            &widget(),
            Some("https://pad.example.org/other#y")
        ));
    }

    #[test]
    fn other_origin_refused() {
        assert!(!same_origin(
            &widget(),
            Some("https://evil.example.org/p/room")
        ));
        assert!(!same_origin(
            &widget(),
            Some("https://pad.example.org:8443/")
        ));
        assert!(!same_origin(&widget(), Some("http://pad.example.org/")));
    }

    #[test]
    fn missing_or_bad_page_refused() {
        assert!(!same_origin(&widget(), None));
        assert!(!same_origin(&widget(), Some("not an address")));
        assert!(!same_origin(&widget(), Some("about:blank")));
    }

    #[test]
    fn origin_pattern_matches_widget_host() {
        assert_eq!(
            origin_pattern(&widget()).as_deref(),
            Some("https://pad.example.org/*")
        );
        let port = Url::parse("http://w.example:8080/a?b#c").unwrap();
        assert_eq!(origin_pattern(&port).as_deref(), Some("http://w.example/*"));
    }

    // An empty `WebKit` allow list admits every page, so no pattern means no window.
    #[test]
    fn non_web_url_no_pattern() {
        for address in ["data:text/html,x", "file:///tmp/a.html", "about:blank"] {
            let url = Url::parse(address).unwrap();
            assert_eq!(origin_pattern(&url), None, "{address}");
        }
    }

    fn held(message: &str) -> bool {
        matches!(inbound(message), Inbound::Openid(_))
    }

    #[test]
    fn openid_request_is_held() {
        let request = r#"{"api":"fromWidget","widgetId":"w","requestId":"1","action":"get_openid","data":{}}"#;
        assert!(held(request));
    }

    // The SDK reads every `fromWidget` message as a request, so a `response` key must not let
    // an `OpenID` request pass.
    #[test]
    fn from_widget_with_response_dropped() {
        let bypass = r#"{"api":"fromWidget","widgetId":"w","requestId":"1","action":"get_openid","response":{}}"#;
        assert_eq!(inbound(bypass), Inbound::Drop);
        let other = r#"{"api":"fromWidget","action":"send_event","response":null}"#;
        assert_eq!(inbound(other), Inbound::Drop);
    }

    #[test]
    fn duplicate_action_cannot_hide_openid() {
        let hidden = r#"{"api":"fromWidget","action":"content_loaded","action":"get_openid"}"#;
        let Inbound::Openid(text) = inbound(hidden) else {
            panic!("the request was not held");
        };
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["action"], "get_openid");
        assert_eq!(text.matches("action").count(), 1);
    }

    #[test]
    fn request_and_answer_forward() {
        let request = r#"{"api":"fromWidget","action":"send_event","data":{}}"#;
        let answer = r#"{"api":"toWidget","action":"capabilities","response":{}}"#;
        assert!(matches!(inbound(request), Inbound::Forward(_)));
        assert!(matches!(inbound(answer), Inbound::Forward(_)));
    }

    #[test]
    fn other_messages_are_dropped() {
        let to_widget_request = r#"{"api":"toWidget","action":"get_openid"}"#;
        let unknown_api = r#"{"api":"FromWidget","action":"get_openid"}"#;
        let no_api = r#"{"action":"get_openid"}"#;
        for message in [
            to_widget_request,
            unknown_api,
            no_api,
            "not json",
            "[]",
            "1",
        ] {
            assert_eq!(inbound(message), Inbound::Drop, "{message}");
        }
    }

    #[test]
    fn openid_asks_one_question() {
        let mut queue = OpenidQueue::default();
        assert!(queue.hold("1".to_owned()));
        assert!(!queue.hold("2".to_owned()));
        assert!(!queue.hold("3".to_owned()));
        assert_eq!(queue.release_held(), ["1", "2", "3"]);
        assert!(queue.release_held().is_empty());
    }

    #[test]
    fn request_after_answer_asks_again() {
        let mut queue = OpenidQueue::default();
        assert!(queue.hold("1".to_owned()));
        assert_eq!(queue.release_held(), ["1"]);
        assert!(queue.hold("2".to_owned()));
        assert_eq!(queue.release_held(), ["2"]);
    }

    #[test]
    fn blocked_reply_echoes_ids_state() {
        let request = r#"{"api":"fromWidget","widgetId":"w","requestId":"7","action":"get_openid","data":{}}"#;
        let reply: Value = serde_json::from_str(&openid_blocked_reply(request).unwrap()).unwrap();
        assert_eq!(reply["requestId"], "7");
        assert_eq!(reply["widgetId"], "w");
        assert_eq!(reply["response"]["state"], "blocked");
    }

    #[test]
    fn driver_renews_then_starts() {
        assert_eq!(on_load(Load::Started, true, true).driver, Driver::Keep);
        assert_eq!(on_load(Load::Redirected, true, true).driver, Driver::Keep);
        assert_eq!(on_load(Load::Committed, true, true).driver, Driver::Renew);
        assert_eq!(on_load(Load::Finished, true, true).driver, Driver::Start);
        for step in [
            Load::Started,
            Load::Redirected,
            Load::Committed,
            Load::Finished,
        ] {
            assert!(!on_load(step, true, true).leave, "{step:?}");
        }
    }

    #[test]
    fn foreign_page_exits_no_driver() {
        assert!(on_load(Load::Started, false, true).leave);
        assert!(on_load(Load::Redirected, false, true).leave);
        assert_eq!(
            on_load(Load::Committed, false, true),
            OnLoad {
                leave: true,
                open: true,
                driver: Driver::Renew
            }
        );
        assert_eq!(
            on_load(Load::Finished, false, true),
            OnLoad {
                leave: false,
                open: false,
                driver: Driver::Keep
            }
        );
    }

    #[test]
    fn only_gesture_opens_browser() {
        for step in [Load::Started, Load::Redirected, Load::Committed] {
            let scripted = on_load(step, false, false);
            assert!(scripted.leave && !scripted.open, "{step:?}");
            assert!(on_load(step, false, true).open, "{step:?}");
            assert!(!on_load(step, true, true).open, "{step:?}");
        }
    }

    #[test]
    fn navigation_out_needs_gesture() {
        assert_eq!(on_navigation(false, false), Navigation::Stay);
        assert_eq!(on_navigation(true, true), Navigation::Browser);
        assert_eq!(on_navigation(true, false), Navigation::Drop);
    }

    #[test]
    fn explicit_false_waits_content_loaded() {
        assert!(waits_for_content_loaded(
            &serde_json::json!({"waitForIframeLoad": false})
        ));
        assert!(!waits_for_content_loaded(
            &serde_json::json!({"waitForIframeLoad": true})
        ));
        assert!(!waits_for_content_loaded(&serde_json::json!({})));
        assert!(!waits_for_content_loaded(
            &serde_json::json!({"waitForIframeLoad": "no"})
        ));
    }

    #[test]
    fn sticker_request_held_for_breve() {
        let request = r#"{"api":"fromWidget","action":"m.sticker","requestId":"1","data":{}}"#;
        assert!(matches!(inbound(request), Inbound::Sticker(_)));
        let answer = r#"{"api":"fromWidget","action":"m.sticker","response":{}}"#;
        assert_eq!(inbound(answer), Inbound::Drop);
        let repeated = r#"{"api":"fromWidget","action":"m.sticker","action":"send_event"}"#;
        assert!(
            matches!(inbound(repeated), Inbound::Forward(_)),
            "parsed value decides"
        );
    }

    #[test]
    fn sticker_reads_url_info_body() {
        let request = r#"{"api":"fromWidget","action":"m.sticker","data":{
            "name":"Cat","description":"A cat",
            "content":{"url":"mxc://h/cat","info":{"w":64,"h":64,"mimetype":"image/png"}}}}"#;
        let picked = sticker_of(request).expect("a sticker");
        assert_eq!(picked.url, "mxc://h/cat");
        assert_eq!(picked.body, "A cat");
        assert_eq!(picked.info["w"], 64);
        let with_body = r#"{"data":{"name":"n","content":{"url":"mxc://h/a","body":"Wave"}}}"#;
        let picked = sticker_of(with_body).expect("a sticker");
        assert_eq!(picked.body, "Wave");
        assert!(picked.info.is_object());
    }

    #[test]
    fn sticker_needs_mxc_address() {
        for request in [
            r#"{"data":{"content":{"url":"https://h/cat.png"}}}"#,
            r#"{"data":{"content":{}}}"#,
            r#"{"data":{}}"#,
            r#"{"data":{"content":{"url":5}}}"#,
            "not json",
        ] {
            assert_eq!(sticker_of(request), None, "{request}");
        }
        let unnamed =
            sticker_of(r#"{"data":{"content":{"url":"mxc://h/a","info":3}}}"#).expect("a sticker");
        assert_eq!(unnamed.body, "Sticker");
        assert!(unnamed.info.is_object());
    }

    #[test]
    fn reply_keeps_request_adds_response() {
        let request = r#"{"api":"fromWidget","action":"m.sticker","requestId":"7"}"#;
        let reply = reply(request, serde_json::json!({})).expect("a reply");
        let value: Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(value["requestId"], "7");
        assert_eq!(value["response"], serde_json::json!({}));
        assert_eq!(super::reply("[1]", Value::Null), None);
    }

    #[test]
    fn non_object_no_blocked_reply() {
        assert!(openid_blocked_reply("[1]").is_none());
        assert!(openid_blocked_reply("nope").is_none());
    }
}
