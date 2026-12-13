// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Writes where each string appears into a review, as `#.` lines above its `#:` references. See
//! [`crate::context`] for what each note says.

use std::collections::HashMap;

use crate::po::{references, Reference};

const PLACES: usize = 3;

/// `review` with a note above each entry that has none. `read` returns a source file's text or
/// `None`. Pure over `read`.
pub fn annotate(review: &str, read: impl Fn(&str) -> Option<String>) -> String {
    let mut sources: HashMap<String, Option<String>> = HashMap::new();
    let mut out = String::with_capacity(review.len() * 2);
    for block in review.split_inclusive("\n\n") {
        let refs: Vec<Reference> = block
            .lines()
            .filter_map(|line| line.strip_prefix("#:"))
            .flat_map(references)
            .collect();
        let noted = block.lines().any(|line| line.starts_with("#."));
        let Some(at) = block
            .find("\n#:")
            .map(|i| i + 1)
            .or_else(|| block.starts_with("#:").then_some(0))
        else {
            out.push_str(block);
            continue;
        };
        if noted || refs.is_empty() {
            out.push_str(block);
            continue;
        }
        let notes = notes_for(&refs, |file| {
            sources
                .entry(file.to_owned())
                .or_insert_with(|| read(file))
                .clone()
        });
        out.push_str(&block[..at]);
        for note in notes {
            out.push_str("#. ");
            out.push_str(&note);
            out.push('\n');
        }
        out.push_str(&block[at..]);
    }
    out
}

fn notes_for(refs: &[Reference], mut read: impl FnMut(&str) -> Option<String>) -> Vec<String> {
    let several = refs.len() > 1;
    let mut notes = Vec::new();
    for reference in refs.iter().take(PLACES) {
        let Some(source) = read(&reference.file) else {
            continue;
        };
        let mut lines = crate::context::describe(&reference.file, &source, reference.line);
        if several {
            if let Some(first) = lines.first_mut() {
                *first = format!("[{}:{}] {first}", reference.file, reference.line);
            }
        }
        notes.extend(lines);
    }
    if refs.len() > PLACES {
        let more = refs.len() - PLACES;
        notes.push(if more == 1 {
            "And 1 more place.".to_owned()
        } else {
            format!("And {more} more places.")
        });
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    const REVIEW: &str = "msgid \"\"\nmsgstr \"\"\n\"Language: en\\n\"\n\n\
                          #: src/a.rs:2\nmsgid \"Open\"\nmsgstr \"Open\"\n\n\
                          #: src/b.blp:2\n#, c-format\nmsgid \"Close\"\nmsgstr \"Close\"\n";

    fn read(file: &str) -> Option<String> {
        match file {
            "src/a.rs" => Some("fn show() {\n    gettext(\"Open\");\n}\n".to_owned()),
            "src/b.blp" => {
                Some("Gtk.Button close_button {\n  label: _(\"Close\");\n}\n".to_owned())
            }
            _ => None,
        }
    }

    #[test]
    fn entry_note_above_references() {
        let out = annotate(REVIEW, read);
        assert!(out.contains("#. Rust: in fn show.\n#: src/a.rs:2\nmsgid \"Open\""));
        assert!(
            out.contains("#. Blueprint: the label of Gtk.Button close_button.\n#: src/b.blp:2\n")
        );
        assert!(
            out.starts_with("msgid \"\"\nmsgstr \"\"\n"),
            "the header stays as it was"
        );
    }

    #[test]
    fn second_run_adds_nothing() {
        let once = annotate(REVIEW, read);
        assert_eq!(annotate(&once, read), once);
    }

    #[test]
    fn several_places_each_labeled() {
        let refs = vec![
            Reference {
                file: "src/a.rs".into(),
                line: 2,
            },
            Reference {
                file: "src/b.blp".into(),
                line: 2,
            },
            Reference {
                file: "src/c.rs".into(),
                line: 1,
            },
            Reference {
                file: "src/d.rs".into(),
                line: 1,
            },
        ];
        let notes = notes_for(&refs, read);
        assert_eq!(notes[0], "[src/a.rs:2] Rust: in fn show.");
        assert!(notes[1].starts_with("[src/b.blp:2] Blueprint:"));
        assert_eq!(notes.last().map(String::as_str), Some("And 1 more place."));
    }

    #[test]
    fn unreadable_file_keeps_entry() {
        let review = "#: src/gone.rs:1\nmsgid \"X\"\nmsgstr \"X\"\n";
        assert_eq!(annotate(review, read), review);
    }
}
