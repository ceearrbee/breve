//! Parses HTML sent by other users. The `ruma-html` tree frees itself recursively, so 16 000
//! nested levels (one 64 KB event) need the deep stack of the runtime workers (`support::runtime`).

/// Depth at which [`within_depth`] cuts. The tag bound of `models::markup` and the worker stack
/// are the real limits. This scan only trims typical attacks: foreign content, empty or bogus
/// comments and ignored end tags can nest deeper than it sees.
pub(crate) const MAX_DEPTH: usize = 512;

// Elements with no end tag add no depth.
const VOID: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

// Elements that HTML closes on the end tag of an element under them.
const IMPLIED: [&str; 16] = [
    "dd", "dt", "li", "optgroup", "option", "p", "rb", "rp", "rt", "rtc", "td", "th", "tr",
    "tbody", "thead", "tfoot",
];

// HTML closes an unclosed paragraph, item or cell when the next one starts.
fn closes_on_start(top: &str, name: &str) -> bool {
    match name {
        "p" | "li" | "rb" | "rp" | "rt" | "rtc" | "option" => top == name,
        "dd" | "dt" => matches!(top, "dd" | "dt"),
        // Nested groups nest in the tree. Only an option closes.
        "optgroup" => top == "option",
        "td" | "th" => matches!(top, "td" | "th"),
        "tr" => matches!(top, "td" | "th" | "tr"),
        _ => false,
    }
}

/// `html` up to the first start tag that a scan puts deeper than [`MAX_DEPTH`]. The scan reads
/// tags like the HTML tokenizer: a name ends at a space, `/` or `>`, a quoted value can hold
/// `>`, and a comment is no tag. An end tag lowers the depth only when it closes the open
/// element at the top, or one under elements whose end tags HTML implies. This does not
/// bound the tree depth (see [`MAX_DEPTH`]).
pub(crate) fn within_depth(html: &str) -> &str {
    let bytes = html.as_bytes();
    let mut open: Vec<String> = Vec::new();
    let mut at = 0;
    while let Some(found) = html[at..].find('<') {
        let start = at + found;
        let next = bytes.get(start + 1).copied();
        if html[start..].starts_with("<!--") {
            at = html[start + 4..]
                .find("-->")
                .map_or(html.len(), |end| start + 4 + end + 3);
            continue;
        }
        let (closing, name_at) = match next {
            Some(b'/') => (true, start + 2),
            Some(b'!' | b'?') => {
                at = tag_end(html, start + 1);
                continue;
            }
            _ => (false, start + 1),
        };
        if !bytes.get(name_at).is_some_and(u8::is_ascii_alphabetic) {
            // Text, or a bogus comment after `</`.
            at = if closing {
                tag_end(html, name_at)
            } else {
                start + 1
            };
            continue;
        }
        let name = tag_name(&html[name_at..]);
        let end = tag_end(html, name_at);
        if closing {
            close(&mut open, &name);
        } else if !VOID.contains(&name.as_str()) {
            while open.last().is_some_and(|top| closes_on_start(top, &name)) {
                open.pop();
            }
            // HTML ignores `/>` on an element that is not void and nests it.
            open.push(name);
            if open.len() > MAX_DEPTH {
                return &html[..start];
            }
        }
        at = end;
    }
    html
}

fn tag_name(rest: &str) -> String {
    rest.chars()
        .take_while(|c| !c.is_ascii_whitespace() && *c != '/' && *c != '>')
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

// The index after the `>` that ends the tag from `from`. A quoted value after `=`
// can hold `>`.
fn tag_end(html: &str, from: usize) -> usize {
    let mut quote: Option<char> = None;
    let mut after_equals = false;
    for (index, c) in html[from..].char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            None if c == '>' => return from + index + 1,
            None if after_equals && (c == '"' || c == '\'') => quote = Some(c),
            _ => {}
        }
        if quote.is_none() && !c.is_ascii_whitespace() {
            after_equals = c == '=';
        }
    }
    html.len()
}

// Closes `name` where it is open at the top, or only under implied elements.
fn close(open: &mut Vec<String>, name: &str) {
    let Some(position) = open.iter().rposition(|element| element == name) else {
        return;
    };
    if open[position + 1..]
        .iter()
        .all(|element| IMPLIED.contains(&element.as_str()))
    {
        open.truncate(position);
    }
}

/// Parses `html`, cut at [`MAX_DEPTH`].
pub(crate) fn parse(html: &str) -> ruma_html::Html {
    ruma_html::Html::parse(within_depth(html))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unclosed_tags_keep_usual_body() {
        for body in [
            "<p>a".repeat(MAX_DEPTH * 2),
            format!("<ul>{}</ul>", "<li>a".repeat(MAX_DEPTH * 2)),
            format!("<table>{}</table>", "<tr><td>a<td>b".repeat(MAX_DEPTH)),
            "<dt>a<dd>b".repeat(MAX_DEPTH),
        ] {
            assert_eq!(within_depth(&body), body);
        }
        let nested = "<p><b>".repeat(MAX_DEPTH * 2);
        assert_ne!(within_depth(&nested), nested);
    }

    #[test]
    fn deep_body_cut_usual_stays() {
        let usual = "<p>a<br>b<img src=\"x\"/><!-- c --><b>d</b></p><ul><li>e</li></ul>";
        let fooled = "<b/>".repeat(MAX_DEPTH + 10);
        assert_eq!(within_depth(&fooled), "<b/>".repeat(MAX_DEPTH));
        assert_eq!(within_depth(usual), usual);
        let deep = format!(
            "{}x{}",
            "<div>".repeat(MAX_DEPTH + 10),
            "</div>".repeat(MAX_DEPTH + 10)
        );
        assert_eq!(within_depth(&deep), "<div>".repeat(MAX_DEPTH));
        let closed = "<span></span>".repeat(MAX_DEPTH * 3);
        assert_eq!(within_depth(&closed), closed);
    }

    // Worst-case 64 KB bodies must parse, render and drop on a runtime worker and a 1 MiB thread.
    #[test]
    fn worst_body_stops_no_thread() {
        let bodies = [
            "<b/>".repeat(65_536 / 4),
            "<<div>".repeat(65_536 / 6),
            "<div></span>".repeat(65_536 / 12),
            "<s title=\"></s>\">".repeat(65_536 / 18),
            // Shapes the tag scan doesn't count as levels. The tag-count cut (`models::markup`) and
            // the stack bound them.
            format!("<svg>{}", "<wbr>".repeat(65_536 / 5)),
            "<!--><b>-->".repeat(65_536 / 11),
            "<!x=\"><b>\">".repeat(65_536 / 12),
            "<rt><li></rt><rt><dd></rt>".repeat(65_536 / 26),
        ];
        for body in bodies.clone() {
            let parsed = crate::support::runtime::block_on_worker(async move {
                let rendered = crate::models::html_to_body_full(&body, false);
                drop(rendered);
                ruma_html::sanitize_html(
                    &body,
                    ruma_html::HtmlSanitizerMode::Compat,
                    ruma_html::RemoveReplyFallback::Yes,
                )
                .len()
            });
            assert!(parsed < usize::MAX);
        }
        let main = std::thread::Builder::new()
            .stack_size(1024 * 1024)
            .spawn(move || {
                for body in &bodies {
                    let _ = crate::models::html_to_body_full(body, false);
                    let _ = crate::models::caption_to_pango(body, false);
                }
            })
            .expect("a thread");
        assert!(main.join().is_ok());
    }

    fn real_depth(html: &ruma_html::Html) -> usize {
        let mut deepest = 0;
        let mut stack: Vec<(ruma_html::NodeRef, usize)> =
            html.children().map(|child| (child, 1)).collect();
        while let Some((node, depth)) = stack.pop() {
            deepest = deepest.max(depth);
            stack.extend(node.children().map(|child| (child, depth + 1)));
        }
        deepest
    }

    // Stray end tags and a `<` before a tag must not lower the count.
    #[test]
    fn crafted_bodies_respect_max_depth() {
        let bodies = [
            "<<div>".repeat(5_000),
            "<div></span>".repeat(5_000),
            "<div></x></b></i>".repeat(5_000),
            "<s title=\"></s>\">".repeat(5_000),
            "<div><<</div".repeat(5_000),
        ];
        let deepest = std::thread::Builder::new()
            .stack_size(256 * 1024 * 1024)
            .spawn(move || {
                bodies
                    .iter()
                    .map(|body| real_depth(&parse(body)))
                    .collect::<Vec<_>>()
            })
            .expect("a thread")
            .join()
            .expect("no panic");
        for (index, depth) in deepest.into_iter().enumerate() {
            assert!(depth <= MAX_DEPTH + 2, "body {index}: {depth}");
        }
    }

    #[test]
    fn twenty_thousand_levels_parse() {
        let html = format!("{}x{}", "<div>".repeat(20_000), "</div>".repeat(20_000));
        let parsed = parse(&html);
        assert!(parsed.children().next().is_some());
    }
}
