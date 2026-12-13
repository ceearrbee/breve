//! Plain-text paths into Pango markup, which render quotes as `>` lines and bare URLs as links.
//! Nothing here parses HTML (see [`super::render`]). Escaping is all the safety needed.

/// `split_quotes` for a message with no `formatted_body`. Returns the rest, the `>` lines without
/// markers (runs joined by a blank line), and whether the quote came first. A mid-line `>` is text.
#[expect(clippy::expect_used, reason = "build invariant")]
pub(crate) fn strip_plain_quotes(body: &str) -> (String, String, bool) {
    let mut rest = String::new();
    let mut runs: Vec<String> = Vec::new();
    let mut in_quote = false;
    let mut leads = false;
    for line in body.lines() {
        let Some(quoted) = line.strip_prefix('>') else {
            in_quote = false;
            rest.push_str(line);
            rest.push('\n');
            continue;
        };
        if !in_quote {
            if runs.is_empty() {
                leads = rest.trim().is_empty();
            }
            runs.push(String::new());
            in_quote = true;
        }
        let run = runs.last_mut().expect("a run was pushed above");
        if !run.is_empty() {
            run.push('\n');
        }
        run.push_str(quoted.strip_prefix(' ').unwrap_or(quoted));
    }
    let quote = runs.join("\n\n").trim().to_owned();
    let leads = leads && !quote.is_empty();
    (rest.trim().to_owned(), quote, leads)
}

/// `None` when the text holds no link. The caller shows it as plain text.
pub(crate) fn linkify_plain(text: &str) -> Option<String> {
    let mut out = String::new();
    super::links::linkify_into(&mut out, text).then_some(out)
}

/// Links the URLs or just escapes. The result is valid Pango markup. Empty in, empty out.
pub(crate) fn linkify_or_escape(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    linkify_plain(text).unwrap_or_else(|| glib::markup_escape_text(text).into())
}

/// Appends `text` escaped for Pango. A sentinel mark in `text` becomes U+FFFD.
pub(super) fn push_escaped(out: &mut String, text: &str) {
    if text.contains(super::mention_avatars::SENTINEL) {
        let text = text.replace(super::mention_avatars::SENTINEL, "\u{FFFD}");
        out.push_str(&glib::markup_escape_text(&text));
    } else {
        out.push_str(&glib::markup_escape_text(text));
    }
}

/// `m.emote` (`/me`) line as italic "* name action". `body` is already markup.
pub(crate) fn emote_line(sender: &str, body: &str) -> String {
    let mut line = String::from("<i>");
    push_escaped(&mut line, &crate::domain::action::action_lead(sender));
    line.push_str(body);
    line.push_str("</i>");
    line
}

#[cfg(test)]
mod tests {
    use super::{emote_line, linkify_plain, strip_plain_quotes};

    #[test]
    fn emote_names_its_sender() {
        assert_eq!(emote_line("Ed", "is going"), "<i>* Ed is going</i>");
        assert_eq!(
            emote_line("<b>A&B</b>", "waves"),
            "<i>* &lt;b&gt;A&amp;B&lt;/b&gt; waves</i>"
        );
        assert!(gtk::pango::parse_markup(&emote_line("Ed", "<b>runs</b>"), '\0').is_ok());
    }

    #[test]
    fn linkify_wraps_urls_escapes_rest() {
        assert_eq!(
            linkify_plain("see https://a.test/x for more").as_deref(),
            Some(r#"see <a href="https://a.test/x">https://a.test/x</a> for more"#)
        );
        // Trailing sentence punctuation stays outside the link.
        assert_eq!(
            linkify_plain("go to https://a.test.").as_deref(),
            Some(r#"go to <a href="https://a.test">https://a.test</a>."#)
        );
        // A query string's `&` is escaped in both the href and the text.
        assert_eq!(
            linkify_plain("https://a.test/?x=1&y=2").as_deref(),
            Some(r#"<a href="https://a.test/?x=1&amp;y=2">https://a.test/?x=1&amp;y=2</a>"#)
        );
    }

    #[test]
    fn linkify_none_without_url() {
        assert_eq!(linkify_plain("just plain text"), None);
        assert_eq!(linkify_plain("a < b & c"), None);
    }

    #[test]
    fn leading_quote_splits_off_reply() {
        let (rest, quote, leads) = strip_plain_quotes("> what they said\nand my answer");
        assert_eq!(quote, "what they said");
        assert_eq!(rest, "and my answer");
        assert!(leads);
    }

    #[test]
    fn trailing_quote_does_not_lead() {
        let (rest, quote, leads) = strip_plain_quotes("my answer\n> what they said");
        assert_eq!(quote, "what they said");
        assert_eq!(rest, "my answer");
        assert!(!leads);
    }

    #[test]
    fn multiline_plain_quote_preserves_lines() {
        let (rest, quote, _) = strip_plain_quotes("> first line\n> second line\nreply");
        assert_eq!(quote, "first line\nsecond line");
        assert_eq!(rest, "reply");
    }

    #[test]
    fn quote_runs_join_blank_line() {
        let (rest, quote, leads) = strip_plain_quotes("> one\n\n> two\nreply");
        assert_eq!(quote, "one\n\ntwo");
        assert_eq!(rest, "reply");
        assert!(leads);
    }

    #[test]
    fn mid_line_marker_is_text() {
        let (rest, quote, leads) = strip_plain_quotes("5 > 3 is true");
        assert_eq!(rest, "5 > 3 is true");
        assert!(quote.is_empty());
        assert!(!leads);
    }

    #[test]
    fn message_without_quote_is_unchanged() {
        let (rest, quote, leads) = strip_plain_quotes("just a message");
        assert_eq!(rest, "just a message");
        assert!(quote.is_empty());
        assert!(!leads);
    }
}
