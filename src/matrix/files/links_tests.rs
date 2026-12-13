use matrix_sdk::ruma::events::AnySyncMessageLikeEvent;
use serde_json::{json, Value};

use super::links::*;
use super::FileSort;

fn event(id: &str, ts: u64, content: &Value) -> AnySyncMessageLikeEvent {
    serde_json::from_value(json!({
        "type": "m.room.message",
        "event_id": id,
        "sender": "@alice:example.org",
        "origin_server_ts": ts,
        "content": content,
    }))
    .expect("a message event")
}

fn text(body: &str) -> Value {
    json!({ "msgtype": "m.text", "body": body })
}

fn urls(found: Option<FoundLinks>) -> Vec<String> {
    match found {
        Some(FoundLinks::Sent { urls, .. } | FoundLinks::Edited { urls, .. }) => urls,
        other => panic!("no links: {other:?}"),
    }
}

fn share(event_id: &str, sender: &str, ts: u64) -> LinkShare {
    LinkShare {
        event_id: event_id.to_owned(),
        sender: sender.to_owned(),
        sender_id: format!("@{}:example.org", sender.to_lowercase()),
        timestamp_ms: ts,
        body: format!("from {sender}"),
    }
}

fn sent(event_id: &str, ts: u64, links: &[&str]) -> FoundLinks {
    FoundLinks::Sent {
        share: share(event_id, "Ana", ts),
        urls: links.iter().map(|url| (*url).to_owned()).collect(),
    }
}

fn edited(event_id: &str, sender: &str, ts: u64, links: &[&str]) -> FoundLinks {
    FoundLinks::Edited {
        share: share(event_id, sender, ts),
        urls: links.iter().map(|url| (*url).to_owned()).collect(),
    }
}

fn addresses(index: &LinkIndex) -> Vec<&str> {
    index.links().iter().map(|link| link.url.as_str()).collect()
}

#[test]
fn text_yields_each_web_address() {
    let found = found_in(&event(
        "$1",
        1,
        &text("see https://a.example/x and example.org"),
    ));
    assert_eq!(urls(found), ["https://a.example/x", "https://example.org/"]);
    assert!(urls(found_in(&event("$2", 1, &text("no address here")))).is_empty());
}

#[test]
fn html_text_link_counts_once() {
    let content = json!({
        "msgtype": "m.text",
        "body": "[docs](https://docs.example/a) and https://b.example/",
        "format": "org.matrix.custom.html",
        "formatted_body": "<a href=\"https://docs.example/a\">docs</a> and \
                           <a href=\"https://b.example/\">https://b.example/</a> \
                           <a href=\"https://matrix.to/#/@dave:example.org\">Dave</a>",
    });
    assert_eq!(
        urls(found_in(&event("$1", 1, &content))),
        ["https://docs.example/a", "https://b.example/"]
    );
}

#[test]
fn code_urls_skipped_anchors_kept() {
    let content = json!({
        "msgtype": "m.text",
        "body": "curl https://api.example/v1",
        "format": "org.matrix.custom.html",
        "formatted_body": "<pre><code>curl https://api.example/v1</code></pre>\
                           <code><a href=\"https://docs.example/\">docs</a></code>\
                           <tt>https://tt.example/</tt> then https://text.example/",
    });
    assert_eq!(
        urls(found_in(&event("$1", 1, &content))),
        ["https://docs.example/", "https://text.example/"]
    );
}

#[test]
fn html_lists_shown_links_only() {
    let content = json!({
        "msgtype": "m.text",
        "body": "hidden https://other.example/",
        "format": "org.matrix.custom.html",
        "formatted_body": "<p>see https://shown.example/</p>",
    });
    assert_eq!(
        urls(found_in(&event("$1", 1, &content))),
        ["https://shown.example/"]
    );
}

#[test]
fn reply_fallback_links_excluded() {
    let content = json!({
        "msgtype": "m.text",
        "body": "> <@bob:example.org> look at https://old.example/\n\n\
                 yes, and https://new.example/",
        "format": "org.matrix.custom.html",
        "formatted_body": "<mx-reply><blockquote><a href=\"https://old.example/\">old</a>\
                           </blockquote></mx-reply>yes, and https://new.example/",
        "m.relates_to": { "m.in_reply_to": { "event_id": "$0" } },
    });
    assert_eq!(
        urls(found_in(&event("$1", 1, &content))),
        ["https://new.example/"]
    );
}

#[test]
fn picture_caption_holds_link() {
    let content = json!({
        "msgtype": "m.image",
        "body": "from https://photos.example/a",
        "filename": "a.png",
        "url": "mxc://hs/a",
    });
    assert_eq!(
        urls(found_in(&event("$1", 1, &content))),
        ["https://photos.example/a"]
    );
    let bare = json!({ "msgtype": "m.image", "body": "a.png", "url": "mxc://hs/a" });
    assert!(urls(found_in(&event("$2", 1, &bare))).is_empty());
}

#[test]
fn edit_applies_to_edited_message() {
    let edit = json!({
        "msgtype": "m.text",
        "body": "* fixed",
        "m.new_content": { "msgtype": "m.text", "body": "fixed" },
        "m.relates_to": { "rel_type": "m.replace", "event_id": "$orig" },
    });
    let Some(FoundLinks::Edited { share, urls }) = found_in(&event("$edit", 5, &edit)) else {
        panic!("an edit says what the message now holds");
    };
    assert_eq!(share.event_id, "$orig");
    assert!(urls.is_empty());
}

#[test]
fn deleted_message_is_redacted() {
    let redacted: AnySyncMessageLikeEvent = serde_json::from_value(json!({
        "type": "m.room.message",
        "event_id": "$gone",
        "sender": "@alice:example.org",
        "origin_server_ts": 1,
        "content": {},
        "unsigned": { "redacted_because": {
            "type": "m.room.redaction", "event_id": "$r", "sender": "@alice:example.org",
            "origin_server_ts": 2, "redacts": "$gone", "content": {},
        }},
    }))
    .expect("a redacted event");
    assert_eq!(
        found_in(&redacted),
        Some(FoundLinks::Redacted("$gone".to_owned()))
    );
}

#[test]
fn repeated_address_one_link() {
    let mut index = LinkIndex::default();
    index.add(vec![
        sent("$3", 3, &["https://a.example/"]),
        sent("$2", 2, &["https://b.example/", "https://a.example/"]),
    ]);
    assert_eq!(
        addresses(&index),
        ["https://a.example/", "https://b.example/"]
    );
    let a = &index.links()[0];
    assert_eq!(a.shares.len(), 2);
    assert_eq!(a.newest().expect("a share").event_id, "$3");
}

#[test]
fn edit_replaces_links_at_original_time() {
    let mut index = LinkIndex::default();
    index.add(vec![
        edited("$1", "Ana", 9, &["https://newest.example/"]),
        edited("$1", "Ana", 5, &["https://new.example/"]),
    ]);
    assert!(index.links().is_empty(), "edit before message");
    index.add(vec![sent("$1", 1, &["https://old.example/"])]);
    assert_eq!(addresses(&index), ["https://newest.example/"]);
    assert_eq!(
        index.links()[0].newest().expect("a share").timestamp_ms,
        1,
        "message time"
    );
}

#[test]
fn other_sender_edit_ignored() {
    let mut index = LinkIndex::default();
    index.add(vec![
        edited("$1", "Bo", 9, &["https://bo.example/"]),
        sent("$1", 1, &["https://ana.example/"]),
    ]);
    assert_eq!(addresses(&index), ["https://ana.example/"]);
    assert_eq!(index.links()[0].newest().expect("a share").sender, "Ana");
}

#[test]
fn empty_edit_clears_links() {
    let mut index = LinkIndex::default();
    index.add(vec![
        edited("$1", "Ana", 9, &[]),
        sent("$1", 1, &["https://a.example/"]),
    ]);
    assert!(index.links().is_empty());
    let mut index = LinkIndex::default();
    index.add(vec![
        edited("$1", "Ana", 9, &["https://edit.example/"]),
        FoundLinks::Redacted("$1".to_owned()),
        sent("$1", 1, &["https://a.example/"]),
    ]);
    assert!(index.links().is_empty(), "deleted message");
}

#[test]
fn redaction_removes_message_edit_links() {
    let mut index = LinkIndex::default();
    index.add(vec![
        sent("$1", 5, &["https://a.example/"]),
        sent("$2", 4, &["https://a.example/", "https://b.example/"]),
    ]);
    index.add(vec![FoundLinks::Redacted("$1".to_owned())]);
    assert_eq!(
        addresses(&index),
        ["https://a.example/", "https://b.example/"]
    );
    assert_eq!(index.links()[0].shares.len(), 1, "only $2 stays");
    index.add(vec![FoundLinks::Redacted("$2".to_owned())]);
    assert!(index.links().is_empty());
    index.add(vec![sent("$2", 1, &["https://c.example/"])]);
    assert!(index.links().is_empty());
    index.add(vec![
        sent("$5", 1, &["https://d.example/"]),
        sent("$6", 1, &["https://d.example/"]),
    ]);
    assert_eq!(index.links()[0].shares.len(), 2);
}

#[test]
fn links_sort_time_address_sender() {
    let link = |url: &str, sender: &str, ts: u64| RoomLink {
        url: url.to_owned(),
        shares: vec![share(&format!("${ts}"), sender, ts)],
    };
    let mut links = vec![
        link("https://b.example/", "Cy", 2),
        link("https://a.example/", "Bo", 1),
        link("https://c.example/", "Al", 3),
    ];
    let order = |links: &[RoomLink]| -> Vec<u64> {
        links
            .iter()
            .map(|link| link.newest().expect("a share").timestamp_ms)
            .collect()
    };
    sort_links(&mut links, FileSort::Newest);
    assert_eq!(order(&links), [3, 2, 1]);
    sort_links(&mut links, FileSort::Oldest);
    assert_eq!(order(&links), [1, 2, 3]);
    sort_links(&mut links, FileSort::Name);
    assert_eq!(order(&links), [1, 2, 3]);
    sort_links(&mut links, FileSort::Sender);
    assert_eq!(order(&links), [3, 1, 2]);
    assert!(
        !LINK_SORTS.contains(&FileSort::Largest),
        "links have no size"
    );
}

#[test]
fn link_search_matches_address_sender() {
    let link = RoomLink {
        url: "https://docs.example/guide".to_owned(),
        shares: vec![share("$1", "Alice", 1), share("$2", "Bob", 2)],
    };
    assert!(link_matches_query(&link, "DOCS"));
    assert!(link_matches_query(&link, "bo"));
    assert!(link_matches_query(&link, "from alice"));
    assert!(link_matches_query(&link, ""));
    assert!(!link_matches_query(&link, "zed"));
    assert!(link.sent_by("@bob:example.org") && !link.sent_by("@erin:example.org"));
    assert_eq!(link.host(), "docs.example");
}

// Parsing is depth-limited and the walk keeps its own stack, so nested HTML from any member can't
// overflow.
#[test]
fn deep_nesting_no_overflow() {
    let depth = 20_000;
    let html = format!(
        "<a href=\"https://shallow.example\">a</a>{}<a href=\"https://deep.example\">b</a>{}",
        "<div>".repeat(depth),
        "</div>".repeat(depth)
    );
    let content = json!({
        "msgtype": "m.text",
        "body": "deep",
        "format": "org.matrix.custom.html",
        "formatted_body": html,
    });
    let found = urls(found_in(&event("$deep:example.org", 1, &content)));
    assert!(
        found.contains(&"https://shallow.example/".to_owned()),
        "{found:?}"
    );
}

#[test]
fn log_renders_deeply_nested_body() {
    let html = format!("{}x{}", "<div>".repeat(20_000), "</div>".repeat(20_000));
    let _ = crate::models::html_to_body_full(&html, false);
}

#[test]
fn many_addresses_capped_per_message() {
    use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
    use std::fmt::Write as _;
    let plain = (0..4_000).fold(String::new(), |mut text, n| {
        let _ = write!(text, "http://a.io/{n} ");
        text
    });
    let text = RoomMessageEventContent::text_plain(plain.clone()).msgtype;
    assert_eq!(message_links(&text, false).len(), MESSAGE_LINKS);
    let html = (0..4_000).fold(String::new(), |mut text, n| {
        let _ = write!(text, "<a href=\"http://b.io/{n}\">x</a>");
        text
    });
    let rich = RoomMessageEventContent::text_html(plain, html).msgtype;
    let urls = message_links(&rich, false);
    assert_eq!(urls.len(), MESSAGE_LINKS);
    assert_eq!(urls[0], "http://b.io/0", "message order kept");
}

#[test]
fn link_without_share_sorts_safely() {
    let empty = RoomLink {
        url: "https://a.example/".to_owned(),
        shares: Vec::new(),
    };
    assert!(empty.newest().is_none());
    let full = RoomLink {
        url: "https://b.example/".to_owned(),
        shares: vec![share("$1", "Bo", 5)],
    };
    for sort in LINK_SORTS {
        let mut links = vec![empty.clone(), full.clone()];
        sort_links(&mut links, sort);
        assert_eq!(links.len(), 2, "{sort:?}");
    }
}

#[test]
fn equal_time_later_share_newest() {
    let link = RoomLink {
        url: "https://a.example/".to_owned(),
        shares: vec![share("$1", "First", 7), share("$2", "Second", 7)],
    };
    assert_eq!(link.newest().map(|s| s.sender.as_str()), Some("Second"));
}

#[test]
fn href_read_from_anchor() {
    let html = crate::support::html::parse("<a href=\"https://a.example/\">x</a><a>y</a>");
    let hrefs: Vec<Option<String>> = html
        .children()
        .filter_map(|node| node.as_element().map(href_of))
        .collect();
    assert_eq!(hrefs, [Some("https://a.example/".to_owned()), None]);
}
