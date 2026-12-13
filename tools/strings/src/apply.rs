// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Turns the edits in a review file into edits to the source tree. An edit reaches every place that
//! holds the entry, as a translation would. A place that no longer holds the old text is left alone.

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::Path;

use crate::po::{Entry, Reference};
use crate::scan::{self, Lang};
use crate::write;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub from: String,
    pub to: String,
    /// Second form of a plural message; its literal follows the reference line, not on it.
    pub plural: bool,
}

/// Changes an entry asks for. An empty text is no change; a PO editor writes one when a
/// text is cleared.
pub fn changes(entry: &Entry) -> Vec<Change> {
    let forms = [
        (Some(&entry.id), 0, false),
        (entry.plural.as_ref(), 1, true),
    ];
    forms
        .into_iter()
        .filter_map(|(from, index, plural)| {
            let from = from?;
            let to = entry.texts.get(index)?;
            (!to.is_empty() && to != from).then(|| Change {
                from: from.clone(),
                to: to.clone(),
                plural,
            })
        })
        .collect()
}

/// Sorted placeholders of `text`: `{name}` and printf tokens (`%s`, `%d`, `%u`, `%i`, `%1$s`).
pub fn placeholders(text: &str) -> Vec<&str> {
    let named = text.match_indices('{').filter_map(|(at, _)| {
        let end = text[at..].find('}')? + at + 1;
        let inner = &text[at + 1..end - 1];
        inner
            .chars()
            .all(|c| c == '_' || c.is_ascii_alphanumeric())
            .then_some(&text[at..end])
    });
    let printf = text.match_indices('%').filter_map(|(at, _)| {
        let rest = &text.as_bytes()[at + 1..];
        let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
        let after = if digits > 0 && rest.get(digits) == Some(&b'$') {
            digits + 1
        } else {
            0
        };
        matches!(rest.get(after), Some(b's' | b'd' | b'u' | b'i'))
            .then(|| &text[at..at + 1 + after + 1])
    });
    let mut found: Vec<&str> = named.chain(printf).collect();
    found.sort_unstable();
    found
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Edit(Range<usize>, String),
    Done,
    /// The place holds neither text. Carries the reason.
    Missing(&'static str),
}

pub struct Source {
    pub text: String,
    kind: Kind,
    literals: Vec<scan::Literal>,
}

#[derive(Clone, Copy)]
enum Kind {
    Code(Lang),
    Desktop,
    Xml,
    // A page of the web site: XML, with each phrase kept on one line.
    Html,
}

fn kind_of(name: &str) -> Option<Kind> {
    if name.ends_with(".rs") {
        Some(Kind::Code(Lang::Rust))
    } else if name.ends_with(".blp") {
        Some(Kind::Code(Lang::Blueprint))
    } else if name.ends_with(".desktop.in") {
        Some(Kind::Desktop)
    } else if name.ends_with(".xml.in") {
        Some(Kind::Xml)
    } else if name.ends_with(".html") {
        Some(Kind::Html)
    } else {
        None
    }
}

impl Source {
    pub fn load(path: &Path) -> std::io::Result<Option<Self>> {
        let Some(kind) = kind_of(&path.to_string_lossy()) else {
            return Ok(None);
        };
        let text = std::fs::read_to_string(path)?;
        let literals = match kind {
            Kind::Code(lang) => scan::marked(lang, &text),
            _ => Vec::new(),
        };
        Ok(Some(Self {
            text,
            kind,
            literals,
        }))
    }

    pub fn locate(&self, change: &Change, line: usize) -> Vec<Outcome> {
        match self.kind {
            Kind::Code(lang) => self.locate_literal(lang, change, line),
            Kind::Desktop => self.locate_desktop(line, change),
            Kind::Xml => crate::xml::locate(&self.text, line, change, crate::xml::Wrap::Width),
            Kind::Html => crate::xml::locate(&self.text, line, change, crate::xml::Wrap::OneLine),
        }
    }

    fn locate_literal(&self, lang: Lang, change: &Change, line: usize) -> Vec<Outcome> {
        // The second form of a plural message belongs to the call whose first form is on this line,
        // never to another call nearby.
        let here: Vec<&scan::Literal> = if change.plural {
            self.literals
                .windows(2)
                .filter(|pair| pair[1].plural && pair[0].line == line)
                .map(|pair| &pair[1])
                .collect()
        } else {
            self.literals
                .iter()
                .filter(|lit| !lit.plural && lit.line == line)
                .collect()
        };
        let edits: Vec<_> = here
            .iter()
            .filter(|lit| lit.value == change.from)
            .map(|lit| {
                let text = match lang {
                    Lang::Rust => write::rust(&change.to, lit.column),
                    Lang::Blueprint => write::blueprint(&change.to),
                };
                Outcome::Edit(lit.span.clone(), text)
            })
            .collect();
        if !edits.is_empty() {
            return edits;
        }
        if here.iter().any(|lit| lit.value == change.to) {
            return vec![Outcome::Done];
        }
        vec![Outcome::Missing(
            "the line holds no marked literal with this text",
        )]
    }

    fn locate_desktop(&self, line: usize, change: &Change) -> Vec<Outcome> {
        let Some(range) = line_range(&self.text, line) else {
            return vec![Outcome::Missing("the file has no such line")];
        };
        let text = &self.text[range.clone()];
        let Some((key, value)) = text.split_once('=') else {
            return vec![Outcome::Missing("the line isn't a key and a value")];
        };
        let start = range.start + key.len() + 1;
        if value == write::desktop(&change.from) {
            vec![Outcome::Edit(start..range.end, write::desktop(&change.to))]
        } else if value == write::desktop(&change.to) {
            vec![Outcome::Done]
        } else {
            vec![Outcome::Missing("the value on this line is another text")]
        }
    }
}

pub(crate) fn line_range(text: &str, line: usize) -> Option<Range<usize>> {
    let mut start = 0;
    for (index, part) in text.split_inclusive('\n').enumerate() {
        if index + 1 == line {
            return Some(start..start + part.trim_end_matches('\n').len());
        }
        start += part.len();
    }
    None
}

/// Indices of the `edits` that overlap an earlier one, in order. The first by start offset
/// stays; [`rewrite`] drops the others.
pub fn overlaps(edits: &[(Range<usize>, String)]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..edits.len()).collect();
    order.sort_by_key(|&index| edits[index].0.start);
    let mut dropped = Vec::new();
    let mut end = None;
    for index in order {
        if end.is_some_and(|end| edits[index].0.start < end) {
            dropped.push(index);
        } else {
            end = Some(edits[index].0.end);
        }
    }
    dropped.sort_unstable();
    dropped
}

pub fn rewrite(text: &str, edits: Vec<(Range<usize>, String)>) -> String {
    let dropped = overlaps(&edits);
    let mut kept: Vec<_> = edits
        .into_iter()
        .enumerate()
        .filter(|(index, _)| !dropped.contains(index))
        .map(|(_, edit)| edit)
        .collect();
    kept.sort_by_key(|(range, _)| range.start);
    let mut out = text.to_owned();
    for (range, with) in kept.into_iter().rev() {
        out.replace_range(range, &with);
    }
    out
}

pub fn by_file(wanted: &[(Entry, Vec<Change>)]) -> BTreeMap<&str, Vec<(&[Change], &Reference)>> {
    let mut files: BTreeMap<&str, Vec<_>> = BTreeMap::new();
    for (entry, changes) in wanted {
        for reference in &entry.references {
            files
                .entry(reference.file.as_str())
                .or_default()
                .push((changes.as_slice(), reference));
        }
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(kind: Kind, text: &str) -> Source {
        let literals = match kind {
            Kind::Code(lang) => scan::marked(lang, text),
            _ => Vec::new(),
        };
        Source {
            text: text.to_owned(),
            kind,
            literals,
        }
    }

    fn change(from: &str, to: &str) -> Change {
        Change {
            from: from.into(),
            to: to.into(),
            plural: false,
        }
    }

    fn apply(src: &Source, change: &Change, line: usize) -> String {
        let edits = src
            .locate(change, line)
            .into_iter()
            .filter_map(|o| match o {
                Outcome::Edit(range, text) => Some((range, text)),
                _ => None,
            })
            .collect();
        rewrite(&src.text, edits)
    }

    #[test]
    fn unchanged_or_cleared_no_change() {
        let mut entry = Entry {
            id: "Open".into(),
            texts: vec!["Open".into()],
            ..Entry::default()
        };
        assert!(changes(&entry).is_empty());
        entry.texts[0].clear();
        assert!(changes(&entry).is_empty());
        entry.texts[0] = "Show".into();
        assert_eq!(changes(&entry), vec![change("Open", "Show")]);
    }

    #[test]
    fn plural_changes_each_form() {
        let entry = Entry {
            id: "One file".into(),
            plural: Some("{n} files".into()),
            texts: vec!["One file".into(), "{n} items".into()],
            ..Entry::default()
        };
        let found = changes(&entry);
        assert_eq!(found.len(), 1);
        assert!(found[0].plural);
    }

    #[test]
    fn placeholders_are_braces_and_printf() {
        assert_eq!(
            placeholders("{b} and {a} {{not}} {x y}"),
            ["{a}", "{b}", "{not}"]
        );
        assert_eq!(placeholders("No match for %s in %1$d"), ["%1$d", "%s"]);
        assert!(placeholders("100% sure, %x").is_empty());
        assert_ne!(placeholders("for %s"), placeholders("for it"));
    }

    #[test]
    fn rust_literal_replaced_neighbour_kept() {
        let text = "let a = other(\"Open\");\nlet b = gettext(\"Open\");\n";
        let src = source(Kind::Code(Lang::Rust), text);
        assert_eq!(
            apply(&src, &change("Open", "Show"), 2),
            "let a = other(\"Open\");\nlet b = gettext(\"Show\");\n"
        );
    }

    #[test]
    fn plural_form_stays_in_call() {
        let text = "ngettext(\"One file\", \"{n} files\", n);\n\
                    ngettext(\"One item\", \"{n} files\", n);\n";
        let src = source(Kind::Code(Lang::Rust), text);
        let mut plural = change("{n} files", "{n} items");
        plural.plural = true;
        let found = src.locate(&plural, 1);
        assert_eq!(found.len(), 1, "{found:?}");
        let out = apply(&src, &plural, 1);
        assert!(
            out.starts_with("ngettext(\"One file\", \"{n} items\""),
            "{out}"
        );
        assert!(out.contains("\"One item\", \"{n} files\""), "{out}");
    }

    #[test]
    fn overlap_is_named() {
        let edits = vec![
            (4..8, "b".to_owned()),
            (0..5, "a".to_owned()),
            (9..10, "c".to_owned()),
        ];
        assert_eq!(overlaps(&edits), vec![0]);
        assert!(overlaps(&[]).is_empty());
    }

    #[test]
    fn plural_form_on_later_line() {
        let text = "ngettext(\n    \"One file\",\n    \"{n} files\",\n    n,\n)";
        let src = source(Kind::Code(Lang::Rust), text);
        let mut plural = change("{n} files", "{n} items");
        plural.plural = true;
        assert!(apply(&src, &plural, 2).contains("\"{n} items\""));
    }

    #[test]
    fn rerun_reports_done_and_missing() {
        let src = source(Kind::Code(Lang::Blueprint), "label: _(\"Show\");\n");
        assert_eq!(src.locate(&change("Open", "Show"), 1), [Outcome::Done]);
        assert!(matches!(
            src.locate(&change("Open", "Show"), 2)[..],
            [Outcome::Missing(_)]
        ));
    }

    #[test]
    fn desktop_value_changes_whole() {
        let src = source(Kind::Desktop, "Name=Breve\nComment=Chat on Breve\n");
        let edited = apply(&src, &change("Breve", "Brief"), 1);
        assert_eq!(edited, "Name=Brief\nComment=Chat on Breve\n");
        assert!(matches!(
            src.locate(&change("Breve", "Brief"), 2)[..],
            [Outcome::Missing(_)]
        ));
    }

    #[test]
    fn rewrite_from_end_drops_overlap() {
        let edits = vec![(0..1, "AA".into()), (2..3, "C".into()), (0..2, "x".into())];
        assert_eq!(rewrite("abc", edits), "AAbC");
    }

    #[test]
    fn site_page_reads_as_xml() {
        assert!(matches!(kind_of("site/index.html"), Some(Kind::Html)));
        assert!(matches!(kind_of("data/a.metainfo.xml.in"), Some(Kind::Xml)));
        assert!(kind_of("notes.html.bak").is_none());
    }
}
