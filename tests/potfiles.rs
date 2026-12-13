// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `po/POTFILES.in` must name every file with a user-visible string. `xgettext` reads only that list.
//! A file left out adds nothing to the catalog and fails no build; these two tests report the drift.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn files_with_strings(root: &Path) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut stack = vec![root.join("src")];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let marked = match path.extension().and_then(|e| e.to_str()) {
                Some("rs") => holds_rust_call(&path),
                Some("blp") => {
                    std::fs::read_to_string(&path).is_ok_and(|text| text.contains("_(\""))
                }
                _ => false,
            };
            if marked {
                found.insert(relative(root, &path));
            }
        }
    }
    found
}

// Whether `path` calls `gettext` on a literal; the pattern's open bracket skips crate mentions.
fn holds_rust_call(path: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(path) else {
        return false;
    };
    ["gettext(", "ngettext(", "pgettext(", "npgettext(", "N_("]
        .iter()
        .any(|call| text.contains(call))
}

fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn listed(root: &Path) -> BTreeSet<String> {
    let text = std::fs::read_to_string(root.join("po/POTFILES.in")).expect("po/POTFILES.in");
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(ToOwned::to_owned)
        .collect()
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn files_with_strings_listed() {
    let root = root();
    let missing: Vec<String> = files_with_strings(&root)
        .difference(&listed(&root))
        .cloned()
        .collect();
    assert!(
        missing.is_empty(),
        "these files hold a translatable string and are absent from po/POTFILES.in:\n  {}",
        missing.join("\n  ")
    );
}

// `xgettext` stops on a missing listed path, which a moved file leaves behind.
#[test]
fn every_listed_file_exists() {
    let root = root();
    let gone: Vec<String> = listed(&root)
        .into_iter()
        .filter(|path| !root.join(path).exists())
        .collect();
    assert!(
        gone.is_empty(),
        "po/POTFILES.in names files that are not there:\n  {}",
        gone.join("\n  ")
    );
}
