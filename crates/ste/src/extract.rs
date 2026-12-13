// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Pull the prose out of a source file and mask the Untouchables that rules 1.5 and 8.6 protect (code,
//! identifiers, quoted errors, paths, commands, proper nouns). Checks run on masked text, where such a token is one [`MASK`].

pub const MASK: &str = "X";

#[derive(Debug, Clone)]
pub struct Span {
    pub line: usize,
    pub text: String,
    /// Whether the writer must obey the 20-word limit rather than the 25-word
    /// one. A doc comment describes; a user-facing instruction commands.
    pub procedural: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Rust,
    Blueprint,
    Markdown,
    Metainfo,
    Mallard,
    Desktop,
    Css,
    /// The settings schema, whose summaries and descriptions dconf Editor shows.
    Gschema,
}

impl Kind {
    /// The kind of `path`, or `None` if the gate doesn't read it. The two `.in` templates are told
    /// apart by the name before the suffix; the match runs on the whole path rather than the
    /// extension.
    pub fn of(path: &str) -> Option<Self> {
        let suffixes = [
            (".metainfo.xml.in", Self::Metainfo),
            (".page", Self::Mallard),
            (".desktop.in", Self::Desktop),
            (".gschema.xml", Self::Gschema),
            (".rs", Self::Rust),
            (".blp", Self::Blueprint),
            (".md", Self::Markdown),
            (".css", Self::Css),
        ];
        suffixes
            .into_iter()
            .find_map(|(suffix, kind)| path.strip_suffix(suffix).map(|_| kind))
    }
}

pub fn spans(kind: Kind, source: &str) -> Vec<Span> {
    match kind {
        Kind::Rust => rust_spans(source),
        Kind::Blueprint => blueprint_spans(source),
        Kind::Markdown => markdown_spans(source),
        Kind::Metainfo => metainfo_spans(source),
        Kind::Mallard => mallard_spans(source),
        Kind::Desktop => desktop_spans(source),
        Kind::Css => css_spans(source),
        Kind::Gschema => gschema_spans(source),
    }
}

// Comments and translatable strings in Rust. The SPDX header is a license tag, not prose; it is
// dropped. Consecutive comment lines join into one span, because a sentence often runs across
// them. An empty comment line ends the span, because a module doc separates its paragraphs that
// way.
fn rust_spans(source: &str) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut run: Option<Span> = None;
    for (index, raw) in source.lines().enumerate() {
        let line = raw.trim_start();
        let comment = comment_body(line);
        match comment {
            Some(body) if body.trim().is_empty() => {
                if let Some(span) = run.take() {
                    spans.push(span);
                }
            }
            Some(body) if !body.trim_start().starts_with("SPDX-") => match run.as_mut() {
                Some(span) => {
                    span.text.push(' ');
                    span.text.push_str(body.trim());
                }
                None => {
                    run = Some(Span {
                        line: index + 1,
                        text: body.trim().to_owned(),
                        procedural: false,
                    });
                }
            },
            _ => {
                if let Some(span) = run.take() {
                    spans.push(span);
                }
            }
        }
    }
    spans.extend(run);
    spans.extend(gettext_spans(source));
    spans.retain(|span| !span.text.trim().is_empty());
    spans
}

fn comment_body(line: &str) -> Option<&str> {
    for marker in ["///", "//!", "//"] {
        if let Some(rest) = line.strip_prefix(marker) {
            return Some(rest);
        }
    }
    None
}

// Every translatable string in `source`. The literal often starts on the line after `gettext(`,
// and `rustfmt` splits a long one across lines with a trailing backslash. A line-by-line scan
// misses both; this reads the whole file.
fn gettext_spans(source: &str) -> Vec<Span> {
    let mut spans = Vec::new();
    // `N_(` marks a literal in a table that is translated when it is displayed.
    for opener in ["gettext(", "ngettext(", "N_("] {
        let mut from = 0;
        while let Some(at) = source[from..].find(opener) {
            let start = from + at + opener.len();
            from = start;
            if let Some(text) = string_after(&source[start..]) {
                spans.push(Span {
                    line: line_of(source, start),
                    text,
                    procedural: true,
                });
            }
        }
    }
    spans
}

fn line_of(source: &str, offset: usize) -> usize {
    source[..offset].lines().count().max(1)
}

// The contents of the next string literal in `rest`, if one starts before any other code does. A
// backslash at the end of a line joins the two parts, and `rustfmt` indents the second; the
// joined text needs its leading spaces removed.
fn string_after(rest: &str) -> Option<String> {
    let opening = rest.find(|c: char| !c.is_whitespace())?;
    let body = rest[opening..].strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next() {
                // A line continuation: drop it and the indent that follows.
                Some('\n') => {
                    let mut lookahead = chars.clone();
                    while lookahead.clone().next() == Some(' ') {
                        lookahead.next();
                        chars.next();
                    }
                }
                Some('n' | 't') => out.push(' '),
                Some(escaped) => out.push(escaped),
                None => break,
            },
            other => out.push(other),
        }
    }
    None
}

// Comments in a stylesheet. Each `/* */` block is a span, and an empty line in a block is a
// paragraph break, as in [`rust_spans`]. The SPDX header is a license tag and is dropped.
fn css_spans(source: &str) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut from = 0;
    while let Some(open) = source[from..].find("/*") {
        let start = from + open + 2;
        let Some(close) = source[start..].find("*/") else {
            break;
        };
        let first_line = line_of(source, start);
        let mut run: Option<Span> = None;
        for (index, raw) in source[start..start + close].lines().enumerate() {
            let body = raw.trim().trim_start_matches('*').trim();
            if body.is_empty() || body.starts_with("SPDX-") {
                spans.extend(run.take());
                continue;
            }
            match run.as_mut() {
                Some(span) => {
                    span.text.push(' ');
                    span.text.push_str(body);
                }
                None => {
                    run = Some(Span {
                        line: first_line + index,
                        text: body.to_owned(),
                        procedural: false,
                    });
                }
            }
        }
        spans.extend(run);
        from = start + close + 2;
    }
    spans
}

fn blueprint_spans(source: &str) -> Vec<Span> {
    let mut spans = Vec::new();
    for (index, raw) in source.lines().enumerate() {
        let line = raw.trim_start();
        if let Some(body) = line.strip_prefix("//") {
            if !body.trim_start().starts_with("SPDX-") {
                spans.push(Span {
                    line: index + 1,
                    text: body.trim().to_owned(),
                    procedural: false,
                });
            }
            continue;
        }
        let mut rest = raw;
        while let Some(at) = rest.find("_(") {
            rest = &rest[at + 2..];
            if let Some(text) = string_after(rest) {
                spans.push(Span {
                    line: index + 1,
                    text,
                    procedural: true,
                });
            }
        }
    }
    spans.retain(|span| !span.text.trim().is_empty());
    spans
}

// Body text in Markdown. Fenced code blocks, tables and headings are not
// prose; a table cell is a label and a fence is a command.
fn markdown_spans(source: &str) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut fenced = false;
    for (index, raw) in source.lines().enumerate() {
        let line = raw.trim();
        if line.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced || line.is_empty() || line.starts_with('#') || line.starts_with('|') {
            continue;
        }
        // An indented block is a code sample, not a paragraph.
        if raw.starts_with("    ") && !raw.trim_start().starts_with(['-', '*']) {
            continue;
        }
        spans.push(Span {
            line: index + 1,
            text: strip_list_marker(line).to_owned(),
            procedural: false,
        });
    }
    spans.retain(|span| !span.text.trim().is_empty());
    spans
}

fn strip_list_marker(line: &str) -> &str {
    let trimmed = line.trim_start_matches(['-', '*', '+']).trim_start();
    match trimmed.find(". ") {
        Some(at) if trimmed[..at].chars().all(char::is_numeric) && at > 0 => &trimmed[at + 2..],
        _ => trimmed,
    }
}

fn metainfo_spans(source: &str) -> Vec<Span> {
    const TAGS: [&str; 4] = ["p", "li", "summary", "name"];
    let mut spans = Vec::new();
    for (index, raw) in source.lines().enumerate() {
        for tag in TAGS {
            if let Some(text) = tag_text(raw.trim(), tag) {
                spans.push(Span {
                    line: index + 1,
                    text,
                    procedural: false,
                });
            }
        }
    }
    spans.retain(|span| !span.text.trim().is_empty());
    spans
}

// The prose of a Mallard help page. A `<p>` in a help page wraps over several lines; the
// line-by-line reading that [`metainfo_spans`] uses would see a fragment of each sentence and
// measure none of them. This joins an element before measuring it. An inline tag, such as
// `<code>` or `<gui>`, loses its tag and keeps its text. The word inside is what the user reads,
// and rule 1.5 counts an identifier as one word.
fn mallard_spans(source: &str) -> Vec<Span> {
    const TAGS: [&str; 3] = ["p", "title", "desc"];
    let mut spans = Vec::new();
    for tag in TAGS {
        let open = format!("<{tag}>");
        let close = format!("</{tag}>");
        let mut from = 0usize;
        while let Some(offset) = source[from..].find(&open) {
            let start = from + offset;
            let Some(end) = source[start..].find(&close).map(|e| start + e) else {
                break;
            };
            let inner = &source[start + open.len()..end];
            from = end + close.len();
            spans.push(Span {
                line: source[..start].lines().count(),
                text: strip_inline_tags(inner),
                procedural: false,
            });
        }
    }
    spans.retain(|span| !span.text.trim().is_empty());
    spans.sort_by_key(|span| span.line);
    spans
}

// `inner` with every tag removed and runs of whitespace collapsed; a sentence wrapped over
// three lines measures as one sentence.
fn strip_inline_tags(inner: &str) -> String {
    let mut out = String::with_capacity(inner.len());
    let mut depth = 0usize;
    for ch in inner.chars() {
        match ch {
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn tag_text(line: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = line.find(&open)? + open.len();
    let end = line.find(&close)?;
    (end > start).then(|| line[start..end].to_owned())
}

// The `<summary>` and `<description>` of each key. A description can wrap over lines; the scan
// runs over the whole source and joins the lines.
fn gschema_spans(source: &str) -> Vec<Span> {
    const TAGS: [&str; 2] = ["summary", "description"];
    let mut spans = Vec::new();
    for tag in TAGS {
        let open = format!("<{tag}>");
        let close = format!("</{tag}>");
        let mut rest = source;
        let mut offset = 0;
        while let Some(start) = rest.find(&open) {
            let body_start = start + open.len();
            let Some(length) = rest[body_start..].find(&close) else {
                break;
            };
            let text = rest[body_start..body_start + length]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let line = source[..offset + start].matches('\n').count() + 1;
            if !text.is_empty() {
                spans.push(Span {
                    line,
                    text,
                    procedural: false,
                });
            }
            let end = body_start + length + close.len();
            offset += end;
            rest = &rest[end..];
        }
    }
    spans.sort_by_key(|span| span.line);
    spans
}

// The prose keys of the desktop entry. `Name` is the product name; it is
// left alone.
fn desktop_spans(source: &str) -> Vec<Span> {
    const KEYS: [&str; 2] = ["Comment=", "GenericName="];
    source
        .lines()
        .enumerate()
        .filter_map(|(index, line)| {
            KEYS.iter().find_map(|key| {
                line.strip_prefix(key).map(|text| Span {
                    line: index + 1,
                    text: text.to_owned(),
                    procedural: false,
                })
            })
        })
        .collect()
}

/// Replace every Untouchable token in `text` with [`MASK`]. Bracketed and quoted spans go first,
/// because an identifier inside one must not be masked twice and split the span.
pub fn mask(text: &str) -> String {
    let masked = mask_entities(text);
    let masked = mask_delimited(&masked, '`', '`');
    // Quoted text is masked so a document can name the wrong form:
    // `Write "color", not "colour"`.
    let masked = mask_delimited(&masked, '"', '"');
    let masked = mask_delimited(&masked, '<', '>');
    let masked = mask_delimited(&masked, '{', '}');
    masked
        .split_whitespace()
        .map(|token| {
            if is_untouchable(token) {
                MASK.to_owned()
            } else {
                token.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

// Replace each XML character entity with [`MASK`]. A blueprint label writes `&` as `&amp;`;
// without this step the trailing semicolon of the entity reads as text.
fn mask_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        let after = &rest[start + 1..];
        let end = after.find(';').filter(|end| {
            after[..*end]
                .chars()
                .all(|c| c.is_alphanumeric() || c == '#')
                && *end > 0
        });
        let Some(end) = end else {
            out.push_str(&rest[..=start]);
            rest = after;
            continue;
        };
        out.push_str(&rest[..start]);
        out.push_str(MASK);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

// Replace each `open`..`close` span with [`MASK`]. An unclosed opener is left
// as written rather than swallowing the rest of the line.
fn mask_delimited(text: &str, open: char, close: char) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(open) {
        let after = &rest[start + open.len_utf8()..];
        let Some(end) = after.find(close) else { break };
        out.push_str(&rest[..start]);
        out.push_str(MASK);
        rest = &after[end + close.len_utf8()..];
    }
    out.push_str(rest);
    out
}

// Whether `token` is code, an identifier, a path, a number or a placeholder
// rather than a word of English.
fn is_untouchable(token: &str) -> bool {
    let core = token.trim_matches(|c: char| !c.is_alphanumeric() && c != '_');
    if core.is_empty() {
        return true;
    }
    core.contains('_')
        || core.contains("::")
        || core.contains('/')
        || core.contains('\\')
        || core.starts_with("http")
        || core.chars().next().is_some_and(char::is_numeric)
        // A dotted path such as `Adw.Carousel`, but not the end of a sentence.
        || core.matches('.').count() > 0 && core.chars().any(char::is_uppercase)
        // camelCase or an all-capitals constant.
        || (core.chars().any(char::is_uppercase) && core.chars().skip(1).any(char::is_uppercase))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entity_masks_whole() {
        let masked = mask("Account &amp; Encryption");
        assert!(!masked.contains(';'), "{masked}");
    }

    #[test]
    fn bare_ampersand_survives() {
        assert!(mask("Send & receive").contains("receive"));
    }

    #[test]
    fn quoted_text_masks_whole() {
        let masked = mask("Write \"color\", not \"colour\".");
        assert!(!masked.contains("colour"), "{masked}");
    }

    #[test]
    fn backticked_command_masks_whole() {
        assert_eq!(mask("Run `just check` now."), "Run X now.");
    }

    #[test]
    fn blueprint_comment_vs_string() {
        let source = "// A note about the row.\nGtk.Label { label: _(\"Open the room\"); }\n";
        let spans = spans(Kind::Blueprint, source);
        assert_eq!(spans.len(), 2);
        assert!(!spans[0].procedural, "a comment describes");
        assert!(spans[1].procedural, "a label instructs");
    }

    #[test]
    fn string_on_next_line_found() {
        let source = "let x = gettextrs::gettext(\n    \"Open the room\",\n);\n";
        let spans = spans(Kind::Rust, source);
        assert!(
            spans.iter().any(|span| span.text == "Open the room"),
            "{spans:?}"
        );
    }

    #[test]
    fn split_literal_drops_indent() {
        let source = "gettext(\n    \"The list holds your \\\n     conversations.\",\n)";
        let spans = spans(Kind::Rust, source);
        let found = spans.iter().find(|span| span.procedural).expect("a string");
        assert_eq!(found.text, "The list holds your conversations.");
    }

    #[test]
    fn blank_comment_line_breaks_paragraph() {
        let source = "//! One. Two.\n//!\n//! Three. Four.\n";
        let spans = spans(Kind::Rust, source);
        assert_eq!(spans.len(), 2, "{spans:?}");
        assert_eq!(spans[0].text, "One. Two.");
        assert_eq!(spans[1].text, "Three. Four.");
    }

    #[test]
    fn css_comment_block_one_span() {
        let source = "/* SPDX-FileCopyrightText: 2026 someone */\n.a { color: red; }\n\n/* The first\n   line. */\n.b {}\n";
        let spans = spans(Kind::Css, source);
        assert_eq!(spans.len(), 1, "{spans:?}");
        assert_eq!(spans[0].text, "The first line.");
        assert_eq!(spans[0].line, 4);
        assert!(!spans[0].procedural);
    }

    #[test]
    fn css_blank_line_breaks_paragraph() {
        let source = "/*\n * One.\n *\n * Two.\n */\n";
        let spans = spans(Kind::Css, source);
        let texts: Vec<&str> = spans.iter().map(|span| span.text.as_str()).collect();
        assert_eq!(texts, ["One.", "Two."]);
        assert_eq!(spans[1].line, 4);
    }

    #[test]
    fn spdx_header_not_prose() {
        let source = "// SPDX-FileCopyrightText: 2026 someone\n// A real comment.\n";
        let spans = spans(Kind::Rust, source);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].text, "A real comment.");
    }

    #[test]
    fn help_sentence_joined_before_measure() {
        let page = "<page>\n  <title>Get started</title>\n  <p>One two three\n  four five six\n  seven.</p>\n</page>";
        let spans = spans(Kind::Mallard, page);
        let texts: Vec<&str> = spans.iter().map(|s| s.text.as_str()).collect();
        assert!(texts.contains(&"Get started"), "{texts:?}");
        assert!(
            texts.contains(&"One two three four five six seven."),
            "the wrapped sentence was not joined: {texts:?}"
        );
    }

    #[test]
    fn inline_tag_keeps_word() {
        let page = r"<p>Press <key>Enter</key> in the <gui>Chat</gui> page.</p>";
        let spans = spans(Kind::Mallard, page);
        assert_eq!(spans[0].text, "Press Enter in the Chat page.");
    }

    #[test]
    fn help_page_descriptive() {
        let spans = spans(Kind::Mallard, "<p>A sentence.</p>");
        assert!(!spans[0].procedural);
    }

    #[test]
    fn schema_description_one_span() {
        let source = "<schemalist>\n  <key>\n    <summary>Play a sound</summary>\n    <description>\n      When true, the app\n      plays it.\n    </description>\n  </key>\n</schemalist>\n";
        let spans = spans(Kind::Gschema, source);
        let texts: Vec<(usize, &str)> = spans
            .iter()
            .map(|span| (span.line, span.text.as_str()))
            .collect();
        assert_eq!(
            texts,
            [(3, "Play a sound"), (4, "When true, the app plays it.")]
        );
        assert_eq!(
            Kind::of("data/io.github.ceearrbee.Breve.gschema.xml"),
            Some(Kind::Gschema)
        );
    }
}
