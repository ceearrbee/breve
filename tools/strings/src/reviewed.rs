// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Strings marked reviewed in the string editor, one key per line in `po/.strings-reviewed`.
//! The key holds the current text; an edit after the review clears the mark.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::po::Entry;

pub fn path(root: &Path) -> PathBuf {
    root.join("po/.strings-reviewed")
}

/// The key of `entry` with its current `texts`: the context and each form, tab-separated, with
/// backslash, tab and newline escaped so the key is one line.
pub fn key(entry: &Entry, texts: &[String]) -> String {
    std::iter::once(entry.context.as_deref().unwrap_or_default())
        .chain(texts.iter().map(String::as_str))
        .map(crate::write::desktop)
        .collect::<Vec<_>>()
        .join("\t")
}

/// The marked keys. A missing file is an empty set; any other read error is returned, and the
/// next write then doesn't replace marks it couldn't read.
pub fn read(root: &Path) -> std::io::Result<BTreeSet<String>> {
    let text = match std::fs::read_to_string(path(root)) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    Ok(text
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect())
}

pub fn write(root: &Path, keys: &BTreeSet<String>) -> std::io::Result<()> {
    let text: String = keys.iter().map(|key| format!("{key}\n")).collect();
    crate::write::replace_file(&path(root), &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreadable_file_errors() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("po")).unwrap();
        std::fs::write(path(dir.path()), [0xff, 0xfe, b'\n']).unwrap();
        assert!(read(dir.path()).is_err());
    }

    #[test]
    fn missing_file_is_empty_set() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read(dir.path()).unwrap().is_empty());
    }

    fn entry(context: Option<&str>) -> Entry {
        Entry {
            id: "Open".to_owned(),
            context: context.map(str::to_owned),
            ..Entry::default()
        }
    }

    #[test]
    fn key_separates_context_and_forms() {
        let plain = key(&entry(None), &["Open\tnow\nplease\\".to_owned()]);
        assert!(!plain.contains('\n'), "{plain}");
        assert_eq!(plain, "\tOpen\\tnow\\nplease\\\\");
        assert_ne!(
            key(&entry(Some("menu")), &["Open".to_owned()]),
            key(&entry(None), &["Open".to_owned()])
        );
        assert_ne!(
            key(&entry(None), &["a".to_owned(), "b".to_owned()]),
            key(&entry(None), &["a\tb".to_owned()])
        );
    }

    #[test]
    fn edit_changes_key() {
        let before = key(&entry(None), &["Open".to_owned()]);
        assert_ne!(before, key(&entry(None), &["Show".to_owned()]));
    }

    #[test]
    fn marks_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("po")).unwrap();
        assert!(read(dir.path()).unwrap().is_empty());
        let keys: BTreeSet<String> = [key(&entry(None), &["Open\nit".to_owned()])].into();
        write(dir.path(), &keys).unwrap();
        assert_eq!(read(dir.path()).unwrap(), keys);
        write(dir.path(), &BTreeSet::new()).unwrap();
        assert!(read(dir.path()).unwrap().is_empty());
    }
}
