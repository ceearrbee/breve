// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Checks of one edited string, for the string editor. An error (a changed `{placeholder}` or
//! markup tag) stops the apply of the entry; a warning does not.

use std::rc::Rc;

pub use ste::extract::Span;
use ste::extract::{self, Kind};

use crate::apply;
use crate::po::Entry;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub level: Level,
    pub rule: Option<&'static str>,
    pub what: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Term {
    pub term: String,
    pub not: Vec<String>,
}

pub fn terms(markdown: &str) -> Vec<Term> {
    markdown
        .lines()
        .filter_map(|line| {
            let cells: Vec<&str> = line
                .trim()
                .strip_prefix('|')?
                .split('|')
                .map(str::trim)
                .collect();
            let [term, not, ..] = cells.as_slice() else {
                return None;
            };
            let header =
                term.is_empty() || term.starts_with('-') || *term == "Term" || *not == "Not";
            let not: Vec<String> = not
                .split(',')
                .map(|word| word.trim().trim_matches('`').to_owned())
                .filter(|word| !word.is_empty() && !word.starts_with('-'))
                .collect();
            (!header && !not.is_empty()).then(|| Term {
                term: term.trim_matches('`').to_owned(),
                not,
            })
        })
        .collect()
}

/// How the prose gate reads a string: `procedural` has a 20-word limit, any other string 25.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading {
    pub procedural: bool,
}

/// Prose spans the gate reads in `source`, or `None` for a file kind it skips.
pub fn spans(file: &str, source: &str) -> Option<Vec<Span>> {
    Some(extract::spans(Kind::of(file)?, source))
}

/// How the prose gate reads `entry`, via the spans of each file that holds it, or `None` where it
/// reads none of them (such as the desktop entry's search words).
pub fn reading_in(
    entry: &Entry,
    spans_of: impl Fn(&str) -> Option<Rc<Vec<Span>>>,
) -> Option<Reading> {
    let wanted = flat(&entry.id);
    entry.references.iter().find_map(|reference| {
        let spans = spans_of(&reference.file)?;
        let near = |span: &&Span| span.line.abs_diff(reference.line) <= 3;
        spans
            .iter()
            .filter(near)
            .find(|span| flat(&span.text) == wanted)
            .or_else(|| spans.iter().find(|span| span.line == reference.line))
            .map(|span| Reading {
                procedural: span.procedural,
            })
    })
}

fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Every problem in the edited `texts` of `entry`, errors first. The prose rules apply only
/// where `reading` says the gate reads the string.
pub fn check(
    entry: &Entry,
    texts: &[String],
    terms: &[Term],
    reading: Option<Reading>,
) -> Vec<Problem> {
    let mut problems = Vec::new();
    for (index, to) in texts.iter().enumerate() {
        let from = if index == 0 {
            &entry.id
        } else {
            entry.plural.as_ref().unwrap_or(&entry.id)
        };
        let form = if texts.len() > 1 {
            format!("Form {}: ", index + 1)
        } else {
            String::new()
        };
        problems.extend(
            check_form(from, to, terms, reading)
                .into_iter()
                .map(|mut problem| {
                    problem.what.insert_str(0, &form);
                    problem
                }),
        );
    }
    problems.sort_by_key(|problem| problem.level);
    problems
}

fn check_form(from: &str, to: &str, terms: &[Term], reading: Option<Reading>) -> Vec<Problem> {
    let error = |what: String| Problem {
        level: Level::Error,
        rule: None,
        what,
    };
    let warning = |what: String| Problem {
        level: Level::Warning,
        rule: None,
        what,
    };
    let mut problems = Vec::new();
    if to.is_empty() {
        problems.push(warning(
            "An empty text is no change. The source text stays.".to_owned(),
        ));
        return problems;
    }
    if apply::placeholders(from) != apply::placeholders(to) {
        problems.push(error(format!(
            "The placeholders must stay the same: {} before, {} now.",
            listed(&apply::placeholders(from)),
            listed(&apply::placeholders(to)),
        )));
    }
    if !tags(from).is_empty() && tags(from) != tags(to) {
        problems.push(error(format!(
            "The markup tags must stay the same: {} before, {} now.",
            listed(&tags(from)),
            listed(&tags(to)),
        )));
    }
    if let Some(reading) = reading {
        problems.extend(ste_text(to, reading));
    }
    if from.trim() != from || to.trim() != to {
        let edge = |text: &str| {
            (
                text.len() - text.trim_start().len(),
                text.len() - text.trim_end().len(),
            )
        };
        if edge(from) != edge(to) {
            problems.push(warning(
                "The space at the start or the end changed.".to_owned(),
            ));
        }
    }
    if mnemonic(from) && !mnemonic(to) {
        problems.push(warning(
            "The source has a keyboard mnemonic (_), and the edit has none.".to_owned(),
        ));
    }
    for (word, term) in terms_in(to, terms) {
        problems.push(warning(format!(
            "\"{word}\" isn't an approved term. Use \"{term}\"."
        )));
    }
    problems
}

/// Prose-rule findings of `text` as warnings; none if it is in the canonical list.
pub fn ste_text(text: &str, reading: Reading) -> Vec<Problem> {
    if ste::canonical::load_default().contains(text) {
        return Vec::new();
    }
    let span = Span {
        line: 1,
        text: text.to_owned(),
        procedural: reading.procedural,
    };
    ste::rules::check(&span)
        .into_iter()
        .map(|finding| Problem {
            level: Level::Warning,
            rule: Some(finding.rule),
            what: with_quote(finding.what, &finding.quote),
        })
        .collect()
}

fn with_quote(what: String, quote: &str) -> String {
    let quote = quote.trim();
    if quote.is_empty() || what.contains(quote) {
        what
    } else {
        format!("{what} (“{quote}”)")
    }
}

// Each forbidden word with its replacement. A parenthesized note, as in "open (a room)", is
// dropped. A cell of paired terms ("sign in, sign out" for "log in, log out") pairs each
// forbidden word with the term at its position.
fn forbidden(terms: &[Term]) -> impl Iterator<Item = (&str, String)> {
    terms.iter().flat_map(|term| {
        let plain = term.term.split(" (").next().unwrap_or(&term.term).trim();
        let parts: Vec<&str> = plain.split(',').map(str::trim).collect();
        term.not.iter().enumerate().map(move |(at, word)| {
            let approved = if parts.len() == term.not.len() {
                parts[at]
            } else {
                parts[0]
            };
            (word.as_str(), approved.to_owned())
        })
    })
}

/// Each forbidden word in `text` that [`swap_term`] can change, with its approved term, once each
/// and in term-list order. A word inside a placeholder or a tag doesn't count.
pub fn terms_in<'a>(text: &str, terms: &'a [Term]) -> Vec<(&'a str, String)> {
    // Cheap test first; most terms don't appear in the text at all.
    let flat = text
        .replace('_', "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let mut found: Vec<(&str, String)> = Vec::new();
    for (word, term) in forbidden(terms) {
        let hit = flat.contains(&word.to_lowercase())
            && swap_term(text, word, "\u{0}") != text
            && !found.iter().any(|(w, t)| *w == word && *t == term);
        if hit {
            found.push((word, term));
        }
    }
    found
}

/// `text` with each whole-word `word` (any case) changed to `term`, keeping a leading capital.
/// A match inside a `{placeholder}` or `<tag>` is left alone.
pub fn swap_term(text: &str, word: &str, term: &str) -> String {
    let wanted: Vec<String> = word.split_whitespace().map(str::to_lowercase).collect();
    let spans = word_spans(text);
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    let mut at = 0;
    while at < spans.len() {
        let window = spans.get(at..at + wanted.len());
        let hit = !wanted.is_empty()
            && window.is_some_and(|window| {
                window
                    .iter()
                    .zip(&wanted)
                    .all(|(&(s, e), w)| text[s..e].to_lowercase() == *w)
                    && window
                        .windows(2)
                        .all(|pair| text[pair[0].1..pair[1].0].chars().all(char::is_whitespace))
                    && !in_markup(text, window[0].0)
            });
        if !hit {
            at += 1;
            continue;
        }
        let (start, end) = (spans[at].0, spans[at + wanted.len() - 1].1);
        out.push_str(&text[done..start]);
        let capital = text[start..].chars().next().is_some_and(char::is_uppercase);
        out.push_str(&if capital {
            capitalized(term)
        } else {
            term.to_owned()
        });
        done = end;
        at += wanted.len();
    }
    out.push_str(&text[done..]);
    out
}

fn word_spans(text: &str) -> Vec<(usize, usize)> {
    let part = |c: char| c.is_alphanumeric() || c == '-' || c == '@';
    let mut spans = Vec::new();
    let mut start = None;
    for (at, c) in text.char_indices() {
        match (part(c), start) {
            (true, None) => start = Some(at),
            (false, Some(s)) => {
                spans.push((s, at));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        spans.push((s, text.len()));
    }
    spans
}

/// Whether byte `at` of `text` is in a closed `{...}` or `<tag ...>`; a bare `<` is a comparison.
pub(crate) fn in_markup(text: &str, at: usize) -> bool {
    let (before, after) = text.split_at(at);
    let opens = |open: char, o: usize| {
        open == '{'
            || text[o + 1..]
                .chars()
                .next()
                .is_some_and(|next| next.is_ascii_alphabetic() || next == '/')
    };
    [('{', '}'), ('<', '>')].iter().any(|&(open, close)| {
        before
            .rfind(open)
            .is_some_and(|o| opens(open, o) && !before[o..].contains(close))
            && after.contains(close)
    })
}

pub(crate) fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

fn tags(text: &str) -> Vec<&str> {
    let mut found: Vec<&str> = text
        .match_indices('<')
        .filter_map(|(at, _)| {
            let end = text[at..].find('>')? + at + 1;
            let inner = &text[at + 1..end - 1];
            let named = inner
                .trim_start_matches('/')
                .chars()
                .next()?
                .is_ascii_alphabetic();
            named.then_some(&text[at..end])
        })
        .collect();
    found.sort_unstable();
    found
}

fn mnemonic(text: &str) -> bool {
    text.char_indices().any(|(at, c)| {
        c == '_'
            && text[at + 1..]
                .chars()
                .next()
                .is_some_and(char::is_alphanumeric)
    })
}

fn listed(items: &[&str]) -> String {
    if items.is_empty() {
        "none".to_owned()
    } else {
        items.join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str) -> Entry {
        Entry {
            id: id.to_owned(),
            texts: vec![id.to_owned()],
            ..Entry::default()
        }
    }

    fn problems(from: &str, to: &str) -> Vec<Problem> {
        check(
            &entry(from),
            &[to.to_owned()],
            &terms(TERMS),
            Some(INSTRUCTION),
        )
    }

    fn levels(from: &str, to: &str) -> Vec<Level> {
        problems(from, to).into_iter().map(|p| p.level).collect()
    }

    const INSTRUCTION: Reading = Reading { procedural: true };

    const TERMS: &str = "| Term | Not | Note |\n|---|---|---|\n\
                         | room | channel, chat room | A Matrix room. |\n\
                         | direct message | DM, private chat | |\n";

    #[test]
    fn clean_edit_no_problem() {
        assert!(problems("Open the room", "Show the room").is_empty());
    }

    #[test]
    fn changed_placeholder_errors() {
        let found = problems("{n} new", "{count} new");
        assert_eq!(found[0].level, Level::Error);
        assert!(
            found[0].what.contains("{n} before, {count} now"),
            "{found:?}"
        );
    }

    #[test]
    fn changed_tag_errors() {
        assert_eq!(
            levels("<b>{name}</b> joined", "{name} joined"),
            vec![Level::Error]
        );
        assert!(levels("<b>{name}</b> joined", "<b>{name}</b> came in").is_empty());
    }

    #[test]
    fn less_than_is_not_tag() {
        assert!(problems("Use < 5", "Use <= 5").is_empty());
    }

    #[test]
    fn ste_finding_warns_with_rule() {
        let found = problems("Open it", "Simply open it");
        assert!(
            found
                .iter()
                .any(|p| p.level == Level::Warning && p.rule.is_some()),
            "{found:?}"
        );
    }

    #[test]
    fn empty_edit_warns() {
        assert_eq!(levels("Open", ""), vec![Level::Warning]);
    }

    #[test]
    fn lost_mnemonic_warns() {
        assert_eq!(levels("_Open", "Open"), vec![Level::Warning]);
        assert!(levels("_Open", "_Show").is_empty());
    }

    #[test]
    fn changed_edge_space_warns() {
        assert_eq!(levels("Name: ", "Name:"), vec![Level::Warning]);
    }

    #[test]
    fn forbidden_word_warns() {
        let found = problems("Open the room", "Open the channel");
        assert_eq!(found.len(), 1);
        assert!(found[0].what.contains("Use \"room\""), "{found:?}");
        assert_eq!(
            levels("Leave the channel", "Leave this channel"),
            vec![Level::Warning]
        );
        assert_eq!(
            levels("Open it", "Open a private chat"),
            vec![Level::Warning]
        );
    }

    #[test]
    fn plural_forms_checked_and_named() {
        let plural = Entry {
            id: "One file".to_owned(),
            plural: Some("{n} files".to_owned()),
            ..Entry::default()
        };
        let found = check(
            &plural,
            &["One file".to_owned(), "{count} files".to_owned()],
            &[],
            Some(INSTRUCTION),
        );
        assert_eq!(found.len(), 1);
        assert!(found[0].what.starts_with("Form 2: "), "{found:?}");
    }

    #[test]
    fn errors_come_before_warnings() {
        let found = problems("_Open {n}", "Open");
        assert_eq!(found.first().map(|p| p.level), Some(Level::Error));
        assert_eq!(found.last().map(|p| p.level), Some(Level::Warning));
    }

    #[test]
    fn term_table_skips_header_rule() {
        let found = terms(TERMS);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].not, vec!["channel", "chat room"]);
    }

    #[test]
    fn project_terms_parse() {
        let markdown = std::fs::read_to_string("../../docs/ste/terms.md").unwrap();
        assert!(terms(&markdown).iter().any(|t| t.term == "buddy list"));
    }

    #[test]
    fn unread_string_no_ste_check() {
        let found = check(&entry("a;b;"), &["a;b;c;".to_owned()], &[], None);
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn reading_comes_from_gate_extraction() {
        let reading = |entry: &Entry, read: fn(&str) -> Option<String>| {
            reading_in(entry, |file| Some(Rc::new(spans(file, &read(file)?)?)))
        };
        let files: fn(&str) -> Option<String> = |name| match name {
            "a.blp" => Some("label: _(\"Open the room\");\n".to_owned()),
            "b.desktop.in" => Some("Keywords=matrix;chat;\nComment=Chat on Matrix\n".to_owned()),
            _ => None,
        };
        let at = |file: &str, line: usize, id: &str| Entry {
            id: id.to_owned(),
            references: vec![crate::po::Reference {
                file: file.to_owned(),
                line,
            }],
            ..Entry::default()
        };
        assert_eq!(
            reading(&at("a.blp", 1, "Open the room"), files),
            Some(INSTRUCTION)
        );
        assert_eq!(
            reading(&at("b.desktop.in", 2, "Chat on Matrix"), files),
            Some(Reading { procedural: false })
        );
        assert_eq!(reading(&at("b.desktop.in", 1, "matrix;chat;"), files), None);
        assert_eq!(reading(&at("gone.rs", 1, "x"), files), None);
    }

    #[test]
    fn unedited_string_reports_forbidden_words() {
        let found = problems("Leave the channel", "Leave the channel");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].what.contains("Use \"room\""), "{found:?}");
        assert!(problems("Leave the room", "Leave the room").is_empty());
    }

    #[test]
    fn table_header_is_no_term() {
        let found =
            terms("| Use | Not |\n|---|---|\n| make sure that | ensure |\n| Write | Not |\n");
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].term, "make sure that");
    }

    #[test]
    fn paired_term_replaces_once() {
        let table = "| Term | Not |\n|---|---|\n| sign in, sign out | log in, log out |\n\
                     | open (a room) | load |\n| open | load |\n| show | display |\n| show | display |\n";
        let paired = terms(table);
        assert_eq!(
            terms_in("Log out, then load and display it", &paired),
            vec![
                ("log out", "sign out".to_owned()),
                ("load", "open".to_owned()),
                ("display", "show".to_owned())
            ]
        );
        assert_eq!(terms_in("Private\nchat", &terms(TERMS)).len(), 1);
    }

    #[test]
    fn terms_in_finds_swappable_only() {
        let terms = terms(TERMS);
        assert!(terms_in("Open {channel}", &terms).is_empty());
        assert!(terms_in("private, chat", &terms).is_empty());
    }

    #[test]
    fn terms_in_finds_multi_word() {
        let terms = terms(TERMS);
        assert_eq!(
            terms_in("Open a private chat in the channel", &terms),
            vec![
                ("channel", "room".to_owned()),
                ("private chat", "direct message".to_owned())
            ]
        );
        assert!(terms_in("Open the channels", &terms).is_empty());
    }

    #[test]
    fn swap_term_keeps_case() {
        assert_eq!(
            swap_term("Channel and channel", "channel", "room"),
            "Room and room"
        );
        assert_eq!(swap_term("channels", "channel", "room"), "channels");
        assert_eq!(
            swap_term("Send a Private  chat", "private chat", "direct message"),
            "Send a Direct message"
        );
        assert_eq!(
            swap_term("private, chat", "private chat", "dm"),
            "private, chat"
        );
        assert_eq!(swap_term("", "channel", "room"), "");
    }

    #[test]
    fn swap_term_skips_placeholders_tags() {
        assert_eq!(
            swap_term("{channel} left the channel", "channel", "room"),
            "{channel} left the room"
        );
        assert_eq!(
            swap_term("<channel>channel</channel>", "channel", "room"),
            "<channel>room</channel>"
        );
        assert_eq!(
            swap_term("Use < 5 channel", "channel", "room"),
            "Use < 5 room"
        );
        assert_eq!(
            swap_term("a < 5 channel > b", "channel", "room"),
            "a < 5 room > b"
        );
    }

    #[test]
    fn reading_in_uses_given_spans() {
        let spans = |_: &str| {
            Some(Rc::new(vec![Span {
                line: 4,
                text: "Open".to_owned(),
                procedural: false,
            }]))
        };
        let at = Entry {
            id: "Open".to_owned(),
            references: vec![crate::po::Reference {
                file: "x.rs".to_owned(),
                line: 5,
            }],
            ..Entry::default()
        };
        assert_eq!(reading_in(&at, spans), Some(Reading { procedural: false }));
        assert_eq!(reading_in(&at, |_| None), None);
    }

    #[test]
    fn finding_names_words() {
        assert_eq!(
            with_quote("Use a verb".into(), "Don't"),
            "Use a verb (“Don't”)"
        );
        assert_eq!(
            with_quote("“Don't” is banned".into(), "Don't"),
            "“Don't” is banned"
        );
        assert_eq!(with_quote("Long".into(), " "), "Long");
    }
}
