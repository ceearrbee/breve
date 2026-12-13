//! Web links for the Links chip of the files browser, each URL once with the messages that sent
//! it. An edit replaces a message's links and a redaction removes them.

use std::collections::{HashMap, HashSet};

use matrix_sdk::ruma::events::room::message::sanitize::remove_plain_reply_fallback;
use matrix_sdk::ruma::events::room::message::{
    FormattedBody, MessageFormat, MessageType, Relation,
};
use matrix_sdk::ruma::events::{AnySyncMessageLikeEvent, SyncMessageLikeEvent};

use super::FileSort;

const BODY_CHARS: usize = 300;

/// Per-message cap. A message with thousands of URLs can't fill the index.
pub(crate) const MESSAGE_LINKS: usize = 20;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LinkShare {
    pub(crate) event_id: String,
    pub(crate) sender: String,
    pub(crate) sender_id: String,
    pub(crate) timestamp_ms: u64,
    pub(crate) body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RoomLink {
    pub(crate) url: String,
    pub(crate) shares: Vec<LinkShare>,
}

impl RoomLink {
    /// Latest share, and for equal times the later one. `None` only for a link built with no
    /// shares.
    pub(crate) fn newest(&self) -> Option<&LinkShare> {
        self.shares.iter().max_by_key(|share| share.timestamp_ms)
    }

    fn newest_ms(&self) -> u64 {
        self.newest().map_or(0, |share| share.timestamp_ms)
    }

    pub(crate) fn host(&self) -> String {
        url::Url::parse(&self.url)
            .ok()
            .and_then(|url| url.host_str().map(ToOwned::to_owned))
            .map(|host| host.strip_prefix("www.").unwrap_or(&host).to_owned())
            .unwrap_or_default()
    }

    pub(crate) fn sent_by(&self, sender_id: &str) -> bool {
        self.shares.iter().any(|share| share.sender_id == sender_id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FoundLinks {
    /// A message with no link is read too, with no text. An edit of it can add links.
    Sent {
        share: LinkShare,
        urls: Vec<String>,
    },
    /// The links of an edit. `share.event_id` is the message it edits and
    /// `share.sender_id` the edit's sender, which must be that message's sender.
    Edited {
        share: LinkShare,
        urls: Vec<String>,
    },
    Redacted(String),
}

#[derive(Debug, Default)]
pub(crate) struct LinkIndex {
    links: Vec<RoomLink>,
    at: HashMap<String, usize>,
    // Messages already read. A scan reads newer events first, so an edit comes before its message.
    read: HashSet<String>,
    // Edits of each message not read yet, newest first. The message decides which edit counts:
    // the newest by its own sender.
    edits: HashMap<String, Vec<(LinkShare, Vec<String>)>>,
}

impl LinkIndex {
    pub(crate) fn add(&mut self, found: Vec<FoundLinks>) {
        for item in found {
            match item {
                FoundLinks::Sent { share, urls } => self.add_message(share, urls),
                FoundLinks::Edited { share, urls } => {
                    if !self.read.contains(&share.event_id) {
                        self.edits
                            .entry(share.event_id.clone())
                            .or_default()
                            .push((share, urls));
                    }
                }
                FoundLinks::Redacted(event_id) => {
                    self.edits.remove(&event_id);
                    self.remove(&event_id);
                }
            }
        }
    }

    pub(crate) fn links(&self) -> &[RoomLink] {
        &self.links
    }

    // Uses the content of the newest edit by the message's own sender. Another user's edit changes
    // nothing. The share keeps the message's time.
    fn add_message(&mut self, mut share: LinkShare, mut urls: Vec<String>) {
        if !self.read.insert(share.event_id.clone()) {
            return;
        }
        let edits = self.edits.remove(&share.event_id).unwrap_or_default();
        if let Some((edit, edited)) = edits
            .into_iter()
            .find(|(edit, _)| edit.sender_id == share.sender_id)
        {
            share.body = edit.body;
            urls = edited;
        }
        for url in urls {
            if let Some(&at) = self.at.get(&url) {
                self.links[at].shares.push(share.clone());
            } else {
                self.at.insert(url.clone(), self.links.len());
                self.links.push(RoomLink {
                    url,
                    shares: vec![share.clone()],
                });
            }
        }
    }

    // Removes a deleted message's links, and older content a later scan reads adds nothing.
    fn remove(&mut self, event_id: &str) {
        self.read.insert(event_id.to_owned());
        let before = self.links.len();
        for link in &mut self.links {
            link.shares.retain(|share| share.event_id != event_id);
        }
        self.links.retain(|link| !link.shares.is_empty());
        if self.links.len() != before {
            self.at = self
                .links
                .iter()
                .enumerate()
                .map(|(at, link)| (link.url.clone(), at))
                .collect();
        }
    }
}

pub(crate) fn found_in(message: &AnySyncMessageLikeEvent) -> Option<FoundLinks> {
    let AnySyncMessageLikeEvent::RoomMessage(event) = message else {
        return None;
    };
    let original = match event {
        SyncMessageLikeEvent::Original(original) => original,
        SyncMessageLikeEvent::Redacted(redacted) => {
            return Some(FoundLinks::Redacted(redacted.event_id.to_string()));
        }
    };
    let (event_id, msgtype, reply) = match &original.content.relates_to {
        Some(Relation::Replacement(replacement)) => (
            replacement.event_id.to_string(),
            &replacement.new_content.msgtype,
            false,
        ),
        relation => (
            original.event_id.to_string(),
            &original.content.msgtype,
            matches!(relation, Some(Relation::Reply { .. })),
        ),
    };
    let edit = matches!(original.content.relates_to, Some(Relation::Replacement(_)));
    let urls = message_links(msgtype, reply);
    // The text matters only with a link, or where an edit can bring one.
    let body = if urls.is_empty() && !edit {
        String::new()
    } else {
        shown_body(msgtype, reply)
    };
    let share = LinkShare {
        event_id,
        sender: original.sender.to_string(),
        sender_id: original.sender.to_string(),
        timestamp_ms: original.origin_server_ts.0.into(),
        body,
    };
    Some(if edit {
        FoundLinks::Edited { share, urls }
    } else {
        FoundLinks::Sent { share, urls }
    })
}

/// Links as the timeline shows them, from the HTML where present, else from the plain text or
/// caption. A reply leaves out its fallback.
pub(crate) fn message_links(msgtype: &MessageType, reply: bool) -> Vec<String> {
    let (body, formatted) = text_of(msgtype);
    match formatted.filter(|formatted| formatted.format == MessageFormat::Html) {
        Some(formatted) => html_links(formatted),
        None => body
            .map(|body| {
                let mut urls =
                    crate::domain::web_links::web_links(plain_without_fallback(body, reply));
                urls.truncate(MESSAGE_LINKS);
                urls
            })
            .unwrap_or_default(),
    }
}

fn text_of(msgtype: &MessageType) -> (Option<&str>, Option<&FormattedBody>) {
    match msgtype {
        MessageType::Text(content) => (Some(&content.body), content.formatted.as_ref()),
        MessageType::Notice(content) => (Some(&content.body), content.formatted.as_ref()),
        MessageType::Emote(content) => (Some(&content.body), content.formatted.as_ref()),
        MessageType::Image(content) => (content.caption(), content.formatted_caption()),
        MessageType::Video(content) => (content.caption(), content.formatted_caption()),
        MessageType::Audio(content) => (content.caption(), content.formatted_caption()),
        MessageType::File(content) => (content.caption(), content.formatted_caption()),
        _ => (None, None),
    }
}

fn plain_without_fallback(body: &str, reply: bool) -> &str {
    if reply {
        remove_plain_reply_fallback(body)
    } else {
        body
    }
}

fn shown_body(msgtype: &MessageType, reply: bool) -> String {
    let (body, _) = text_of(msgtype);
    let body = plain_without_fallback(body.unwrap_or_default(), reply);
    let line = body.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().take(BODY_CHARS).collect()
}

// The URL of each `<a href>` in an HTML body, and each URL in its text that the timeline also
// links, outside a reply fallback. Runs on a runtime worker, whose stack holds the deepest tree
// one event can have. The walk keeps its own stack.
fn html_links(formatted: &FormattedBody) -> Vec<String> {
    let html = crate::support::html::parse(&formatted.body);
    let mut urls = Vec::new();
    // `literal` is true inside `code`, `tt` and `pre`, where the timeline links no URL in the text.
    let mut stack: Vec<(ruma_html::NodeRef, bool)> =
        html.children().map(|child| (child, false)).collect();
    stack.reverse();
    while let Some((node, literal)) = stack.pop() {
        if urls.len() >= MESSAGE_LINKS {
            break;
        }
        if let Some(text) = node.as_text() {
            if !literal {
                for url in crate::domain::web_links::web_links(&text.borrow()) {
                    push_new(&mut urls, url);
                }
            }
            continue;
        }
        let mut literal = literal;
        if let Some(element) = node.as_element() {
            match element.name.local.as_ref() {
                "mx-reply" => continue,
                "a" => {
                    let url =
                        href_of(element).and_then(|href| crate::domain::web_links::web_link(&href));
                    if let Some(url) = url {
                        push_new(&mut urls, url);
                    }
                    // The text of a link is its label, not another link.
                    continue;
                }
                "code" | "tt" | "pre" => literal = true,
                _ => {}
            }
        }
        let first = stack.len();
        stack.extend(node.children().map(|child| (child, literal)));
        stack[first..].reverse();
    }
    urls.truncate(MESSAGE_LINKS);
    urls
}

pub(super) fn href_of(element: &ruma_html::ElementData) -> Option<String> {
    let attrs = element.attrs.borrow();
    let href = attrs.iter().find(|attr| attr.name.local.as_ref() == "href");
    href.map(|attr| attr.value.to_string())
}

fn push_new(urls: &mut Vec<String>, url: String) {
    if !urls.contains(&url) {
        urls.push(url);
    }
}

/// Link orderings, in dropdown order. A link has no size.
pub(crate) const LINK_SORTS: [FileSort; 4] = [
    FileSort::Newest,
    FileSort::Oldest,
    FileSort::Name,
    FileSort::Sender,
];

/// Name sorts by URL, and every ordering falls back to newest first.
pub(crate) fn sort_links(links: &mut [RoomLink], sort: FileSort) {
    let newest = |link: &RoomLink| std::cmp::Reverse(link.newest_ms());
    match sort {
        FileSort::Oldest => links.sort_by_key(RoomLink::newest_ms),
        FileSort::Name => links.sort_by_cached_key(|link| (link.url.to_lowercase(), newest(link))),
        FileSort::Sender => {
            links.sort_by_cached_key(|link| {
                let sender = link.newest().map(|share| share.sender.to_lowercase());
                (sender, newest(link))
            });
        }
        FileSort::Newest | FileSort::Largest => links.sort_by_key(newest),
    }
}

/// Matches `query` case-insensitively against URL, sender or message text. An empty query matches
/// all.
pub(crate) fn link_matches_query(link: &RoomLink, query: &str) -> bool {
    let query = crate::support::casefold::key(query);
    let haystacks = std::iter::once(link.url.as_str()).chain(
        link.shares
            .iter()
            .flat_map(|share| [share.sender.as_str(), share.body.as_str()]),
    );
    crate::support::casefold::any_contains(haystacks, &query)
}
