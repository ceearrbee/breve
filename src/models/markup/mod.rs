//! Converts the `formatted_body` of a Matrix message ([spec]) into [Pango markup].
//! `ruma-html` sanitizes the HTML first and removes the `<mx-reply>` fallback.
//!
//! [spec]: https://spec.matrix.org/v1.18/client-server-api/#mroommessage-msgtypes
//! [Pango markup]: https://docs.gtk.org/Pango/pango_markup.html

mod clamp;
mod contrast;
mod highlight;
mod links;
mod markdown;
mod mention_avatars;
mod plain;
mod preview;
mod render;
mod syntax;
use ruma_html::NodeRef;

pub(crate) use crate::domain::web_links::find_links;
pub(crate) use clamp::clamp_plain;
pub(crate) use markdown::html_to_markdown;
pub(crate) use mention_avatars::MentionAvatar;
pub(crate) use plain::{emote_line, linkify_or_escape, linkify_plain, strip_plain_quotes};
pub(crate) use preview::preview_markup;
use render::{current_look, render_children, render_node, CodeColors, Render};
pub(crate) use render::{set_look_source, Look};

/// Empty when the result is only whitespace. The caller shows the plain body.
pub(crate) fn html_to_pango(html: &str) -> String {
    html_to_pango_inner(html, false)
}

/// [`html_to_pango`] for an attachment caption. Also returns whether the caps in [`clamp`] cut
/// the markup. With `capped` false only the source limit applies and the flag stays false.
pub(crate) fn caption_to_pango(html: &str, capped: bool) -> (String, bool) {
    caption_with(html, capped, CodeColors::Live)
}

/// [`caption_to_pango`] capped, with plain code, for the quoted message of a reply.
pub(crate) fn reply_to_pango(html: &str) -> String {
    caption_with(html, true, CodeColors::Off).0
}

fn caption_with(html: &str, capped: bool, code: CodeColors) -> (String, bool) {
    let (source, source_cut) = head_of(html, capped);
    let mut markup = if capped {
        html_to_pango_with(source, false, current_look(), None, code)
    } else {
        // Handled like a whole message in `html_to_body_full`.
        let look = current_look();
        let links = std::sync::Arc::new(render::LinkNames::of(source));
        let code = colors_before_worker(source, look, code);
        on_worker_stack(|| {
            html_to_pango_with(source, false, look, Some(links.clone()), code.clone())
        })
    };
    match capped.then(|| clamp::clamp_markup(&markup)).flatten() {
        Some(kept) => (parsable(kept), true),
        None if source_cut => {
            markup.push(clamp::ELLIPSIS);
            (markup, capped)
        }
        None => (markup, false),
    }
}

// The part of `html` to parse, and whether it was cut. See `clamp::clamp_source`. The
// whole-message limit is higher and counts tags only.
fn head_of(html: &str, capped: bool) -> (&str, bool) {
    let head = if capped {
        clamp::clamp_source(html)
    } else {
        clamp::clamp_source_full(html)
    };
    match head {
        Some(head) => (head, true),
        None => (html, false),
    }
}

/// Pango markup has no block model. The quote is split out for the row to show in its own
/// block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Body {
    pub markup: String,
    pub quote: String,
    pub quote_leads: bool,
    /// One avatar per mention in [`Body::markup`].
    pub mention_avatars: Vec<MentionAvatar>,
    /// Whether the caps in [`clamp`] cut the markup or the quote.
    pub clamped: bool,
}

/// Several quotes join into one block, separated by a blank line. A nested quote keeps the line
/// marker that [`html_to_pango`] uses. A long message is cut to its first part. See [`clamp`].
pub(crate) fn html_to_body(html: &str, revealed: bool) -> Body {
    body_of(html, revealed, true)
}

/// [`html_to_body`] without the cut. Parsing runs on a thread with a runtime worker's stack size.
/// The source can nest thousands of levels, and the parse tree frees itself recursively.
pub(crate) fn html_to_body_full(html: &str, revealed: bool) -> Body {
    let look = current_look();
    let links = std::sync::Arc::new(render::LinkNames::of(html));
    let code = colors_before_worker(html, look, CodeColors::Live);
    on_worker_stack(|| {
        body_of_with(
            html,
            revealed,
            false,
            look,
            Some(links.clone()),
            code.clone(),
        )
    })
}

// The worker lists the code blocks and the GTK thread colors them.
fn colors_before_worker(html: &str, look: render::Look, code: CodeColors) -> CodeColors {
    // Take the same part the render parses. Tag names are case-insensitive.
    let html = clamp::clamp_source_full(html).unwrap_or(html);
    let has_pre = html
        .as_bytes()
        .windows(4)
        .any(|tag| tag.eq_ignore_ascii_case(b"<pre"));
    if !matches!(code, CodeColors::Live) || look.high_contrast || !has_pre {
        return code;
    }
    CodeColors::of(on_worker_stack(|| render::blocks_of(html)), look)
}

fn on_worker_stack<T: Send>(parse: impl Fn() -> T + Send + Sync) -> T {
    std::thread::scope(|scope| {
        match std::thread::Builder::new()
            .name("breve-full-body".to_owned())
            .stack_size(crate::support::runtime::WORKER_STACK)
            .spawn_scoped(scope, &parse)
        {
            Ok(thread) => thread
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            Err(error) => {
                tracing::warn!(%error, "failed to start thread; parsing whole message here");
                parse()
            }
        }
    })
}

fn body_of(html: &str, revealed: bool, capped: bool) -> Body {
    body_of_with(
        html,
        revealed,
        capped,
        current_look(),
        None,
        CodeColors::Live,
    )
}

// `links` holds the link names when the render runs off the GTK thread.
fn body_of_with(
    html: &str,
    revealed: bool,
    capped: bool,
    look: render::Look,
    links: Option<std::sync::Arc<render::LinkNames>>,
    code: CodeColors,
) -> Body {
    let (source, source_cut) = head_of(html, capped);
    let parsed = crate::support::html::parse(source);
    parsed.sanitize();
    let mut body = Body::default();
    let ctx = Render {
        revealed,
        mention_avatars: Some(std::cell::RefCell::default()),
        look,
        links,
        code,
    };
    for child in parsed.children() {
        split_quotes(&child, &ctx, &mut body);
    }
    let mut users = ctx
        .mention_avatars
        .map(std::cell::RefCell::into_inner)
        .unwrap_or_default();
    let mut markup = body.markup.trim().to_owned();
    if capped {
        if let Some(kept) = clamp::clamp_markup(&markup) {
            // Mentions appear in order, so the cut keeps the first ones.
            users.truncate(kept.matches(mention_avatars::SENTINEL).count());
            markup = kept;
            body.clamped = true;
        }
        if let Some(kept) = clamp::clamp_markup(&body.quote) {
            body.quote = kept;
            body.clamped = true;
        }
        if source_cut && !body.clamped {
            markup.push(clamp::ELLIPSIS);
            body.clamped = true;
        }
    } else if source_cut {
        // The user already asked for the full message, so this only marks where the source was cut.
        markup.push(clamp::ELLIPSIS);
    }
    let markup = parsable(markup);
    (body.markup, body.mention_avatars) = mention_avatars::mention_avatars_of(&markup, users);
    let quote = parsable(std::mem::take(&mut body.quote));
    quote.trim().clone_into(&mut body.quote);
    body.quote_leads = body.quote_leads && !body.quote.is_empty();
    body
}

// Quotes go to `Body::quote`, everything else to `Body::markup`. The parser's `html` and
// `body` wrappers are walked through.
fn split_quotes(node: &NodeRef, ctx: &Render, body: &mut Body) {
    let name = node
        .as_element()
        .map(|element| element.name.local.as_ref().to_owned());
    match name.as_deref() {
        Some("html" | "body") => {
            for child in node.children() {
                split_quotes(&child, ctx, body);
            }
        }
        Some("blockquote") => {
            if body.quote.is_empty() {
                body.quote_leads = body.markup.trim().is_empty();
            } else {
                body.quote.push_str("\n\n");
            }
            // A mention in the quote block has no avatar.
            render_children(node, &ctx.plain_in(ctx.revealed), &mut body.quote);
        }
        // The `mx-reply` fallback renders nothing here. The row has its own reply block.
        _ => render_node(node, ctx, &mut body.markup),
    }
}

fn html_to_pango_inner(html: &str, revealed: bool) -> String {
    html_to_pango_with(html, revealed, current_look(), None, CodeColors::Live)
}

fn html_to_pango_with(
    html: &str,
    revealed: bool,
    look: render::Look,
    links: Option<std::sync::Arc<render::LinkNames>>,
    code: CodeColors,
) -> String {
    let parsed = crate::support::html::parse(html);
    parsed.sanitize();
    let mut out = String::new();
    let ctx = Render {
        links,
        code,
        ..Render::plain(revealed, look)
    };
    for child in parsed.children() {
        render_node(&child, &ctx, &mut out);
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        String::new()
    } else {
        parsable(trimmed.to_owned())
    }
}

// Falls back to the plain text if Pango can't parse it. A label given unparsable markup keeps
// its old text, and a recycled row would show another message. Links don't count as tags.
fn parsable(markup: String) -> String {
    if gtk::pango::parse_markup(&mention_avatars::without_links(&markup), '\0').is_ok() {
        return markup;
    }
    // The text is escaped, so every `<` starts a tag and every tag ends at a `>`.
    let mut text = String::with_capacity(markup.len());
    let mut in_tag = false;
    for character in markup.chars() {
        match character {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => text.push(character),
            _ => {}
        }
    }
    text
}

pub(crate) fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// For a row subtitle, where a link wouldn't be routed. Clicking a row selects it.
pub(crate) fn topic_to_pango_unlinked(topic: &str) -> String {
    mention_avatars::without_links(&topic_to_pango(topic))
}

// Longer topics show as plain text, cut at this size.
const TOPIC_PARSE_BYTES: usize = 4096;

/// An HTML topic goes through the message converter. A plain topic renders as Markdown if it has
/// formatting, else it gets links and is escaped.
pub(crate) fn topic_to_pango(topic: &str) -> String {
    // A topic can contain a text-direction override or a zero-width character. Remove them.
    let topic = crate::matrix::clean_topic(topic);
    let trimmed = topic.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    // Anyone who can set a topic controls its size, and a header shows only one line.
    if trimmed.len() > TOPIC_PARSE_BYTES {
        let end = (0..=TOPIC_PARSE_BYTES)
            .rev()
            .find(|at| trimmed.is_char_boundary(*at))
            .unwrap_or(0);
        return glib::markup_escape_text(&trimmed[..end]).to_string();
    }
    if looks_like_html(trimmed) {
        let pango = html_to_pango(trimmed);
        if !pango.is_empty() {
            return pango;
        }
    }
    if let Some(html) = markdown_to_html(trimmed) {
        let pango = html_to_pango(&html);
        if !pango.is_empty() {
            return pango;
        }
    }
    linkify_plain(trimmed).unwrap_or_else(|| glib::markup_escape_text(trimmed).to_string())
}

// Reuses the SDK's Markdown converter (the `markdown` feature). `None` if `text` has no
// formatting.
fn markdown_to_html(text: &str) -> Option<String> {
    use matrix_sdk::ruma::events::room::message::{MessageType, RoomMessageEventContent};
    match RoomMessageEventContent::text_markdown(text).msgtype {
        MessageType::Text(text) => text.formatted.map(|formatted| formatted.body),
        _ => None,
    }
}

fn looks_like_html(text: &str) -> bool {
    text.contains('<') && text.contains('>')
}

#[cfg(test)]
mod tests {
    const RUST: &str = r#"<pre><code class="language-rust">fn main() { let x = 1; }</code></pre>"#;

    #[test]
    fn every_render_path_colors_code() {
        skip_without_gtk!();
        assert!(super::html_to_body(RUST, false)
            .markup
            .contains("foreground="));
        let full = super::html_to_body_full(RUST, false).markup;
        assert!(full.contains("foreground="), "{full}");
        let (caption, _) = super::caption_to_pango(RUST, false);
        assert!(caption.contains("foreground="), "{caption}");
    }

    #[test]
    fn preview_reply_have_plain_code() {
        skip_without_gtk!();
        assert!(!super::preview_markup(RUST).contains("foreground="));
        assert!(!super::reply_to_pango(RUST).contains("foreground="));
    }

    #[test]
    fn one_line_collapses_breaks_spaces() {
        assert_eq!(
            super::one_line("18+ only.\n\nTHIS IS NOT\ta debate  room. "),
            "18+ only. THIS IS NOT a debate room."
        );
        assert_eq!(super::one_line(" \n "), "");
        assert_eq!(super::one_line("plain"), "plain");
    }
    use super::{
        caption_to_pango, clamp, html_to_body, html_to_body_full, html_to_pango, parsable,
        topic_to_pango, TOPIC_PARSE_BYTES,
    };

    #[test]
    fn uppercase_pre_gets_code_colors() {
        skip_without_gtk!();
        let html = RUST.replace("<pre>", "<PRE>").replace("</pre>", "</PRE>");
        let html = html.as_str();
        let colors = super::colors_before_worker(
            html,
            super::render::Look::default(),
            super::CodeColors::Live,
        );
        let super::CodeColors::Given(blocks) = colors else {
            panic!("no colors for an upper-case pre");
        };
        assert_eq!(blocks.len(), 1);
    }

    #[test]
    fn long_body_clamped_until_full() {
        let html = "<p>a</p>".repeat(30_000);
        let body = html_to_body(&html, false);
        assert!(body.clamped);
        assert!(body.markup.lines().count() <= clamp::MAX_LINES);
        assert!(body.markup.ends_with('…'));
        // The full render is the slow path, taken only on request. Use a smaller input.
        let html = "<p>a</p>".repeat(3_000);
        assert!(html_to_body(&html, false).clamped);
        let full = html_to_body_full(&html, false);
        assert!(!full.clamped);
        assert_eq!(full.markup.lines().count(), 3_000);
        assert!(!html_to_body("<p>hi</p>", false).clamped);
    }

    #[test]
    fn whole_message_has_source_limit() {
        let html = "<p>a</p>".repeat(30_000);
        let full = html_to_body_full(&html, false);
        assert!(!full.clamped, "not clamped");
        assert!(full.markup.ends_with('…'), "{}", &full.markup[..40]);
        let rows = full.markup.lines().count();
        assert!(rows > clamp::MAX_LINES && rows < 30_000, "{rows}");
        assert!(gtk::pango::parse_markup(&full.markup, '\0').is_ok());
        let (caption, cut) = caption_to_pango(&html, false);
        assert!(!cut);
        assert!(caption.ends_with('…'));
        assert!(caption.lines().count() < 30_000);
        let html = "<p>a</p>".repeat(3_000);
        assert!(!html_to_body_full(&html, false).markup.ends_with('…'));
    }

    #[test]
    fn long_quote_is_cut_too() {
        let html = format!("<blockquote>{}</blockquote>", "<p>a</p>".repeat(30_000));
        let body = html_to_body(&html, false);
        assert!(body.clamped);
        assert!(body.quote.lines().count() <= clamp::MAX_LINES);
        assert!(gtk::pango::parse_markup(&body.quote, '\0').is_ok());
    }

    #[test]
    fn cut_body_has_mention_avatars() {
        let mention = r#"<a href="https://matrix.to/#/@bob:example.org">Bob</a>"#;
        let html = format!("{mention}{}{mention}", "<br>".repeat(5000));
        let body = html_to_body(&html, false);
        assert!(body.clamped);
        assert_eq!(body.mention_avatars.len(), 1);
        assert_eq!(body.markup.matches('\u{202F}').count(), 1);
        assert!(!body.markup.contains('\u{FFFC}'));
    }

    #[test]
    fn source_cut_alone_marks_cut() {
        let html = "<b>x</b>".repeat(30_000);
        let body = html_to_body(&html, false);
        assert!(body.clamped);
        assert!(
            body.markup.ends_with('…'),
            "{}",
            &body.markup[body.markup.len() - 12..]
        );
        assert!(gtk::pango::parse_markup(&body.markup, '\0').is_ok());
        let (markup, cut) = caption_to_pango(&html, true);
        assert!(cut);
        assert!(markup.ends_with('…'));
    }

    #[test]
    fn long_caption_closes_markup() {
        let html = format!("<b>{}</b>", "line<br>".repeat(30_000));
        let (markup, cut) = caption_to_pango(&html, true);
        assert!(cut);
        assert!(
            markup.ends_with("…</b>"),
            "{}",
            &markup[markup.len() - 12..]
        );
        let html = format!("<b>{}</b>", "line<br>".repeat(3_000));
        let (whole, cut) = caption_to_pango(&html, false);
        assert!(!cut);
        assert!(whole.len() > markup.len());
    }

    #[test]
    fn rejected_markup_falls_back() {
        assert_eq!(parsable("<b>fine</b>".to_owned()), "<b>fine</b>");
        assert_eq!(parsable("a <b>open &amp; b".to_owned()), "a open &amp; b");
        assert_eq!(
            parsable(r#"<span foreground="nope">x</span>"#.to_owned()),
            "x"
        );
        let link = r#"see <a href="https://a.test" title="t">here</a>"#;
        assert_eq!(parsable(link.to_owned()), link);
        assert_eq!(parsable(String::new()), "");
    }

    #[test]
    fn formatted_body_parses_as_pango() {
        for html in [
            r#"<span data-mx-color="notacolor">x</span>"#,
            r#"<span data-mx-spoiler="a&quot;b">x</span>"#,
            "<b><i>never closed",
            "</b></i>stray closers",
            "<table><tr><td>a<td>b</table>",
            "\u{0}\u{1}\u{8}control",
            "&#x1;&#0;&#xd800;",
        ] {
            let body = html_to_body(html, false);
            for markup in [&html_to_pango(html), &body.markup, &body.quote] {
                assert!(
                    gtk::pango::parse_markup(&super::mention_avatars::without_links(markup), '\0')
                        .is_ok(),
                    "{html:?} gave {markup:?}"
                );
            }
        }
    }

    #[test]
    fn quote_comes_out_of_body() {
        let body = html_to_body(
            "<blockquote><p>said this</p><p>and this</p></blockquote>",
            false,
        );
        assert_eq!(body.quote, "said this\nand this");
        assert!(body.markup.is_empty(), "no markup");
        assert!(body.quote_leads);
        // A quote block has no marker character. The rule down its edge marks it.
        assert!(!body.quote.contains('❙'));
    }

    #[test]
    fn quote_leads_flag_tracks_position() {
        let leading = html_to_body("<blockquote>they said</blockquote><p>I answered</p>", false);
        assert_eq!(leading.quote, "they said");
        assert_eq!(leading.markup, "I answered");
        assert!(leading.quote_leads);

        let trailing = html_to_body(
            "<p>as they put it</p><blockquote>they said</blockquote>",
            false,
        );
        assert_eq!(trailing.quote, "they said");
        assert_eq!(trailing.markup, "as they put it");
        assert!(!trailing.quote_leads);
    }

    #[test]
    fn quote_has_markup_and_nesting() {
        let joined = html_to_body(
            "<blockquote>one</blockquote><blockquote>two</blockquote>",
            false,
        );
        assert_eq!(joined.quote, "one\n\ntwo");

        let nested = html_to_body(
            "<blockquote>outer<blockquote>inner</blockquote></blockquote>",
            false,
        );
        assert!(nested.quote.contains("❙ inner"), "{}", nested.quote);

        let plain = html_to_body("<p>nothing quoted</p>", false);
        assert_eq!(plain.markup, "nothing quoted");
        assert!(plain.quote.is_empty());
        assert!(!plain.quote_leads);

        let linked = html_to_body(
            "<blockquote>see <a href=\"https://example.org/\">this</a></blockquote>",
            false,
        );
        assert!(
            linked
                .quote
                .contains("<a href=\"https://example.org/\">this</a>"),
            "{}",
            linked.quote
        );

        // The reply fallback is removed. The reply shows its quote once.
        let reply = html_to_body(
            "<mx-reply><blockquote>quoted</blockquote></mx-reply>actual",
            false,
        );
        assert_eq!(reply.markup, "actual");
        assert!(reply.quote.is_empty());
    }

    #[test]
    fn quote_trimmed_at_both_ends() {
        assert_eq!(
            html_to_pango("<blockquote>\n<p>said this</p>\n</blockquote>"),
            "❙ said this"
        );
        assert_eq!(
            html_to_pango("<blockquote>said this<br/></blockquote>"),
            "❙ said this"
        );
        assert_eq!(html_to_pango("<blockquote>\n\n</blockquote>after"), "after");
    }

    #[test]
    fn long_topic_cut_not_parsed() {
        let long = format!("<b>{}</b>", "é".repeat(10_000));
        let markup = topic_to_pango(&long);
        assert!(markup.starts_with("&lt;b&gt;"), "not parsed");
        assert!(markup.len() <= TOPIC_PARSE_BYTES * 2);
    }

    #[test]
    fn topic_shows_no_hidden_character() {
        assert_eq!(topic_to_pango("Rules\u{202E} apply\u{200B}"), "Rules apply");
        assert_eq!(
            topic_to_pango("<b>ru\u{202E}les</b>\u{200B}"),
            "<b>rules</b>"
        );
        assert_eq!(topic_to_pango("\u{200B}\u{202E}"), "");
    }

    #[test]
    fn topic_renders_html_linkifies_urls() {
        assert_eq!(topic_to_pango("<b>rules</b>"), "<b>rules</b>");
        assert_eq!(
            topic_to_pango("see https://a.test"),
            r#"see <a href="https://a.test">https://a.test</a>"#
        );
        assert_eq!(topic_to_pango("a & b"), "a &amp; b");
        assert_eq!(topic_to_pango("   "), "");
    }

    #[test]
    fn unlinked_topic_has_link_text() {
        use super::topic_to_pango_unlinked;
        assert_eq!(
            topic_to_pango_unlinked(r#"<a href="magnet:?xt=1">get it</a> now"#),
            "get it now"
        );
        assert_eq!(
            topic_to_pango_unlinked("see https://a.test"),
            "see https://a.test"
        );
        assert_eq!(topic_to_pango_unlinked("<b>rules</b>"), "<b>rules</b>");
    }

    #[test]
    fn topic_to_pango_renders_markdown() {
        assert_eq!(topic_to_pango("_Casual_ chat"), "<i>Casual</i> chat");
        assert_eq!(
            topic_to_pango("join [here](https://a.test)"),
            r#"join <a href="https://a.test">here</a> (a.test)"#
        );
    }
}
