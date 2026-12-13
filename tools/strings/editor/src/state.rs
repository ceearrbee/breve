// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! State the editor windows share: the review file draft, the term list, the source files the
//! checks read, and the problems.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use breve_strings::checks::{self, Level, Problem, Span, Term};
use breve_strings::draft::Draft;

pub const REVIEW: &str = "po/review.po";

pub struct State {
    pub root: PathBuf,
    pub draft: RefCell<Draft>,
    terms: Vec<Term>,
    files: RefCell<HashMap<String, Option<Rc<str>>>>,
    spans: RefCell<HashMap<String, Option<Rc<Vec<Span>>>>>,
    problems: RefCell<Vec<Vec<Problem>>>,
    reviewed: RefCell<BTreeSet<String>>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub strings: usize,
    pub edited: usize,
    pub unsaved: usize,
    pub errors: usize,
    pub warnings: usize,
    pub reviewed: usize,
}

impl State {
    pub fn load(root: &Path) -> Result<Rc<Self>, String> {
        let draft = Draft::load(&root.join(REVIEW))?;
        let terms = std::fs::read_to_string(root.join("docs/ste/terms.md"))
            .map(|text| checks::terms(&text))
            .unwrap_or_default();
        let count = draft.entries.len();
        let state =
            Rc::new(Self {
                root: root.to_owned(),
                draft: RefCell::new(draft),
                terms,
                files: RefCell::default(),
                spans: RefCell::default(),
                problems: RefCell::new(vec![Vec::new(); count]),
                reviewed: RefCell::new(breve_strings::reviewed::read(root).map_err(|e| {
                    format!("{}: {e}", breve_strings::reviewed::path(root).display())
                })?),
            });
        state.recheck_all();
        state.publish_site_edits(None);
        Ok(state)
    }

    /// Writes the web site edits where `just site-live` reads them, after a change to entry
    /// `changed` or for every entry with `None`. Strings of the app write nothing. A failure only
    /// costs the live view and isn't reported.
    pub fn publish_site_edits(&self, changed: Option<usize>) {
        let draft = self.draft.borrow();
        let touches_site = changed.is_none_or(|index| {
            draft
                .entries
                .get(index)
                .is_some_and(breve_strings::site::is_site)
        });
        if touches_site {
            let _ = breve_strings::site::write_live(&self.root, &draft);
        }
    }

    pub fn reload(&self) -> Result<(), String> {
        let draft = Draft::load(&self.root.join(REVIEW))?;
        *self.problems.borrow_mut() = vec![Vec::new(); draft.entries.len()];
        *self.draft.borrow_mut() = draft;
        self.files.borrow_mut().clear();
        self.spans.borrow_mut().clear();
        self.recheck_all();
        self.publish_site_edits(None);
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.draft.borrow().entries.len()
    }

    pub fn source(&self, file: &str) -> Option<Rc<str>> {
        let mut files = self.files.borrow_mut();
        files
            .entry(file.to_owned())
            .or_insert_with(|| {
                breve_strings::po::inside_tree(file)
                    .then(|| std::fs::read_to_string(self.root.join(file)).ok())
                    .flatten()
                    .map(Rc::from)
            })
            .clone()
    }

    fn spans_of(&self, file: &str) -> Option<Rc<Vec<Span>>> {
        if let Some(found) = self.spans.borrow().get(file) {
            return found.clone();
        }
        let found = self
            .source(file)
            .and_then(|source| checks::spans(file, &source))
            .map(Rc::new);
        self.spans
            .borrow_mut()
            .insert(file.to_owned(), found.clone());
        found
    }

    pub fn terms(&self) -> &[Term] {
        &self.terms
    }

    pub fn problems(&self, index: usize) -> Vec<Problem> {
        self.problems.borrow()[index].clone()
    }

    pub fn has_error(&self, index: usize) -> bool {
        self.problems.borrow()[index]
            .iter()
            .any(|problem| problem.level == Level::Error)
    }

    pub fn has_warning(&self, index: usize) -> bool {
        !self.has_error(index)
            && self.problems.borrow()[index]
                .iter()
                .any(|problem| problem.level == Level::Warning)
    }

    pub fn recheck(&self, index: usize) {
        let found = {
            let draft = self.draft.borrow();
            let entry = &draft.entries[index];
            // Unedited strings are checked too; Ctrl+E walks every open warning.
            let reading = checks::reading_in(entry, |file| self.spans_of(file));
            checks::check(entry, draft.texts(index), &self.terms, reading)
        };
        self.problems.borrow_mut()[index] = found;
    }

    fn recheck_all(&self) {
        for index in 0..self.len() {
            self.recheck(index);
        }
    }

    pub fn counts(&self) -> Counts {
        let draft = self.draft.borrow();
        let all = 0..draft.entries.len();
        Counts {
            strings: draft.entries.len(),
            edited: all.clone().filter(|&i| draft.edited(i)).count(),
            unsaved: draft.unsaved_count(),
            errors: all.clone().filter(|&i| self.has_error(i)).count(),
            warnings: all.clone().filter(|&i| self.has_warning(i)).count(),
            reviewed: all.filter(|&i| self.is_reviewed(i)).count(),
        }
    }

    pub fn is_reviewed(&self, index: usize) -> bool {
        let draft = self.draft.borrow();
        let key = breve_strings::reviewed::key(&draft.entries[index], draft.texts(index));
        self.reviewed.borrow().contains(&key)
    }

    /// Toggles the mark and returns the new one.
    pub fn toggle_reviewed(&self, index: usize) -> Result<bool, String> {
        let key = {
            let draft = self.draft.borrow();
            breve_strings::reviewed::key(&draft.entries[index], draft.texts(index))
        };
        let mut reviewed = self.reviewed.borrow_mut();
        let now = reviewed.insert(key.clone());
        if !now {
            reviewed.remove(&key);
        }
        if let Err(error) = breve_strings::reviewed::write(&self.root, &reviewed) {
            // The mark stays as the file holds it.
            if now {
                reviewed.remove(&key);
            } else {
                reviewed.insert(key);
            }
            return Err(error.to_string());
        }
        Ok(now)
    }

    pub fn blocked(&self) -> Vec<usize> {
        let draft = self.draft.borrow();
        (0..draft.entries.len())
            .filter(|&i| draft.edited(i) && self.has_error(i))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REVIEW_TEXT: &str = r#"msgid ""
msgstr ""
"Content-Type: text/plain; charset=UTF-8\n"

#: src/test.rs:1
msgid "Do not open it"
msgstr "Do not open it"

#: src/test.rs:2
msgid "Hello {name}"
msgstr "Hello {name}"
"#;

    #[test]
    fn ste_findings_never_block_apply() {
        let dir = std::env::temp_dir().join(format!("state-test-{}", std::process::id()));
        let po_dir = dir.join("po");
        std::fs::create_dir_all(&po_dir).unwrap();
        std::fs::write(dir.join(REVIEW), REVIEW_TEXT).unwrap();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("src/test.rs"),
            "gettext(\"Do not open it\");\ngettext(\"Hello {name}\");\n",
        )
        .unwrap();

        let state = State::load(&dir).unwrap();
        state.draft.borrow_mut().set(0, 0, "Simply open it");
        state.recheck(0);

        state.draft.borrow_mut().set(1, 0, "Hello {user}");
        state.recheck(1);

        assert!(
            state.problems(0).iter().any(|p| p.rule.is_some()),
            "the STE rules ran: {:?}",
            state.problems(0)
        );
        assert!(!state.has_error(0));
        assert!(state.has_error(1));
        assert_eq!(state.blocked(), vec![1]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unedited_checked_marks_follow_text() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("po")).unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(
            dir.path().join(REVIEW),
            REVIEW_TEXT.replace("Do not open it", "Simply open it"),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("src/test.rs"),
            "gettext(\"Simply open it\");\ngettext(\"Hello {name}\");\n",
        )
        .unwrap();
        let state = State::load(dir.path()).unwrap();
        assert!(state.has_warning(0), "{:?}", state.problems(0));
        assert!(!state.is_reviewed(1));
        assert_eq!(state.toggle_reviewed(1), Ok(true));
        assert!(state.is_reviewed(1));
        assert_eq!(state.counts().reviewed, 1);
        state.draft.borrow_mut().set(1, 0, "Hi {name}");
        assert!(!state.is_reviewed(1), "an edit clears the mark");
        state.draft.borrow_mut().set(1, 0, "Hello {name}");
        assert_eq!(state.toggle_reviewed(1), Ok(false));
        assert!(State::load(dir.path()).map(|s| !s.is_reviewed(1)).unwrap());
    }
}

#[cfg(test)]
mod load_time {
    // Every string is checked at load; the load of the project review must stay quick.
    #[test]
    fn project_review_loads_under_5s() {
        let root = std::path::Path::new("../../..");
        if !root.join(super::REVIEW).exists() {
            eprintln!("no po/review.po: skipped");
            return;
        }
        let start = std::time::Instant::now();
        let state = super::State::load(root).unwrap();
        let took = start.elapsed();
        eprintln!("{} strings checked in {took:?}", state.len());
        assert!(took.as_secs() < 5, "{took:?}");
    }
}
