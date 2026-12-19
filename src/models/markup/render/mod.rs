//! Writes Pango markup from a sanitized Matrix `formatted_body`. Pango has no block model, so
//! block elements become line breaks. Text and attribute values are escaped.

use ruma_html::{NodeData, NodeRef};

mod code_colors;
mod link_names;
mod table;
pub(crate) use code_colors::{blocks_of, CodeColors};
pub(crate) use link_names::LinkNames;

use super::plain::push_escaped;

fn breaks_line(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "blockquote"
            | "pre"
            | "ul"
            | "ol"
            | "li"
            | "table"
            | "caption"
            | "thead"
            | "tbody"
            | "tfoot"
            | "tr"
            | "td"
            | "th"
            | "br"
            | "hr"
            | "html"
            | "body"
            | "mx-reply"
    )
}

/// Whitespace at this edge is invisible in HTML (the sibling ends the line or the parent is a
/// block). HTML collapses it, Pango doesn't.
pub(super) fn at_line_edge(sibling: Option<NodeRef>, parent: Option<NodeRef>) -> bool {
    match sibling {
        Some(sibling) => sibling
            .as_element()
            .is_some_and(|element| breaks_line(element.name.local.as_ref())),
        // With no sibling, the document root and a block parent are both edges. An inline
        // parent (`<b>`, `<a>`) is not.
        None => parent.is_none_or(|parent| {
            parent
                .as_element()
                .is_none_or(|element| breaks_line(element.name.local.as_ref()))
        }),
    }
}

fn has_ancestor(node: &NodeRef, names: &[&str]) -> bool {
    let mut current = node.parent();
    while let Some(parent) = current {
        if parent
            .as_element()
            .is_some_and(|element| names.contains(&element.name.local.as_ref()))
        {
            return true;
        }
        current = parent.parent();
    }
    false
}

pub(super) fn collapse_whitespace(text: &str, trim_start: bool, trim_end: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_whitespace = false;
    for character in text.chars() {
        if character.is_whitespace() {
            in_whitespace = true;
            continue;
        }
        // One space replaces each run, even at an edge. The space in `<b>bold</b> text` belongs to
        // the author.
        if in_whitespace {
            out.push(' ');
        }
        in_whitespace = false;
        out.push(character);
    }
    if in_whitespace {
        out.push(' ');
    }
    let start = if trim_start {
        out.trim_start()
    } else {
        &out[..]
    };
    let kept = if trim_end { start.trim_end() } else { start };
    kept.to_owned()
}

/// Desktop state the render's colors depend on. Default is the light scheme, normal contrast.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Look {
    pub(crate) high_contrast: bool,
    pub(crate) dark: bool,
}

// Set by the UI. This layer never reads widget state.
static LOOK_SOURCE: std::sync::OnceLock<fn() -> Look> = std::sync::OnceLock::new();

pub(crate) fn set_look_source(source: fn() -> Look) {
    let _ = LOOK_SOURCE.set(source);
}

/// Default if no source is set, as in tests.
pub(super) fn current_look() -> Look {
    LOOK_SOURCE
        .get()
        .map_or_else(Look::default, |source| source())
}

#[derive(Debug, Default)]
pub(super) struct Render {
    pub(super) revealed: bool,
    /// Marks each user mention with an avatar sentinel ([`super::mention_avatars::SENTINEL`])
    /// and collects the user IDs in order. `None` marks nothing.
    pub(super) mention_avatars: Option<std::cell::RefCell<Vec<String>>>,
    pub(super) look: Look,
    /// Looked up before a render off the GTK thread. `None` looks them up during the render.
    pub(super) links: Option<std::sync::Arc<LinkNames>>,
    pub(super) code: CodeColors,
}

impl Render {
    pub(super) fn plain(revealed: bool, look: Look) -> Self {
        Self {
            revealed,
            mention_avatars: None,
            look,
            links: None,
            code: CodeColors::Live,
        }
    }

    /// Same look and links, marks no avatars.
    pub(super) fn plain_in(&self, revealed: bool) -> Self {
        Self {
            links: self.links.clone(),
            code: self.code.clone(),
            ..Self::plain(revealed, self.look)
        }
    }

    fn user_name(&self, user: &str) -> Option<String> {
        match &self.links {
            Some(links) => links.user(user),
            None => crate::settings::SHOW_LINK_USER_NAMES
                .get()
                .then(|| crate::matrix::user_display_name(user))
                .flatten(),
        }
    }

    fn room_name(&self, room: &str) -> Option<String> {
        match &self.links {
            Some(links) => links.room(room),
            None => crate::settings::SHOW_ROOM_NAMES_IN_LINKS
                .get()
                .then(|| crate::matrix::room_display_name(room))
                .flatten(),
        }
    }
}

pub(super) fn render_node(node: &NodeRef, ctx: &Render, out: &mut String) {
    match node.data() {
        NodeData::Text(text) => {
            let raw = text.borrow();
            // In a `<pre>` the author's whitespace is the content.
            if has_ancestor(node, &["pre"]) {
                push_escaped(out, &raw);
                return;
            }
            let text = collapse_whitespace(
                &raw,
                at_line_edge(node.prev_sibling(), node.parent()),
                at_line_edge(node.next_sibling(), node.parent()),
            );
            // Don't linkify inside links or code. A link can't hold a link and code is literal.
            if has_ancestor(node, &["a", "code", "tt"]) {
                push_escaped(out, &text);
            } else {
                super::links::linkify_into(out, &text);
            }
        }
        NodeData::Element(element) => {
            render_element(node, element.name.local.as_ref(), ctx, out);
        }
        NodeData::Document | NodeData::Other => {
            render_children(node, ctx, out);
        }
    }
}

// An unknown or block tag passes its children through.
fn render_element(node: &NodeRef, name: &str, ctx: &Render, out: &mut String) {
    match name {
        // The reply fallback is shown separately as a quote. Drop it here.
        "mx-reply" => {}
        "br" => out.push('\n'),
        "b" | "strong" => wrap(node, "b", ctx, out),
        "i" | "em" => wrap(node, "i", ctx, out),
        "s" | "del" | "strike" => wrap(node, "s", ctx, out),
        "u" | "sup" | "sub" => wrap(node, name, ctx, out),
        "code" | "tt" => wrap(node, "tt", ctx, out),
        // A fenced block is monospace and on its own lines. It keeps its breaks.
        "pre" => {
            out.push('\n');
            match colored_code(node, ctx) {
                Some(colored) => {
                    out.push_str("<tt>");
                    out.push_str(&colored);
                    out.push_str("</tt>");
                }
                None => wrap(node, "tt", ctx, out),
            }
            out.push('\n');
        }
        "a" => render_anchor(node, ctx, out),
        // Pango can't embed an image, so show its text. A custom emoji shows its shortcode, and an
        // image with no text shows nothing.
        "img" => {
            let text = ["alt", "title"]
                .into_iter()
                .filter_map(|name| attribute(node, name))
                .find(|text| !text.trim().is_empty());
            if let Some(text) = text {
                push_escaped(out, &collapse_whitespace(&text, true, true));
            }
        }
        // A spoiler span (MSC2010) is hidden behind a clickable bar until revealed. Other spans can
        // carry the author's colors. A spoiler attribute with no value means an empty reason.
        "span" => match attribute(node, "data-mx-spoiler") {
            Some(reason) => render_spoiler(node, &reason, ctx, out),
            None if attribute(node, "data-mx-maths").is_some() => {
                table::render_math(node, ctx, out);
            }
            None => render_colored(node, ctx, out),
        },
        "div" if attribute(node, "data-mx-maths").is_some() => {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            table::render_math(node, ctx, out);
            out.push('\n');
        }
        "table" => table::render_table(node, ctx, out),
        // `<font>` is the spec's other way to carry a color.
        "font" => render_colored(node, ctx, out),
        "li" => {
            out.push_str("• ");
            render_children(node, ctx, out);
            out.push('\n');
        }
        // The shared `li` arm can't know an item's position. `ol` renders its own items.
        "ol" => render_ordered_list(node, ctx, out),
        "blockquote" => {
            let mut inner = String::new();
            render_children(node, ctx, &mut inner);
            for line in inner.trim().lines() {
                out.push_str("❙ ");
                out.push_str(line);
                out.push('\n');
            }
        }
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            let mut inner = String::new();
            render_children(node, ctx, &mut inner);
            // Skip the tag for an empty heading. The plain body can show instead.
            if !inner.trim().is_empty() {
                out.push_str("<b>");
                out.push_str(&inner);
                out.push_str("</b>");
            }
            out.push('\n');
        }
        "p" | "div" => {
            render_children(node, ctx, out);
            out.push('\n');
        }
        _ => render_children(node, ctx, out),
    }
}

// A fenced block is a `<pre>` with only text and at most one `<code>`, which names the language
// in a `language-xxx` class.
fn fenced_code(node: &NodeRef) -> Option<(String, String)> {
    let mut text = String::new();
    let mut language =
        attribute(node, "class").and_then(|class| super::syntax::language_of_class(&class));
    for child in node.children() {
        match child.data() {
            NodeData::Text(raw) => text.push_str(&raw.borrow()),
            NodeData::Element(element) if element.name.local.as_ref() == "code" => {
                let own = attribute(&child, "class")
                    .and_then(|class| super::syntax::language_of_class(&class));
                language = own.or(language);
                for inner in child.children() {
                    match inner.data() {
                        NodeData::Text(raw) => text.push_str(&raw.borrow()),
                        _ => return None,
                    }
                }
            }
            _ => return None,
        }
    }
    Some((text, language?))
}

// `None` for plain monospace: no language, a big block, high contrast, or a language the
// library doesn't know.
fn colored_code(node: &NodeRef, ctx: &Render) -> Option<String> {
    if ctx.look.high_contrast || matches!(ctx.code, CodeColors::Off) {
        return None;
    }
    let (code, language) = fenced_code(node)?;
    match &ctx.code {
        CodeColors::Given(colored) => colored.get(&(language, code)).cloned(),
        _ if !super::syntax::within_cap(&code) => None,
        _ => color_block(&language, &code, ctx.look),
    }
}

// `None` off the GTK thread or for an unknown language.
fn color_block(language: &str, code: &str, look: Look) -> Option<String> {
    let spans = super::highlight::highlight(language, code, look.dark)?;
    Some(super::syntax::colored_markup(code, &spans, |color| {
        super::contrast::readable(color, look.dark)
    }))
}

// Numbers the direct `li` children from 1. Anything between them passes through.
fn render_ordered_list(node: &NodeRef, ctx: &Render, out: &mut String) {
    let mut index = 0u32;
    for child in node.children() {
        let is_item = child
            .as_element()
            .is_some_and(|element| element.name.local.as_ref() == "li");
        if !is_item {
            render_node(&child, ctx, out);
            continue;
        }
        index += 1;
        out.push_str(&index.to_string());
        out.push_str(". ");
        render_children(&child, ctx, out);
        out.push('\n');
    }
}

pub(super) fn attribute(node: &NodeRef, name: &str) -> Option<String> {
    node.as_element().and_then(|element| {
        element
            .attrs
            .borrow()
            .iter()
            .find(|attr| attr.name.local.as_ref() == name)
            .map(|attr| attr.value.to_string())
    })
}

// Reads `data-mx-color` and `data-mx-bg-color`, or `color` and `bgcolor`. Both are validated.
// A message can't break out of the markup.
fn author_colors(node: &NodeRef) -> (Option<String>, Option<String>) {
    let pick = |names: [&str; 2]| {
        names
            .into_iter()
            .find_map(|name| attribute(node, name))
            .as_deref()
            .and_then(safe_color)
    };
    (
        pick(["data-mx-color", "color"]),
        pick(["data-mx-bg-color", "bgcolor"]),
    )
}

// Only Pango's hex forms and known color names pass. A bad value would make the markup of the
// whole label fail.
fn safe_color(value: &str) -> Option<String> {
    let value = value.trim();
    let body = value.strip_prefix('#').unwrap_or(value);
    let hex = value.starts_with('#')
        && matches!(body.len(), 3 | 6 | 9 | 12)
        && body.chars().all(|c| c.is_ascii_hexdigit());
    let named = !value.starts_with('#')
        && (1..=24).contains(&value.len())
        && value.chars().all(|c| c.is_ascii_alphabetic());
    ((hex || named) && gtk::pango::Color::parse(value).is_ok()).then(|| value.to_owned())
}

// High contrast removes the author's colors. A text color with no background is made readable
// here.
fn render_colored(node: &NodeRef, ctx: &Render, out: &mut String) {
    let (foreground, background) = if ctx.look.high_contrast {
        (None, None)
    } else {
        let (foreground, background) = author_colors(node);
        let foreground = match background {
            Some(_) => foreground,
            None => foreground.map(|color| super::contrast::readable(&color, ctx.look.dark)),
        };
        (foreground, background)
    };
    if foreground.is_none() && background.is_none() {
        render_children(node, ctx, out);
        return;
    }
    out.push_str("<span");
    for (attribute, value) in [("foreground", foreground), ("background", background)] {
        if let Some(value) = value {
            out.push(' ');
            out.push_str(attribute);
            out.push_str("=\"");
            push_escaped(out, &value);
            out.push('"');
        }
    }
    out.push('>');
    render_children(node, ctx, out);
    out.push_str("</span>");
}

// Unrevealed, renders a `breve-spoiler` link with the text on a bar of the same color. A reason
// shows in parentheses before the bar.
fn render_spoiler(node: &NodeRef, reason: &str, ctx: &Render, out: &mut String) {
    if ctx.revealed {
        render_children(node, ctx, out);
        return;
    }
    out.push_str("<a href=\"breve-spoiler\">");
    if !reason.is_empty() {
        out.push('(');
        push_escaped(out, reason);
        out.push_str(") ");
    }
    // A hidden spoiler is a bar. A mention inside it gets no avatar.
    let mut inner = String::new();
    render_children(node, &ctx.plain_in(false), &mut inner);
    let bar = spoiler_bar_color(ctx.look);
    out.push_str("<span foreground=\"");
    out.push_str(bar);
    out.push_str("\" background=\"");
    out.push_str(bar);
    out.push_str("\">");
    out.push_str(&inner);
    out.push_str("</span></a>");
}

// CSS can't style label markup. High contrast is handled here with a pure black or white bar.
fn spoiler_bar_color(look: Look) -> &'static str {
    match (look.high_contrast, look.dark) {
        (true, false) => "#000000",
        (true, true) => "#ffffff",
        _ => "#808080",
    }
}

fn wrap(node: &NodeRef, tag: &str, ctx: &Render, out: &mut String) {
    out.push('<');
    out.push_str(tag);
    out.push('>');
    render_children(node, ctx, out);
    out.push_str("</");
    out.push_str(tag);
    out.push('>');
}

// With the setting on, a `matrix.to` user or room link is a name chip with the URL on hover.
fn render_anchor(node: &NodeRef, ctx: &Render, out: &mut String) {
    let Some(href) = attribute(node, "href").filter(|href| href_allowed(href)) else {
        render_children(node, ctx, out);
        return;
    };
    let mut inner = String::new();
    render_children(node, ctx, &mut inner);
    match matrix_to_target(&href).as_deref() {
        Some(user) if user.starts_with('@') => {
            let name = ctx.user_name(user);
            let mention_avatar = ctx.mention_avatars.as_ref().is_some_and(|mention_avatars| {
                let mut mention_avatars = mention_avatars.borrow_mut();
                let room = mention_avatars.len() < super::mention_avatars::MAX_AVATARS;
                if room {
                    mention_avatars.push(user.to_owned());
                }
                room
            });
            write_chip(
                out,
                &href,
                user,
                &mention_label(name, &inner),
                mention_avatar,
            );
        }
        Some(room) if room.starts_with('#') || room.starts_with('!') => match ctx.room_name(room) {
            Some(name) => {
                let mut label = String::new();
                push_escaped(&mut label, &name);
                write_chip(out, &href, room, &label, false);
            }
            None => write_link(out, &href, &inner),
        },
        _ => {
            write_link(out, &href, &inner);
            if let Some(host) = hidden_host(&href, &inner) {
                out.push_str(" (");
                out.push_str(&glib::markup_escape_text(&host));
                out.push(')');
            }
        }
    }
}

// The host of a web link whose text doesn't name it. `url` gives a non-ASCII host as punycode.
fn hidden_host(href: &str, inner: &str) -> Option<String> {
    let Ok(url) = url::Url::parse(href) else {
        return None;
    };
    let host = url.host_str()?;
    let web = matches!(url.scheme(), "http" | "https") && host != "matrix.to";
    let bare = host.strip_prefix("www.").unwrap_or(host);
    let text = inner.to_lowercase();
    let named = text
        .split(|c: char| !(c.is_alphanumeric() || c == '.' || c == '-'))
        .any(|word| word == bare || word.ends_with(&format!(".{bare}")));
    (web && !named).then(|| host.to_owned())
}

/// The spec list plus `matrix`. The `ruma-html` 0.9 sanitizer can let another scheme through when
/// an attribute that sorts before `href` is on the same `<a>`, so the renderer checks again.
const LINK_SCHEMES: [&str; 6] = ["http", "https", "ftp", "mailto", "magnet", "matrix"];

pub(super) fn href_allowed(href: &str) -> bool {
    url::Url::parse(href).is_ok_and(|url| LINK_SCHEMES.contains(&url.scheme()))
}

fn write_link(out: &mut String, href: &str, inner: &str) {
    out.push_str("<a href=\"");
    out.push_str(&glib::markup_escape_text(href));
    out.push_str("\">");
    out.push_str(inner);
    out.push_str("</a>");
}

// Bold name chip, an `<a>` titled `address` with the escaped `label_markup`. A user chip starts
// with the avatar mark if `mention_avatar` is set, else with `@`.
fn write_chip(
    out: &mut String,
    href: &str,
    address: &str,
    label_markup: &str,
    mention_avatar: bool,
) {
    let user = address.starts_with('@');
    out.push_str("<a href=\"");
    out.push_str(&glib::markup_escape_text(href));
    out.push_str("\" title=\"");
    out.push_str(&glib::markup_escape_text(address));
    // The mark is in the span. The avatar space has no underline.
    out.push_str("\"><span underline=\"none\" weight=\"bold\">");
    let label = label_markup.trim_start();
    if mention_avatar {
        out.push(super::mention_avatars::SENTINEL);
        out.push_str(if user {
            label.strip_prefix('@').unwrap_or(label)
        } else {
            label
        });
    } else {
        if user && !label.starts_with('@') {
            out.push('@');
        }
        out.push_str(label_markup);
    }
    out.push_str("</span></a>");
}

// The resolved display name (escaped) if known, else the original inner markup.
fn mention_label(name: Option<String>, inner: &str) -> String {
    name.map_or_else(
        || inner.to_owned(),
        |name| {
            let mut label = String::new();
            push_escaped(&mut label, &name);
            label
        },
    )
}

// Percent-decoded `!id`, `#alias` or `@user` target of a `matrix.to` link, without trailing path
// or query. `None` for any other href, including `matrix.to/#/` on another host. A chip
// must not stand for a foreign link.
fn matrix_to_target(href: &str) -> Option<String> {
    let url = url::Url::parse(href).ok()?;
    if url.scheme() != "https" || url.host_str() != Some("matrix.to") {
        return None;
    }
    let raw = url
        .fragment()?
        .strip_prefix('/')?
        .split(['?', '/'])
        .next()?;
    Some(
        raw.replace("%40", "@")
            .replace("%23", "#")
            .replace("%21", "!")
            .replace("%3A", ":")
            .replace("%3a", ":"),
    )
}

pub(super) fn render_children(node: &NodeRef, ctx: &Render, out: &mut String) {
    for child in node.children() {
        render_node(&child, ctx, out);
    }
}

#[cfg(test)]
mod tests;
