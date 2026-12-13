// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! One pass of a review file over the tree: check, pending or apply.

use std::ops::Range;
use std::path::Path;

use crate::apply::{self, Change, Outcome, Source};
use crate::po;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Check,
    Pending,
    Apply,
}

#[derive(Debug, Default)]
pub struct Report {
    pub edits: Vec<String>,
    pub done: usize,
    pub problems: Vec<String>,
}

pub fn run(mode: Mode, file: &Path, root: &Path) -> Result<Report, String> {
    let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    let entries = po::parse(&text)?;
    let mut report = Report::default();
    let wanted: Vec<_> = entries
        .into_iter()
        .filter_map(|entry| {
            let changes = match mode {
                Mode::Check => identity(&entry),
                Mode::Pending | Mode::Apply => apply::changes(&entry),
            };
            let bad = changes
                .iter()
                .find(|c| apply::placeholders(&c.from) != apply::placeholders(&c.to));
            if let Some(bad) = bad {
                report.problems.push(format!(
                    "{:?} -> {:?}: the {{placeholders}} differ, so the entry is skipped",
                    bad.from, bad.to
                ));
                return None;
            }
            (!changes.is_empty()).then_some((entry, changes))
        })
        .collect();
    // The texts that this apply wrote, for the canonical list.
    let mut landed: Vec<String> = Vec::new();
    for (name, places) in apply::by_file(&wanted) {
        if !po::inside_tree(name) {
            report.problems.push(format!(
                "{name}: the place is outside the tree, so it is skipped"
            ));
            continue;
        }
        let path = root.join(name);
        let source = match Source::load(&path) {
            Ok(Some(source)) => source,
            Ok(None) => {
                for (_, reference) in places {
                    report.problems.push(format!(
                        "{name}:{}: this kind of file needs a hand edit",
                        reference.line
                    ));
                }
                continue;
            }
            Err(error) => {
                report.problems.push(format!("{name}: {error}"));
                continue;
            }
        };
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        let mut named: Vec<String> = Vec::new();
        let mut texts: Vec<String> = Vec::new();
        for (changes, reference) in places {
            for change in changes {
                for outcome in source.locate(change, reference.line) {
                    let place = format!("{name}:{}", reference.line);
                    match outcome {
                        Outcome::Edit(range, text) => {
                            named.push(format!("{place}: {:?} -> {:?}", change.from, change.to));
                            texts.push(change.to.clone());
                            edits.push((range, text));
                        }
                        Outcome::Done => report.done += 1,
                        Outcome::Missing(why) => report
                            .problems
                            .push(format!("{place}: {:?}: {why}", change.from)),
                    }
                }
            }
        }
        // The count holds only what the rewrite writes.
        let dropped = apply::overlaps(&edits);
        let mut kept = Vec::new();
        for (index, (edit, text)) in named.into_iter().zip(texts).enumerate() {
            if dropped.contains(&index) {
                report
                    .problems
                    .push(format!("{edit}: another edit covers this place"));
            } else {
                report.edits.push(edit);
                kept.push(text);
            }
        }
        if mode == Mode::Apply && !edits.is_empty() {
            let text = apply::rewrite(&source.text, edits);
            match crate::write::replace_file(&path, &text) {
                Ok(()) => landed.extend(kept),
                Err(error) => report
                    .problems
                    .push(format!("{name}: not written: {error}")),
            }
        }
    }
    if mode == Mode::Apply {
        let new_texts: Vec<String> = landed;
        if !new_texts.is_empty() {
            let canonical_path = root.join("docs/ste/canonical.txt");
            if let Err(error) = ste::canonical::append(&canonical_path, &new_texts) {
                report
                    .problems
                    .push(format!("{}: {error}", canonical_path.display()));
            }
        }
    }
    Ok(report)
}

fn identity(entry: &po::Entry) -> Vec<Change> {
    let singular = Change {
        from: entry.id.clone(),
        to: entry.id.clone(),
        plural: false,
    };
    let plural = entry.plural.iter().map(|text| Change {
        from: text.clone(),
        to: text.clone(),
        plural: true,
    });
    std::iter::once(singular).chain(plural).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(review: &str) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "breve-strings-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("src/a.rs"),
            "fn f() {\n    gettext(\"Open\");\n    gettext(\"{n} new\").replace(\"{n}\", n);\n}\n",
        )
        .unwrap();
        std::fs::write(dir.join("src/b.blp"), "label: _(\"Open\");\n").unwrap();
        std::fs::write(dir.join("review.po"), review).unwrap();
        dir
    }

    const REVIEW: &str = "#: src/a.rs:2 src/b.blp:1\nmsgid \"Open\"\nmsgstr \"Show\"\n\n\
                          #: src/a.rs:3\nmsgid \"{n} new\"\nmsgstr \"{count} new\"\n";

    #[test]
    fn apply_writes_all_skips_placeholder() {
        let dir = tree(REVIEW);
        let report = run(Mode::Apply, &dir.join("review.po"), &dir).unwrap();
        assert_eq!(report.edits.len(), 2);
        assert_eq!(report.problems.len(), 1, "{:?}", report.problems);
        let rust = std::fs::read_to_string(dir.join("src/a.rs")).unwrap();
        assert!(rust.contains("gettext(\"Show\")") && rust.contains("\"{n} new\""));
        let blp = std::fs::read_to_string(dir.join("src/b.blp")).unwrap();
        assert_eq!(blp, "label: _(\"Show\");\n");

        let again = run(Mode::Apply, &dir.join("review.po"), &dir).unwrap();
        assert_eq!((again.edits.len(), again.done), (0, 2));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_written_text_becomes_canonical() {
        let review = "#: src/a.rs:2 src/b.blp:1\nmsgid \"Open\"\nmsgstr \"Show\"\n\n\
                      #: src/a.rs:3\nmsgid \"{n} new\"\nmsgstr \"{count} new\"\n\n\
                      #: src/a.rs:40\nmsgid \"Absent\"\nmsgstr \"Gone\"\n";
        let dir = tree(review);
        run(Mode::Apply, &dir.join("review.po"), &dir).unwrap();
        let list = ste::canonical::load(&dir.join("docs/ste/canonical.txt"));
        assert!(list.contains("Show"));
        assert!(!list.contains("{count} new"), "a skipped change");
        assert!(!list.contains("Gone"), "a change with no place");
        std::fs::remove_dir_all(dir).unwrap();
    }

    // A user edit that breaks a rule still passes the gate after the apply, because the gate reads
    // the written source and the canonical list holds the text. A quote, a line end and a mnemonic
    // stay in the match.
    #[test]
    fn rule_breaking_edit_passes_gate() {
        use ste::extract::{spans, Kind};
        let to = "Simply open the \\\"room\\\" now;\\nit's gone";
        let review = format!("#: src/a.rs:2 src/b.blp:1\nmsgid \"Open\"\nmsgstr \"{to}\"\n");
        let dir = tree(&review);
        let report = run(Mode::Apply, &dir.join("review.po"), &dir).unwrap();
        assert_eq!(report.edits.len(), 2, "{:?}", report.problems);
        let list = ste::canonical::load(&dir.join("docs/ste/canonical.txt"));
        for (file, kind) in [("src/a.rs", Kind::Rust), ("src/b.blp", Kind::Blueprint)] {
            let source = std::fs::read_to_string(dir.join(file)).unwrap();
            let found: Vec<_> = spans(kind, &source)
                .into_iter()
                .filter(|span| span.text.contains("room"))
                .collect();
            assert!(!found.is_empty(), "{file}: the gate reads the edit");
            for span in found {
                assert!(
                    !ste::rules::check(&span).is_empty(),
                    "{file}: the text breaks a rule, else this test proves nothing"
                );
                assert!(
                    list.contains(&span.text),
                    "{file}: {:?} is not exempt",
                    span.text
                );
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn pending_writes_nothing() {
        let dir = tree(REVIEW);
        let report = run(Mode::Pending, &dir.join("review.po"), &dir).unwrap();
        assert_eq!(report.edits.len(), 2);
        let rust = std::fs::read_to_string(dir.join("src/a.rs")).unwrap();
        assert!(rust.contains("gettext(\"Open\")"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn check_names_unwritable_place() {
        let catalog =
            "#: src/a.rs:2 src/a.rs:9 data/x.gschema.xml:1\nmsgid \"Open\"\nmsgstr \"\"\n";
        let dir = tree(catalog);
        let report = run(Mode::Check, &dir.join("review.po"), &dir).unwrap();
        assert_eq!(report.edits.len(), 1);
        assert_eq!(report.problems.len(), 2, "{:?}", report.problems);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn outside_place_not_written() {
        let dir = tree("#: ../outside.rs:1\nmsgid \"Open\"\nmsgstr \"Show\"\n");
        let outside = dir.parent().unwrap().join("outside.rs");
        let report = run(Mode::Apply, &dir.join("review.po"), &dir).unwrap();
        assert!(report.edits.is_empty());
        assert_eq!(report.problems.len(), 1, "{:?}", report.problems);
        assert!(report.problems[0].contains("outside the tree"));
        assert!(!outside.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn overlapping_edit_not_counted() {
        let review = "#: src/a.rs:2\nmsgid \"Open\"\nmsgstr \"Show\"\n\n\
                      #: src/a.rs:2\nmsgctxt \"x\"\nmsgid \"Open\"\nmsgstr \"View\"\n";
        let dir = tree(review);
        let report = run(Mode::Apply, &dir.join("review.po"), &dir).unwrap();
        assert_eq!(report.edits.len(), 1, "{:?}", report.edits);
        assert_eq!(report.problems.len(), 1, "{:?}", report.problems);
        assert!(report.problems[0].contains("another edit covers"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_review_file_errors() {
        assert!(run(
            Mode::Apply,
            Path::new("/nonexistent/review.po"),
            Path::new(".")
        )
        .is_err());
    }
}
