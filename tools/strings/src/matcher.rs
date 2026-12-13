// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Finds the catalog entry for a text the app shows, as the picker sends it. An exact match wins; then
//! a `{name}`, `%s` or `%d` in an entry matches any text ("3 new" finds `{n} new`).

use crate::po::Entry;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Found {
    pub index: usize,
    pub exact: bool,
}

/// Entries that can show `shown`, best first: exact entries, then patterns by most fixed text.
pub fn find(entries: &[Entry], shown: &str) -> Vec<Found> {
    let shown = normal(shown);
    if shown.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<(Found, usize)> = entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            let forms = forms(entry);
            if forms.contains(&shown) {
                return Some((Found { index, exact: true }, usize::MAX));
            }
            forms
                .iter()
                .filter_map(|form| fits(form, &shown))
                .max()
                .map(|fixed| {
                    (
                        Found {
                            index,
                            exact: false,
                        },
                        fixed,
                    )
                })
        })
        .collect();
    found.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.index.cmp(&right.0.index)));
    found.into_iter().map(|(found, _)| found).collect()
}

fn forms(entry: &Entry) -> Vec<String> {
    let mut forms: Vec<String> = entry
        .texts
        .iter()
        .chain(std::iter::once(&entry.id))
        .chain(entry.plural.iter())
        .map(|text| normal(text))
        .filter(|text| !text.is_empty())
        .collect();
    forms.dedup();
    forms
}

// `text` without markup or mnemonic underscore, with each run of white space as one space.
fn normal(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if in_tag => {}
            _ => plain.push(c),
        }
    }
    let plain = plain
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
        .replace("__", "\u{0}")
        .replace('_', "")
        .replace('\u{0}', "_");
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

// Length of the fixed text of `pattern` if it matches `shown`, else `None`. A pattern with no
// placeholder never matches here, since exact matches are tested first.
fn fits(pattern: &str, shown: &str) -> Option<usize> {
    let pieces = pieces(pattern);
    if pieces.len() < 2 {
        return None;
    }
    let (first, rest) = pieces.split_first()?;
    let (last, middle) = rest.split_last()?;
    let mut at = shown.strip_prefix(first.as_str())?;
    let end = at.len().checked_sub(last.len())?;
    if !at.ends_with(last.as_str()) {
        return None;
    }
    at = &at[..end];
    for piece in middle {
        let found = at.find(piece.as_str())?;
        at = &at[found + piece.len()..];
    }
    let fixed: usize = pieces.iter().map(String::len).sum();
    (fixed > 0 && shown.len() > fixed).then_some(fixed)
}

// Fixed text between the placeholders of `pattern`; one more piece than placeholders.
fn pieces(pattern: &str) -> Vec<String> {
    let mut pieces = vec![String::new()];
    let mut rest = pattern;
    while let Some(c) = rest.chars().next() {
        if let Some(after) = placeholder(rest) {
            pieces.push(String::new());
            rest = after;
            continue;
        }
        pieces.last_mut().expect("one piece").push(c);
        rest = &rest[c.len_utf8()..];
    }
    pieces
}

// The rest of `text` after a leading placeholder (`{name}`, `%s`, `%d`, `%u`, `%1$s`).
fn placeholder(text: &str) -> Option<&str> {
    if let Some(inner) = text.strip_prefix('{') {
        let end = inner.find('}')?;
        let name = &inner[..end];
        let named = !name.is_empty() && name.chars().all(|c| c == '_' || c.is_ascii_alphanumeric());
        return named.then(|| &inner[end + 1..]);
    }
    let inner = text.strip_prefix('%')?;
    let inner = inner.trim_start_matches(|c: char| c.is_ascii_digit() || c == '$');
    let kind = inner.chars().next()?;
    matches!(kind, 's' | 'd' | 'u' | 'i').then(|| &inner[1..])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, text: &str) -> Entry {
        Entry {
            id: id.to_owned(),
            texts: vec![text.to_owned()],
            ..Entry::default()
        }
    }

    fn catalog() -> Vec<Entry> {
        vec![
            entry("Open", "Open"),
            entry("{n} new", "{n} new"),
            entry("_Save", "_Save"),
            entry("<b>{name}</b> joined the room", ""),
            entry("Show Buddy List", "Show the Buddy List"),
            entry("{count} new messages in {room}", ""),
            entry("%s is typing", ""),
        ]
    }

    fn indices(shown: &str) -> Vec<(usize, bool)> {
        find(&catalog(), shown)
            .into_iter()
            .map(|f| (f.index, f.exact))
            .collect()
    }

    #[test]
    fn exact_text_finds_entry() {
        assert_eq!(indices("Open"), vec![(0, true)]);
    }

    #[test]
    fn white_space_and_mnemonic_ignored() {
        assert_eq!(indices("  Save "), vec![(2, true)]);
    }

    #[test]
    fn edited_or_source_text_finds() {
        assert_eq!(indices("Show Buddy List"), vec![(4, true)]);
        assert_eq!(indices("Show the Buddy List"), vec![(4, true)]);
    }

    #[test]
    fn placeholder_matches_any_text() {
        assert_eq!(indices("3 new"), vec![(1, false)]);
        assert_eq!(indices("Ada is typing"), vec![(6, false)]);
        assert_eq!(indices("12 new messages in Lobby"), vec![(5, false)]);
    }

    #[test]
    fn markup_does_not_count() {
        assert_eq!(indices("Ada joined the room"), vec![(3, false)]);
    }

    #[test]
    fn placeholder_must_be_filled() {
        assert!(indices(" new").is_empty());
    }

    #[test]
    fn unknown_text_finds_nothing() {
        assert!(indices("Hello there, how are you?").is_empty());
        assert!(indices("").is_empty());
    }

    #[test]
    fn exact_entry_before_pattern() {
        let mut entries = catalog();
        entries.push(entry("2 new", "2 new"));
        let found = find(&entries, "2 new");
        assert_eq!(
            found[0],
            Found {
                index: 7,
                exact: true
            }
        );
        assert_eq!(
            found[1],
            Found {
                index: 1,
                exact: false
            }
        );
    }

    #[test]
    fn longer_fixed_pattern_first() {
        let entries = vec![entry("{a} {b}", ""), entry("{n} new", "")];
        let found = find(&entries, "5 new");
        assert_eq!(found[0].index, 1);
    }

    #[test]
    fn plural_form_finds_entry() {
        let plural = Entry {
            id: "One file".to_owned(),
            plural: Some("{n} files".to_owned()),
            texts: vec!["One file".to_owned(), "{n} files".to_owned()],
            ..Entry::default()
        };
        assert_eq!(find(&[plural], "4 files")[0].index, 0);
    }

    #[test]
    fn plain_brace_is_fixed_text() {
        assert_eq!(pieces("a {not one} b"), vec!["a {not one} b".to_owned()]);
        assert_eq!(pieces("{n}x%sy"), vec!["", "x", "y"]);
    }
}
