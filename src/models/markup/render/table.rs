//! Tables and math in messages. Pango has neither, so a narrow table is padded monospace text, a
//! wide one has separators only, and math with no readable fallback shows its TeX source.

use ruma_html::NodeRef;

use super::{attribute, push_escaped, render_children, Render};

// Characters in a row. A wider row would wrap and lose its columns.
const ALIGNED_WIDTH: usize = 60;
const SEPARATOR: &str = " │ ";

struct Cell {
    markup: String,
    width: usize,
}

fn named(node: &NodeRef, names: &[&str]) -> bool {
    node.as_element()
        .is_some_and(|element| names.contains(&element.name.local.as_ref()))
}

pub(super) fn render_table(table: &NodeRef, ctx: &Render, out: &mut String) {
    let mut rows = Vec::new();
    let mut start_line = !out.is_empty() && !out.ends_with('\n');
    // Captions show above the rows wherever they are, so they also render first: each mention
    // takes the next avatar.
    for child in table.children().filter(|child| named(child, &["caption"])) {
        let caption = one_line(&child, ctx);
        if !caption.is_empty() {
            if std::mem::take(&mut start_line) {
                out.push('\n');
            }
            out.push_str(&caption);
            out.push('\n');
        }
    }
    for child in table.children() {
        if named(&child, &["tr"]) {
            rows.push(cells(&child, ctx));
        } else if named(&child, &["thead", "tbody", "tfoot"]) {
            rows.extend(
                child
                    .children()
                    .filter(|row| named(row, &["tr"]))
                    .map(|row| cells(&row, ctx)),
            );
        }
    }
    rows.retain(|row| row.iter().any(|cell| !cell.markup.is_empty()));
    if start_line && !rows.is_empty() {
        out.push('\n');
    }
    let mut columns: Vec<usize> = Vec::new();
    for row in &rows {
        for (at, cell) in row.iter().enumerate() {
            match columns.get_mut(at) {
                Some(width) => *width = cell.width.max(*width),
                None => columns.push(cell.width),
            }
        }
    }
    let separators = columns.len().saturating_sub(1) * SEPARATOR.chars().count();
    let blocks = |row: &[Cell]| row.iter().any(|cell| cell.markup.contains('\n'));
    let aligned = columns.iter().sum::<usize>() + separators <= ALIGNED_WIDTH
        && !rows.iter().any(|row| blocks(row));
    for row in &rows {
        if aligned {
            out.push_str("<tt>");
        }
        let separator = if blocks(row) { "\n" } else { SEPARATOR };
        for (at, cell) in row.iter().enumerate() {
            if at > 0 {
                out.push_str(separator);
            }
            out.push_str(&cell.markup);
            if aligned && at + 1 < row.len() {
                out.extend(std::iter::repeat_n(' ', columns[at] - cell.width));
            }
        }
        if aligned {
            out.push_str("</tt>");
        }
        out.push('\n');
    }
}

fn cells(row: &NodeRef, ctx: &Render) -> Vec<Cell> {
    row.children()
        .filter(|cell| named(cell, &["td", "th"]))
        .map(|cell| {
            let text = if has_lines(&cell) {
                let mut inner = String::new();
                render_children(&cell, ctx, &mut inner);
                inner.trim().to_owned()
            } else {
                one_line(&cell, ctx)
            };
            let width = shown_width(&text);
            let markup = if named(&cell, &["th"]) && !text.is_empty() {
                format!("<b>{text}</b>")
            } else {
                text
            };
            Cell { markup, width }
        })
        .collect()
}

// Code and lists need their own lines.
fn has_lines(node: &NodeRef) -> bool {
    node.children()
        .any(|child| named(&child, &["pre", "ul", "ol"]) || has_lines(&child))
}

fn one_line(node: &NodeRef, ctx: &Render) -> String {
    let mut inner = String::new();
    render_children(node, ctx, &mut inner);
    inner.trim().replace('\n', " ")
}

// Characters of `markup` that show: a tag shows none and an entity shows one.
fn shown_width(markup: &str) -> usize {
    let mut width = 0;
    let mut hidden_until = None;
    for character in markup.chars() {
        match hidden_until {
            Some(end) if end == character => hidden_until = None,
            Some(_) => {}
            None if character == '<' => hidden_until = Some('>'),
            None => {
                width += 1;
                if character == '&' {
                    hidden_until = Some(';');
                }
            }
        }
    }
    width
}

/// Renders the sender's fallback, or the TeX source where the fallback shows nothing, such as a
/// picture with no text.
pub(super) fn render_math(node: &NodeRef, ctx: &Render, out: &mut String) {
    let mut inner = String::new();
    render_children(node, ctx, &mut inner);
    if !inner.trim().is_empty() {
        out.push_str(&inner);
        return;
    }
    let tex = attribute(node, "data-mx-maths").unwrap_or_default();
    if !tex.trim().is_empty() {
        out.push_str("<tt>");
        push_escaped(out, tex.trim());
        out.push_str("</tt>");
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{html_to_body, html_to_pango};

    #[test]
    fn narrow_table_aligns_columns() {
        let html = "<table><thead><tr><th>Name</th><th>Age</th></tr></thead>\
                    <tbody>\n<tr><td>Al</td><td>7</td></tr>\n</tbody></table>";
        assert_eq!(
            html_to_pango(html),
            "<tt><b>Name</b> │ <b>Age</b></tt>\n<tt>Al   │ 7</tt>"
        );
    }

    #[test]
    fn width_counts_shown_characters() {
        assert_eq!(super::shown_width("<b>a &amp; b</b>"), 5);
        assert_eq!(super::shown_width("<a href=\"x&amp;y\">é</a>"), 1);
        let html = "<table><tr><td>a &amp; b</td><td>1</td></tr>\
                    <tr><td><em>12345</em></td><td>2</td></tr></table>";
        assert_eq!(
            html_to_pango(html),
            "<tt>a &amp; b │ 1</tt>\n<tt><i>12345</i> │ 2</tt>"
        );
    }

    #[test]
    fn wide_table_keeps_separators_only() {
        let long = "word ".repeat(20);
        let html = format!("<table><tr><td>{long}</td><td>b</td></tr></table>");
        let out = html_to_pango(&html);
        assert!(out.ends_with("word │ b") && !out.contains("<tt>"), "{out}");
    }

    #[test]
    fn table_starts_own_line() {
        assert_eq!(
            html_to_pango("see<table><tr><td>a<br>b</td></tr></table>after"),
            "see\n<tt>a b</tt>\nafter"
        );
        assert_eq!(html_to_pango("<table><tr></tr></table>"), "");
    }

    #[test]
    fn blocks_in_cells_keep_lines() {
        let html = "<table><tr><td><pre>if x:\n    y</pre></td><td>b</td></tr></table>";
        assert!(html_to_pango(html).contains("if x:\n    y"));
        let html = "<table><tr><td><ul><li>a</li><li>b</li></ul></td></tr></table>";
        assert_eq!(html_to_pango(html).lines().count(), 2);
    }

    #[test]
    fn empty_table_shows_nothing() {
        let html = r#"<table><tr><td></td><td><img src="mxc://a/b"></td></tr></table>"#;
        assert_eq!(html_to_pango(html), "");
    }

    #[test]
    fn late_caption_keeps_avatars() {
        let mention = |name| format!(r#"<a href="https://matrix.to/#/@{name}:example.org">x</a>"#);
        let html = format!(
            "<table><tr><td>{}</td></tr><caption>{}</caption></table>",
            mention("alice"),
            mention("bob")
        );
        let body = html_to_body(&html, false);
        let users: Vec<_> = body.mention_avatars.iter().map(|m| &*m.user_id).collect();
        assert_eq!(users, ["@bob:example.org", "@alice:example.org"]);
    }

    #[test]
    fn ragged_rows_render() {
        let html = "<table><tr><td>a</td></tr><tr><td>bb</td><td>c</td></tr></table>";
        assert_eq!(html_to_pango(html), "<tt>a</tt>\n<tt>bb │ c</tt>");
    }

    #[test]
    fn math_shows_fallback_or_source() {
        assert_eq!(
            html_to_pango(r#"<span data-mx-maths="x^2">x<sup>2</sup></span>"#),
            "x<sup>2</sup>"
        );
        assert_eq!(
            html_to_pango(r#"<span data-mx-maths="a &lt; b"><img src="mxc://a/b"></span>"#),
            "<tt>a &lt; b</tt>"
        );
        assert_eq!(
            html_to_pango(r#"one<div data-mx-maths="\alpha"></div>two"#),
            "one\n<tt>\\alpha</tt>\ntwo"
        );
        assert_eq!(html_to_pango(r#"<span data-mx-maths=" "></span>"#), "");
    }
}
