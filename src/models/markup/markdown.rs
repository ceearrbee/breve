//! Converts a `formatted_body` back to Markdown for editing. An edit starts from Markdown
//! that renders the same HTML. Tags Markdown can't express (`<u>`, spoilers) stay as HTML.

use ruma_html::{NodeData, NodeRef};

use super::render::{at_line_edge, attribute, collapse_whitespace};
use crate::domain::matrix_uri::MATRIX_TO as MENTION_PREFIX;

const KEPT_ATTRIBUTES: &[&str] = &[
    "data-mx-spoiler",
    "data-mx-color",
    "data-mx-bg-color",
    "color",
    "src",
    "alt",
    "title",
    "width",
    "height",
    "data-mx-emoticon",
];

/// Empty when only whitespace is left. The caller uses the plain body.
pub(crate) fn html_to_markdown(html: &str) -> String {
    // The walk and the tree's drop recurse once per level. They run on a worker's stack.
    super::on_worker_stack(|| markdown_of(html))
}

fn markdown_of(html: &str) -> String {
    let source = super::clamp::clamp_source_full(html).unwrap_or(html);
    let parsed = crate::support::html::parse(source);
    parsed.sanitize();
    let mut out = String::new();
    for child in parsed.children() {
        write_node(&child, &mut out);
    }
    tidy(&out)
}

fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut newlines = 0;
    for character in text.trim().chars() {
        if character == '\n' {
            newlines += 1;
            if newlines > 2 {
                continue;
            }
        } else {
            newlines = 0;
        }
        out.push(character);
    }
    out
}

fn write_children(node: &NodeRef, out: &mut String) {
    for child in node.children() {
        write_node(&child, out);
    }
}

fn children_text(node: &NodeRef) -> String {
    let mut inner = String::new();
    write_children(node, &mut inner);
    inner
}

fn write_node(node: &NodeRef, out: &mut String) {
    match node.data() {
        NodeData::Text(text) => {
            let collapsed = collapse_whitespace(
                &text.borrow(),
                at_line_edge(node.prev_sibling(), node.parent()),
                at_line_edge(node.next_sibling(), node.parent()),
            );
            push_escaped(out, &collapsed);
        }
        NodeData::Element(element) => write_element(node, element.name.local.as_ref(), out),
        NodeData::Document | NodeData::Other => write_children(node, out),
    }
}

fn write_element(node: &NodeRef, name: &str, out: &mut String) {
    match name {
        "mx-reply" => {}
        "b" | "strong" => wrap(node, "**", out),
        "i" | "em" => wrap(node, "*", out),
        "del" | "s" | "strike" => wrap(node, "~~", out),
        "code" => write_code(&text_content(node), out),
        "pre" => write_fence(node, out),
        "a" => write_link(node, out),
        "br" => out.push('\n'),
        "hr" => block(out, "---"),
        "blockquote" => write_quote(node, out),
        "ul" | "ol" => write_list(node, name == "ol", out),
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            let level = name[1..].parse().unwrap_or(1);
            block(
                out,
                &format!("{} {}", "#".repeat(level), children_text(node).trim()),
            );
        }
        "p" | "div" => block(out, children_text(node).trim()),
        "u" | "sup" | "sub" | "span" | "font" | "img" => write_tag(node, name, out),
        _ => write_children(node, out),
    }
}

fn block(out: &mut String, text: &str) {
    if !out.is_empty() {
        while !out.ends_with("\n\n") {
            out.push('\n');
        }
    }
    out.push_str(text);
    out.push_str("\n\n");
}

fn wrap(node: &NodeRef, marker: &str, out: &mut String) {
    out.push_str(marker);
    write_children(node, out);
    out.push_str(marker);
}

fn text_content(node: &NodeRef) -> String {
    let mut text = String::new();
    for descendant in node.children() {
        match descendant.data() {
            NodeData::Text(part) => text.push_str(&part.borrow()),
            _ => text.push_str(&text_content(&descendant)),
        }
    }
    text
}

fn write_code(code: &str, out: &mut String) {
    let longest = code
        .split(|character| character != '`')
        .map(str::len)
        .max()
        .unwrap_or(0);
    let fence = "`".repeat(longest + 1);
    let pad = if code.starts_with('`') || code.ends_with('`') {
        " "
    } else {
        ""
    };
    out.push_str(&fence);
    out.push_str(pad);
    out.push_str(code);
    out.push_str(pad);
    out.push_str(&fence);
}

fn write_fence(node: &NodeRef, out: &mut String) {
    let language = node
        .children()
        .find_map(|child| attribute(&child, "class"))
        .and_then(|class| {
            class
                .split_whitespace()
                .find_map(|name| name.strip_prefix("language-").map(str::to_owned))
        })
        .unwrap_or_default();
    let code = text_content(node);
    let fence = if code.contains("```") { "~~~" } else { "```" };
    let newline = if code.ends_with('\n') { "" } else { "\n" };
    block(out, &format!("{fence}{language}\n{code}{newline}{fence}"));
}

fn write_link(node: &NodeRef, out: &mut String) {
    let inner = children_text(node);
    let Some(href) = attribute(node, "href") else {
        out.push_str(&inner);
        return;
    };
    // A link whose text is only its URL becomes the bare URL, which the app linkifies.
    let shown = inner.replace('\\', "");
    if !href.starts_with(MENTION_PREFIX)
        && (shown == href || shown == href.trim_start_matches("mailto:"))
    {
        out.push_str(&href);
        return;
    }
    let target = if href.contains([' ', '(', ')', '<', '>']) {
        format!("<{}>", href.replace(['<', '>'], ""))
    } else {
        href
    };
    out.push('[');
    out.push_str(&inner);
    out.push_str("](");
    out.push_str(&target);
    out.push(')');
}

fn write_quote(node: &NodeRef, out: &mut String) {
    let inner = tidy(&children_text(node));
    let quoted: Vec<String> = inner
        .lines()
        .map(|line| {
            if line.is_empty() {
                ">".to_owned()
            } else {
                format!("> {line}")
            }
        })
        .collect();
    block(out, &quoted.join("\n"));
}

fn write_list(node: &NodeRef, ordered: bool, out: &mut String) {
    let mut number: u32 = attribute(node, "start")
        .and_then(|start| start.parse().ok())
        .unwrap_or(1);
    let mut items = Vec::new();
    let mut loose = false;
    for item in node.children() {
        if item
            .as_element()
            .is_none_or(|element| element.name.local.as_ref() != "li")
        {
            continue;
        }
        let marker = if ordered {
            format!("{number}. ")
        } else {
            "- ".to_owned()
        };
        number = number.saturating_add(1);
        let text = list_item_text(&item);
        loose |= text.contains("\n\n");
        let indent = " ".repeat(marker.len());
        let mut lines = text.lines();
        let mut written = format!("{marker}{}", lines.next().unwrap_or_default());
        for line in lines {
            written.push('\n');
            if !line.is_empty() {
                written.push_str(&indent);
                written.push_str(line);
            }
        }
        items.push(written);
    }
    let separator = if loose { "\n\n" } else { "\n" };
    block(out, &items.join(separator));
}

// A nested list starts on the next line. A tight list stays tight.
fn list_item_text(item: &NodeRef) -> String {
    let mut text = String::new();
    for child in item.children() {
        let nested = child
            .as_element()
            .is_some_and(|element| matches!(element.name.local.as_ref(), "ul" | "ol"));
        if nested {
            let mut list = String::new();
            write_node(&child, &mut list);
            let trimmed = text.trim_end().len();
            text.truncate(trimmed);
            text.push('\n');
            text.push_str(list.trim());
        } else {
            write_node(&child, &mut text);
        }
    }
    tidy(&text)
}

fn write_tag(node: &NodeRef, name: &str, out: &mut String) {
    let mut attributes = String::new();
    for kept in KEPT_ATTRIBUTES {
        if let Some(value) = attribute(node, kept) {
            attributes.push(' ');
            attributes.push_str(kept);
            if !value.is_empty() || *kept != "data-mx-spoiler" {
                attributes.push_str("=\"");
                attributes.push_str(&value.replace('&', "&amp;").replace('"', "&quot;"));
                attributes.push('"');
            }
        }
    }
    // A span with no attribute the composer keeps becomes plain text.
    if matches!(name, "span" | "font") && attributes.is_empty() {
        write_children(node, out);
        return;
    }
    out.push('<');
    out.push_str(name);
    out.push_str(&attributes);
    out.push('>');
    if name == "img" {
        return;
    }
    write_children(node, out);
    out.push_str("</");
    out.push_str(name);
    out.push('>');
}

// Escapes characters Markdown would read as formatting. A collapsed text node holds no line
// break.
fn push_escaped(out: &mut String, text: &str) {
    let line_start = out.is_empty() || out.ends_with('\n');
    let chars: Vec<char> = text.chars().collect();
    for (index, &character) in chars.iter().enumerate() {
        let before = index.checked_sub(1).map(|i| chars[i]);
        let after = chars.get(index + 1).copied();
        let head = &chars[..index];
        if needs_escape(character, before, after, line_start && head.is_empty())
            || (line_start && opens_a_numbered_list(character, head))
        {
            out.push('\\');
        }
        out.push(character);
    }
}

fn needs_escape(character: char, before: Option<char>, after: Option<char>, first: bool) -> bool {
    let alphanumeric = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    match character {
        '\\' | '`' | '*' | '[' | ']' | '~' => true,
        // An underscore inside a word isn't emphasis.
        '_' => !(alphanumeric(before) && alphanumeric(after)),
        '<' => after.is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?')),
        '&' => after.is_some_and(|c| c.is_ascii_alphabetic() || c == '#'),
        '#' | '>' | '-' | '+' | '=' => first,
        _ => false,
    }
}

// True for `1.` or `1)` at the start of a line, with `head` the digits before `character`.
fn opens_a_numbered_list(character: char, head: &[char]) -> bool {
    matches!(character, '.' | ')') && !head.is_empty() && head.iter().all(char::is_ascii_digit)
}

#[cfg(test)]
mod tests {
    use super::super::markdown_to_html;
    use super::*;

    const SAMPLES: &[&str] = &[
        "**bold** and *slanted* and ~~gone~~",
        "a `code` b and ``tick ` inside``",
        "```rust\nfn main() {}\n```",
        "[a link](https://example.org/a_b) here",
        "[Bob](https://matrix.to/#/@bob:example.org) hi",
        "> quoted\n> again\n\nthe answer",
        "- one\n- two\n  - nested\n- three",
        "3. third\n4. fourth",
        "# Title\n\nsome *text*",
        "line one\nline **two**",
        "5 \\* 3 = 15 and snake_case_name with *style*",
        "<u>under</u> the *line*",
        "**a** 1\\. not a list",
        "text <span data-mx-spoiler>hidden</span> *more*",
        "a\n\n---\n\nb *c*",
    ];

    #[test]
    fn samples_round_trip_html() {
        for sample in SAMPLES {
            let html = markdown_to_html(sample).unwrap_or_else(|| panic!("no HTML: {sample}"));
            let markdown = html_to_markdown(&html);
            let again = markdown_to_html(&markdown);
            assert_eq!(
                again.as_deref(),
                Some(html.as_str()),
                "{sample:?} -> {markdown:?}"
            );
        }
    }

    #[test]
    fn simple_tags_read_as_markdown() {
        assert_eq!(html_to_markdown("<b>x</b> and <em>y</em>"), "**x** and *y*");
        assert_eq!(html_to_markdown("<del>gone</del>"), "~~gone~~");
        assert_eq!(html_to_markdown("a<br>b"), "a\nb");
    }

    #[test]
    fn mention_becomes_markdown_link() {
        let html = r#"<a href="https://matrix.to/#/@bob:example.org">Bob</a>: hi"#;
        assert_eq!(
            html_to_markdown(html),
            "[Bob](https://matrix.to/#/@bob:example.org): hi"
        );
    }

    #[test]
    fn url_link_becomes_bare_url() {
        let html = r#"see <a href="https://example.org">https://example.org</a>"#;
        assert_eq!(html_to_markdown(html), "see https://example.org");
    }

    #[test]
    fn reply_fallback_goes() {
        let html = "<mx-reply><blockquote>old</blockquote></mx-reply><b>new</b>";
        assert_eq!(html_to_markdown(html), "**new**");
    }

    #[test]
    fn markdown_syntax_escaped() {
        assert_eq!(html_to_markdown("<b>2 * 3</b>"), "**2 \\* 3**");
        assert_eq!(html_to_markdown("<p># not a title</p>"), "\\# not a title");
        assert_eq!(html_to_markdown("<i>snake_case</i>"), "*snake_case*");
        assert_eq!(html_to_markdown("<i>a &lt;b&gt; c</i>"), "*a \\<b> c*");
    }

    #[test]
    fn spoiler_color_stay_html() {
        assert_eq!(
            html_to_markdown(r#"<span data-mx-spoiler="plot">it ends</span>"#),
            r#"<span data-mx-spoiler="plot">it ends</span>"#
        );
        // The sanitizer turns the color of `<font>` into a `data-mx-color` span.
        assert_eq!(
            html_to_markdown(r##"<font color="#ff0000">red</font>"##),
            r##"<span data-mx-color="#ff0000">red</span>"##
        );
    }

    #[test]
    fn deep_nesting_small_stack() {
        // The sanitizer drops elements from depth 100. The text sits at 99.
        let depth = crate::support::html::MAX_DEPTH;
        let html = format!(
            "{}x{}{}",
            "<blockquote>".repeat(99),
            "<blockquote>".repeat(depth - 99),
            "</blockquote>".repeat(depth)
        );
        let markdown = std::thread::Builder::new()
            .stack_size(64 * 1024)
            .spawn(move || html_to_markdown(&html))
            .expect("a thread")
            .join()
            .expect("no overflow");
        assert!(
            markdown.starts_with('>') && markdown.ends_with('x'),
            "{markdown}"
        );
    }

    #[test]
    fn list_from_max_number_converts() {
        let markdown = html_to_markdown(r#"<ol start="4294967295"><li>a</li><li>b</li></ol>"#);
        assert!(markdown.starts_with("4294967295. a"));
    }

    #[test]
    fn only_whitespace_is_empty() {
        assert_eq!(html_to_markdown("<p> </p>\n"), "");
    }
}
