//! Caps how much text a row puts in a label.
//! Pango layout cost grows with paragraphs: 30 000 short lines block the main thread for seconds.

pub(crate) const MAX_CHARS: usize = 4000;
pub(crate) const MAX_LINES: usize = 100;
pub(crate) const ELLIPSIS: char = '…';
// Twice the row cap. `clamp_markup` can still make the exact cut.
const SOURCE_CHARS: usize = 2 * MAX_CHARS;
// `ruma-html` finds a sibling by scanning. Parse time grows with the square of an element's
// child count.
const SOURCE_TAGS: usize = 2000;
// Tag limit when the user asked for the whole message. The sibling scan is quadratic, which caps
// it at five times `SOURCE_TAGS`. Text has no limit of its own.
const FULL_SOURCE_TAGS: usize = 10_000;

/// `None` if all of `text` fits. The cut is on a character boundary and trailing whitespace is
/// trimmed.
pub(crate) fn clamp_plain(text: &str) -> Option<String> {
    let (mut chars, mut lines) = (0usize, 0usize);
    for (at, character) in text.char_indices() {
        let newline = character == '\n';
        if chars >= MAX_CHARS || (newline && lines + 1 >= MAX_LINES) {
            return Some(format!("{}{ELLIPSIS}", text[..at].trim_end()));
        }
        chars += 1;
        lines += usize::from(newline);
    }
    None
}

/// `None` if all of `markup` fits. Tags and entities don't count toward the caps, and the cut
/// is never inside one. Tags open at the cut are closed. The result is valid markup.
pub(crate) fn clamp_markup(markup: &str) -> Option<String> {
    let mut open: Vec<&str> = Vec::new();
    let (mut chars, mut lines) = (0usize, 0usize);
    let mut at = 0;
    while at < markup.len() {
        let rest = &markup[at..];
        if rest.starts_with('<') {
            let end = rest.find('>').map_or(rest.len(), |end| end + 1);
            track_tag(&rest[..end], &mut open);
            at += end;
            continue;
        }
        let character = rest.chars().next().unwrap_or_default();
        let newline = character == '\n';
        if chars >= MAX_CHARS || (newline && lines + 1 >= MAX_LINES) {
            return Some(cut(&markup[..at], &open));
        }
        chars += 1;
        lines += usize::from(newline);
        at += entity_len(rest).unwrap_or(character.len_utf8());
    }
    None
}

/// `None` if all of `html` fits. The cut is before a tag, never inside a tag or entity, and the
/// parser closes open tags. The row drops reply fallback words, so they don't count.
pub(crate) fn clamp_source(html: &str) -> Option<&str> {
    clamp_source_to(html, SOURCE_CHARS, SOURCE_TAGS)
}

/// [`clamp_source`] for the whole message. Only the tag count is limited.
pub(crate) fn clamp_source_full(html: &str) -> Option<&str> {
    clamp_source_to(html, usize::MAX, FULL_SOURCE_TAGS)
}

fn clamp_source_to(html: &str, max_chars: usize, max_tags: usize) -> Option<&str> {
    let (mut chars, mut tags) = (0usize, 0usize);
    let mut in_reply = false;
    let mut at = 0;
    while at < html.len() {
        let rest = &html[at..];
        if rest.starts_with('<') {
            if chars >= max_chars || tags >= max_tags {
                return Some(&html[..at]);
            }
            let end = rest.find('>').map_or(rest.len(), |end| end + 1);
            let tag = &rest[..end];
            if starts_with_ignore_case(tag, "<mx-reply") {
                in_reply = true;
            } else if starts_with_ignore_case(tag, "</mx-reply") {
                in_reply = false;
            }
            tags += 1;
            at += end;
            continue;
        }
        let character = rest.chars().next().unwrap_or_default();
        chars += usize::from(!in_reply);
        at += character.len_utf8();
    }
    None
}

fn starts_with_ignore_case(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

fn entity_len(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.first() != Some(&b'&') {
        return None;
    }
    let end = bytes.iter().take(12).position(|byte| *byte == b';')?;
    let name = &bytes[1..end];
    (!name.is_empty() && name.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'#'))
        .then_some(end + 1)
}

fn track_tag<'a>(tag: &'a str, open: &mut Vec<&'a str>) {
    let inner = tag.trim_start_matches('<').trim_end_matches('>');
    if inner.starts_with('/') {
        open.pop();
    } else if !inner.ends_with('/') {
        let name = inner
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or_default();
        if !name.is_empty() {
            open.push(name);
        }
    }
}

fn cut(kept: &str, open: &[&str]) -> String {
    let mut out = kept.trim_end().to_owned();
    out.push(ELLIPSIS);
    for name in open.iter().rev() {
        out.push_str("</");
        out.push_str(name);
        out.push('>');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{
        clamp_markup, clamp_plain, clamp_source, clamp_source_full, FULL_SOURCE_TAGS, MAX_CHARS,
        MAX_LINES, SOURCE_CHARS, SOURCE_TAGS,
    };

    #[test]
    fn short_source_is_not_cut() {
        assert_eq!(clamp_source(""), None);
        assert_eq!(clamp_source("<p>a</p>".repeat(100).as_str()), None);
        assert_eq!(clamp_source(&"a".repeat(60_000)), None);
    }

    #[test]
    fn tag_heavy_source_cut_at_limit() {
        let html = "<p>a</p>".repeat(30_000);
        let head = clamp_source(&html).expect("a cut");
        assert!(head.matches('<').count() <= SOURCE_TAGS, "{}", head.len());
        assert!(head.ends_with('>'));
        let html = format!("<b>{}</b>", "line<br>".repeat(30_000));
        assert!(clamp_source(&html).expect("a cut").len() < 3 * SOURCE_TAGS * 8);
    }

    #[test]
    fn oversize_source_cut_at_tag() {
        let html = format!("{}<b>x</b>", "é".repeat(SOURCE_CHARS));
        assert_eq!(clamp_source(&html), Some("é".repeat(SOURCE_CHARS).as_str()));
    }

    #[test]
    fn reply_fallback_text_not_counted() {
        let reply = format!("<mx-reply>{}</mx-reply>", "q".repeat(SOURCE_CHARS * 2));
        assert_eq!(clamp_source(&format!("{reply}<b>hi</b>")), None);
        let shouted = format!("<MX-REPLY>{}</MX-REPLY>", "q".repeat(SOURCE_CHARS * 2));
        assert_eq!(clamp_source(&format!("{shouted}<b>hi</b>")), None);
    }

    #[test]
    fn full_source_raises_tag_limit() {
        assert_eq!(clamp_source_full(""), None);
        assert_eq!(clamp_source_full(&"<p>a</p>".repeat(3_000)), None);
        assert_eq!(clamp_source_full(&"a".repeat(60_000)), None);
        let html = "<p>a</p>".repeat(30_000);
        let head = clamp_source_full(&html).expect("a cut");
        assert_eq!(head.matches('<').count(), FULL_SOURCE_TAGS);
        assert!(head.ends_with('>'));
        assert!(head.len() > clamp_source(&html).expect("a cut").len());
        let edge = "<br>".repeat(FULL_SOURCE_TAGS);
        assert_eq!(clamp_source_full(&edge), None);
        assert!(clamp_source_full(&format!("{edge}<br>")).is_some());
    }

    fn parses(markup: &str) -> bool {
        gtk::pango::parse_markup(markup, '\0').is_ok()
    }

    #[test]
    fn short_text_is_not_cut() {
        assert_eq!(clamp_plain("hello\nworld"), None);
        assert_eq!(clamp_plain(""), None);
        assert_eq!(clamp_markup("<b>hello</b>\nworld"), None);
        assert_eq!(clamp_markup(""), None);
        let edge = "a\n".repeat(MAX_LINES - 1) + "a";
        assert_eq!(clamp_plain(&edge), None);
        assert_eq!(clamp_markup(&edge), None);
        assert!(clamp_plain(&format!("{edge}\na")).is_some());
        assert_eq!(clamp_plain(&"a".repeat(MAX_CHARS)), None);
        assert_eq!(clamp_markup(&"a".repeat(MAX_CHARS)), None);
    }

    #[test]
    fn long_message_cuts_lines() {
        let text = "a\n".repeat(30_000);
        let kept = clamp_plain(&text).expect("a cut");
        assert!(
            kept.lines().count() <= MAX_LINES,
            "{}",
            kept.lines().count()
        );
        assert!(kept.ends_with('…'));
        let markup = clamp_markup(&text).expect("a cut");
        assert!(markup.lines().count() <= MAX_LINES);
    }

    #[test]
    fn long_message_cuts_characters() {
        let text = "é".repeat(MAX_CHARS * 5);
        let kept = clamp_plain(&text).expect("a cut");
        assert_eq!(kept.chars().count(), MAX_CHARS + 1);
        let markup = clamp_markup(&text).expect("a cut");
        assert_eq!(markup.chars().count(), MAX_CHARS + 1);
    }

    #[test]
    fn open_tags_closed_at_cut() {
        let words = "word ".repeat(MAX_CHARS);
        let markup = format!(r##"<b>one <span foreground="#ff0000">{words}</span></b> after"##);
        let kept = clamp_markup(&markup).expect("a cut");
        assert!(parses(&kept), "{kept}");
        assert!(kept.starts_with("<b>one <span foreground=\"#ff0000\">word"));
        assert!(
            kept.ends_with("…</span></b>"),
            "{}",
            &kept[kept.len() - 20..]
        );
        assert!(!kept.contains("after"));
    }

    #[test]
    fn many_tags_skip_character_count() {
        let markup = "<b>x</b>".repeat(MAX_CHARS);
        assert_eq!(clamp_markup(&markup), None);
    }

    #[test]
    fn cut_never_splits_entity_or_tag() {
        let markup = "&amp;".repeat(MAX_CHARS + 50);
        let kept = clamp_markup(&markup).expect("a cut");
        assert!(parses(&kept), "{kept}");
        assert_eq!(kept.matches("&amp;").count(), MAX_CHARS);

        let link = "<a href=\"x\ny\">l</a>\n".repeat(MAX_LINES);
        let kept = clamp_markup(&link).expect("a cut");
        assert_eq!(kept.matches("<a ").count(), kept.matches("</a>").count());
        assert!(kept.ends_with("…") || kept.ends_with("</a>"), "{kept}");
    }

    #[test]
    fn line_block_in_tag_closes() {
        let markup = format!("<tt>{}</tt>", "line\n".repeat(30_000));
        let kept = clamp_markup(&markup).expect("a cut");
        assert!(parses(&kept), "{kept}");
        assert!(kept.ends_with("…</tt>"));
        assert!(kept.matches('\n').count() <= MAX_LINES);
    }
}
