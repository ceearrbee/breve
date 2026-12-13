// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Checks of one help page as Markdown, for the editor's help pane. The prose rules run on the
//! Mallard the page writes, as the gate reads it, and each finding maps back to its Markdown line.

use ste::extract::{self, Kind};

use super::{mallard, markdown};
use crate::checks::{self, Level, Problem, Reading};

/// Each problem in `text` with its 1-based line. A page that can't be read gives one error.
pub fn check_page(text: &str) -> Vec<(usize, Problem)> {
    let page = match markdown::read(text) {
        Ok(page) => page,
        Err(what) => return vec![(error_line(text, &what), error(what))],
    };
    let xml = mallard::write(&page);
    let description = Reading { procedural: false };
    let lines: Vec<String> = text.lines().map(letters).collect();
    // Spans come in page order; each search starts at the line of the span before it.
    let mut from = 0;
    let mut out: Vec<(usize, Problem)> = Vec::new();
    for span in extract::spans(Kind::Mallard, &xml) {
        let line = line_of(&lines, &span.text, from);
        from = line - 1;
        out.extend(
            checks::ste_text(&span.text, description)
                .into_iter()
                .map(|problem| (line, problem)),
        );
    }
    out.sort_by_key(|(line, problem)| (*line, problem.level));
    out
}

fn error(what: String) -> Problem {
    Problem {
        level: Level::Error,
        rule: None,
        what,
    }
}

// The reader counts lines from the end of the front matter; the file line is later by its length.
fn error_line(text: &str, what: &str) -> usize {
    let Some(body_line) = what
        .strip_prefix("line ")
        .and_then(|rest| rest.split(':').next())
        .and_then(|n| n.parse::<usize>().ok())
    else {
        return 1;
    };
    let front = text
        .strip_prefix("---\n")
        .and_then(|rest| rest.find("\n---\n"))
        .map_or(0, |end| text[..end + 4].lines().count() + 1);
    body_line + front
}

fn letters(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

// The first Markdown line at or after index `from` that holds the start of `span`, else the
// first anywhere, else line 1. A span with no letters keeps line `from + 1`.
fn line_of(lines: &[String], span: &str, from: usize) -> usize {
    let head: String = letters(span).chars().take(30).collect();
    if head.is_empty() {
        return from + 1;
    }
    let holds = |line: &String| line.contains(&head);
    lines
        .iter()
        .skip(from)
        .position(holds)
        .map(|at| at + from)
        .or_else(|| lines.iter().position(holds))
        .map_or(1, |at| at + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "---\nid: test\ntype: topic\ndesc: A short page.\n---\n\n# Test\n\n";

    #[test]
    fn clean_page_no_problem() {
        let text = format!("{PAGE}Open the room.\n");
        assert!(check_page(&text).is_empty(), "{:?}", check_page(&text));
    }

    #[test]
    fn rule_finding_warns_on_line() {
        let text = format!("{PAGE}Open the room.\n\nSimply close it.\n");
        let found = check_page(&text);
        assert!(!found.is_empty());
        assert!(
            found
                .iter()
                .all(|(line, p)| *line == 11 && p.level == Level::Warning),
            "{found:?}"
        );
    }

    #[test]
    fn repeated_sentence_finds_each_line() {
        let text = format!("{PAGE}Simply close it.\n\nOpen the room.\n\nSimply close it.\n");
        let lines: Vec<usize> = check_page(&text).iter().map(|(line, _)| *line).collect();
        assert!(lines.contains(&9) && lines.contains(&13), "{lines:?}");
    }

    #[test]
    fn unreadable_page_errors_at_line() {
        let text = format!("{PAGE}## No id here\n");
        let found = check_page(&text);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].1.level, Level::Error);
        assert_eq!(found[0].0, 9, "{found:?}");
    }

    #[test]
    fn no_front_matter_errors() {
        let found = check_page("# Title\n");
        assert_eq!(found[0].0, 1);
        assert_eq!(found[0].1.level, Level::Error);
    }
}

#[cfg(test)]
mod project {
    // The gate allows no findings in the help; the pane must agree on every page.
    #[test]
    fn project_help_pages_are_clean() {
        let help = std::path::Path::new("../../help/C");
        let dir = tempfile::tempdir().unwrap();
        super::super::export(help, dir.path()).unwrap();
        for id in super::super::ids(dir.path()).unwrap() {
            let text = std::fs::read_to_string(dir.path().join(format!("{id}.md"))).unwrap();
            let found = super::check_page(&text);
            assert!(found.is_empty(), "{id}: {found:?}");
        }
    }
}
