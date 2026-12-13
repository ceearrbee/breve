// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Finds and rewrites the text of an element in the app metadata. `xgettext` collapses the whitespace of an
//! element; a wrapped paragraph is one message, and the match collapses the same way.

use std::ops::Range;

use crate::apply::{line_range, Change, Outcome};
use crate::write;

const WIDTH: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrap {
    /// Wrapped at [`WIDTH`] at the element's indentation, as the metainfo is written.
    Width,
    /// On one line. A web site page keeps each phrase on its line so review references stay true.
    OneLine,
}

pub fn locate(text: &str, line: usize, change: &Change, wrap: Wrap) -> Vec<Outcome> {
    let Some(range) = line_range(text, line) else {
        return vec![Outcome::Missing("the file has no such line")];
    };
    let from = write::xml(&change.from);
    let to = write::xml(&change.to);
    let mut edits = Vec::new();
    let mut done = false;
    for (at, _) in text[range.clone()].match_indices('>') {
        let open = range.start + at + 1;
        let Some(len) = text[open..].find('<') else {
            break;
        };
        let body = &text[open..open + len];
        let words = collapse(body);
        if words == from {
            let with = match wrap {
                Wrap::Width => rewrap(text, open, body, &to),
                Wrap::OneLine => to.clone(),
            };
            edits.push(Outcome::Edit(open..open + len, with));
            break;
        }
        done |= words == to;
    }
    let (found, already) = attributes(text, &range, change);
    edits.extend(found);
    if !edits.is_empty() {
        edits
    } else if done || already {
        vec![Outcome::Done]
    } else {
        vec![Outcome::Missing(
            "no element or attribute on this line holds this text",
        )]
    }
}

// The start tags that end on the line in `range`, where xgettext names an attribute, and the one
// that opens on it. A tag can run over lines.
fn tags_of_line(text: &str, range: &Range<usize>) -> Vec<Range<usize>> {
    let mut tags: Vec<Range<usize>> = text[range.clone()]
        .match_indices('>')
        .filter_map(|(at, _)| {
            let end = range.start + at;
            text[..end].rfind('<').map(|open| open..end)
        })
        .collect();
    if let Some(open) = text[range.clone()].find('<').map(|at| range.start + at) {
        if let Some(end) = text[open..].find('>').map(|at| open + at) {
            tags.push(open..end);
        }
    }
    tags.sort_by_key(|tag| tag.start);
    tags.dedup();
    tags
}

// Attributes that hold text a user reads. Others, such as `href` or `id`, never change.
const TEXT_ATTRIBUTES: [&str; 5] = ["alt", "aria-label", "title", "placeholder", "content"];

fn is_text_attribute(before: &str) -> bool {
    TEXT_ATTRIBUTES.iter().any(|name| {
        before
            .strip_suffix(name)
            .is_some_and(|rest| rest.ends_with(char::is_whitespace))
    })
}

// Attribute values in the line's tags that hold the old words, and whether one holds the new.
fn attributes(text: &str, range: &Range<usize>, change: &Change) -> (Vec<Outcome>, bool) {
    let quoted = |value: &str| format!("=\"{}\"", write::attribute(value));
    let (from, to) = (quoted(&change.from), quoted(&change.to));
    let mut edits = Vec::new();
    let mut already = false;
    for tag in tags_of_line(text, range) {
        let body = &text[tag.clone()];
        for (at, _) in body.match_indices(&from) {
            if !is_text_attribute(&body[..at]) {
                continue;
            }
            let start = tag.start + at + 2;
            let end = start + from.len() - 3;
            edits.push(Outcome::Edit(start..end, write::attribute(&change.to)));
        }
        already |= body.contains(&to);
    }
    (edits, already)
}

fn collapse(body: &str) -> String {
    body.split_whitespace().collect::<Vec<_>>().join(" ")
}

// The body of an element with `words` in place of its text. Whitespace before and after the text
// stays, and a body that spanned lines does so again, at its own indentation.
fn rewrap(text: &str, open: usize, body: &str, words: &str) -> String {
    let core = body.trim();
    let lead = &body[..body.len() - body.trim_start().len()];
    let tail = &body[body.trim_end().len()..];
    let line_start = text[..open].rfind('\n').map_or(0, |at| at + 1);
    let tag_indent: String = text[line_start..]
        .chars()
        .take_while(|c| *c == ' ')
        .collect();
    let (column, lead_indent) = match lead.rfind('\n') {
        Some(at) => (lead.len() - at - 1, Some(&lead[at + 1..])),
        None => (text[line_start..open].chars().count() + lead.len(), None),
    };
    let wraps = core.contains('\n') || lead_indent.is_some() || column + words.len() > WIDTH;
    if !wraps {
        return format!("{lead}{words}{tail}");
    }
    let indent = match core.split_once('\n') {
        Some((_, rest)) => rest[..rest.len() - rest.trim_start().len()].to_owned(),
        None => lead_indent.map_or(tag_indent, ToOwned::to_owned),
    };
    let mut lines = vec![String::new()];
    let mut width = column;
    for word in words.split(' ') {
        let last = lines.last_mut().expect("never empty");
        if !last.is_empty() && width + 1 + word.len() > WIDTH {
            lines.push(word.to_owned());
            width = indent.len() + word.len();
        } else {
            if !last.is_empty() {
                last.push(' ');
                width += 1;
            }
            last.push_str(word);
            width += word.len();
        }
    }
    format!("{lead}{}{tail}", lines.join(&format!("\n{indent}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apply::rewrite;

    fn change(from: &str, to: &str) -> Change {
        Change {
            from: from.into(),
            to: to.into(),
            plural: false,
        }
    }

    fn apply(text: &str, change: &Change, line: usize) -> String {
        match &locate(text, line, change, Wrap::Width)[..] {
            [Outcome::Edit(range, with)] => rewrite(text, vec![(range.clone(), with.clone())]),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn page_keeps_long_line() {
        let text = "    <p data-s=\"\">Short.</p>\n<p>Next</p>\n";
        let long = "Word ".repeat(30);
        let edits: Vec<_> = locate(text, 1, &change("Short.", long.trim()), Wrap::OneLine)
            .into_iter()
            .map(|outcome| match outcome {
                Outcome::Edit(range, with) => (range, with),
                other => panic!("{other:?}"),
            })
            .collect();
        let edited = rewrite(text, edits);
        assert_eq!(edited.lines().count(), 2, "{edited}");
        assert!(edited.starts_with(&format!("    <p data-s=\"\">{}</p>", long.trim())));
    }

    #[test]
    fn page_unwraps_paragraph() {
        let text = "<p data-s=\"\">One two\n  three.</p>\n";
        let edits: Vec<_> = locate(text, 1, &change("One two three.", "Four."), Wrap::OneLine)
            .into_iter()
            .map(|outcome| match outcome {
                Outcome::Edit(range, with) => (range, with),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(rewrite(text, edits), "<p data-s=\"\">Four.</p>\n");
    }

    #[test]
    fn one_line_element_changes() {
        let text = "  <name>Q&amp;A</name>\n";
        assert_eq!(
            apply(text, &change("Q&A", "Q+A"), 1),
            "  <name>Q+A</name>\n"
        );
    }

    #[test]
    fn multiline_paragraph_wraps_at_indent() {
        let text = "    <p>\n      One two\n      three.\n    </p>\n";
        let long = "Four ".repeat(20);
        let edited = apply(text, &change("One two three.", long.trim()), 1);
        assert!(edited.starts_with("    <p>\n      Four"), "{edited}");
        assert!(edited.ends_with("Four\n    </p>\n"), "{edited}");
        for line in edited.lines() {
            assert!(line.len() <= WIDTH, "{line}");
            if line.contains("Four") {
                assert!(line.starts_with("      F"), "{line}");
            }
        }
    }

    #[test]
    fn list_item_keeps_second_indent() {
        let text = "  <ul>\n    <li>Escape closes it and\n    the rest.</li>\n";
        let edited = apply(
            text,
            &change("Escape closes it and the rest.", "Esc shuts it."),
            2,
        );
        assert_eq!(edited, "  <ul>\n    <li>Esc shuts it.</li>\n");
    }

    #[test]
    fn done_and_missing_told_apart() {
        let text = "<p>New</p>\n";
        assert_eq!(
            locate(text, 1, &change("Old", "New"), Wrap::Width),
            [Outcome::Done]
        );
        assert!(matches!(
            locate(text, 1, &change("Other", "More"), Wrap::Width)[..],
            [Outcome::Missing(_)]
        ));
        assert!(matches!(
            locate(text, 5, &change("Old", "New"), Wrap::Width)[..],
            [Outcome::Missing(_)]
        ));
    }

    #[test]
    fn same_line_attribute_changes() {
        let text = "  <img src=\"a.png\" alt=\"Old words.\" />\n";
        assert_eq!(
            apply(text, &change("Old words.", "New words."), 1),
            "  <img src=\"a.png\" alt=\"New words.\" />\n"
        );
    }

    // xgettext names the line where the start tag ends, not where it begins.
    #[test]
    fn multiline_tag_attribute_changes() {
        let text =
            "<img alt=\"Old.\"\n     src=\"a.png\"\n     width=\"10\" />\n<img alt=\"Old.\" />\n";
        assert_eq!(
            apply(text, &change("Old.", "New."), 3),
            "<img alt=\"New.\"\n     src=\"a.png\"\n     width=\"10\" />\n<img alt=\"Old.\" />\n"
        );
    }

    // One reference covers an element's text and an attribute with the same words; both change.
    #[test]
    fn text_and_attribute_change_together() {
        let text = "<a aria-label=\"Dup\" data-s=\"\">Dup</a>\n";
        let edits: Vec<_> = locate(text, 1, &change("Dup", "Two"), Wrap::Width)
            .into_iter()
            .map(|outcome| match outcome {
                Outcome::Edit(range, with) => (range, with),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            rewrite(text, edits),
            "<a aria-label=\"Two\" data-s=\"\">Two</a>\n"
        );
    }

    #[test]
    fn twin_attributes_both_change() {
        let text = "<img alt=\"Old\" aria-label=\"Old\" />\n";
        let edits: Vec<_> = locate(text, 1, &change("Old", "New"), Wrap::Width)
            .into_iter()
            .map(|outcome| match outcome {
                Outcome::Edit(range, with) => (range, with),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            rewrite(text, edits),
            "<img alt=\"New\" aria-label=\"New\" />\n"
        );
    }

    #[test]
    fn attribute_value_escaped_both_ways() {
        let text = "<meta name=\"description\" content=\"Tabs &amp; windows\" />\n";
        assert_eq!(
            apply(text, &change("Tabs & windows", "Say \"hi\" & go"), 1),
            "<meta name=\"description\" content=\"Say &quot;hi&quot; &amp; go\" />\n"
        );
    }

    #[test]
    fn link_target_untouched() {
        let text = "<a href=\"Home\" title=\"Home\">Home</a>\n";
        let edits: Vec<_> = locate(text, 1, &change("Home", "Start"), Wrap::Width)
            .into_iter()
            .map(|outcome| match outcome {
                Outcome::Edit(range, with) => (range, with),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            rewrite(text, edits),
            "<a href=\"Home\" title=\"Start\">Start</a>\n"
        );
    }

    #[test]
    fn next_tag_attribute_untouched() {
        let text = "<p>One</p>\n<img alt=\"Old\" />\n";
        assert!(matches!(
            locate(text, 1, &change("Old", "New"), Wrap::Width)[..],
            [Outcome::Missing(_)]
        ));
    }
}
