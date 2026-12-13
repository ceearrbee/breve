// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A review file as the string editor holds it: the entries, with their file and edited texts.

use std::path::{Path, PathBuf};

use crate::po::{self, Entry};

pub struct Draft {
    path: PathBuf,
    source: String,
    pub entries: Vec<Entry>,
    texts: Vec<Vec<String>>,
}

impl Draft {
    pub fn load(path: &Path) -> Result<Self, String> {
        let source =
            std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(path, source)
    }

    fn parse(path: &Path, source: String) -> Result<Self, String> {
        let entries = po::parse(&source).map_err(|e| format!("{}: {e}", path.display()))?;
        let texts = entries.iter().map(|entry| entry.texts.clone()).collect();
        Ok(Self {
            path: path.to_owned(),
            source,
            entries,
            texts,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn texts(&self, index: usize) -> &[String] {
        &self.texts[index]
    }

    pub fn sources(&self, index: usize) -> Vec<String> {
        let entry = &self.entries[index];
        (0..self.texts[index].len())
            .map(|form| match form {
                0 => entry.id.clone(),
                _ => entry.plural.clone().unwrap_or_else(|| entry.id.clone()),
            })
            .collect()
    }

    pub fn set(&mut self, index: usize, form: usize, text: &str) {
        if let Some(slot) = self.texts[index].get_mut(form) {
            text.clone_into(slot);
        }
    }

    pub fn reset(&mut self, index: usize) {
        self.texts[index] = self.sources(index);
    }

    /// Whether the entry's texts differ from the source tree. An empty text is not an edit.
    pub fn edited(&self, index: usize) -> bool {
        let sources = self.sources(index);
        self.texts[index]
            .iter()
            .zip(&sources)
            .any(|(text, source)| !text.is_empty() && text != source)
    }

    pub fn unsaved(&self, index: usize) -> bool {
        self.texts[index] != self.entries[index].texts
    }

    pub fn unsaved_count(&self) -> usize {
        (0..self.entries.len()).filter(|&i| self.unsaved(i)).count()
    }

    pub fn matches_disk(&self) -> bool {
        std::fs::read_to_string(&self.path).is_ok_and(|text| text == self.source)
    }

    pub fn save(&mut self) -> Result<(), String> {
        let edits: Vec<_> = (0..self.entries.len())
            .filter(|&i| self.unsaved(i))
            .map(|i| (self.entries[i].key(), self.texts[i].clone()))
            .collect();
        if edits.is_empty() {
            return Ok(());
        }
        // Another program can write the file meanwhile (a new `just strings`, a manual edit);
        // saving over it would lose that work.
        let on_disk = std::fs::read_to_string(&self.path)
            .map_err(|e| format!("{}: {e}", self.path.display()))?;
        if on_disk != self.source {
            return Err(format!(
                "{} changed on disk after the editor read it. Reload it, then edit again.",
                self.path.display()
            ));
        }
        let written = po::set_texts(&self.source, &edits);
        crate::write::replace_file(&self.path, &written)
            .map_err(|e| format!("{}: {e}", self.path.display()))?;
        let saved = Self::parse(&self.path, written)?;
        if saved.entries.len() != self.entries.len() {
            return Err("the saved file holds another set of entries".to_owned());
        }
        *self = saved;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REVIEW: &str = "#: src/a.rs:2\nmsgid \"Open\"\nmsgstr \"Open\"\n\n\
                          #: src/a.rs:3\nmsgid \"One file\"\nmsgid_plural \"{n} files\"\n\
                          msgstr[0] \"One file\"\nmsgstr[1] \"{n} files\"\n\n\
                          #: src/b.blp:1\nmsgid \"Close\"\nmsgstr \"Shut\"\n";

    fn draft() -> (Draft, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("review.po");
        std::fs::write(&path, REVIEW).unwrap();
        (Draft::load(&path).unwrap(), dir)
    }

    #[test]
    fn loaded_draft_is_clean() {
        let (draft, _dir) = draft();
        assert_eq!(draft.unsaved_count(), 0);
        assert!(!draft.edited(0));
        assert!(draft.edited(2), "a review file can hold an edit already");
    }

    #[test]
    fn set_text_is_unsaved_edit() {
        let (mut draft, _dir) = draft();
        draft.set(0, 0, "Show");
        assert!(draft.unsaved(0) && draft.edited(0));
        draft.set(0, 0, "Open");
        assert!(!draft.unsaved(0) && !draft.edited(0));
    }

    #[test]
    fn empty_text_is_no_edit() {
        let (mut draft, _dir) = draft();
        draft.set(0, 0, "");
        assert!(draft.unsaved(0) && !draft.edited(0));
    }

    #[test]
    fn plural_form_uses_plural_source() {
        let (mut draft, _dir) = draft();
        assert_eq!(draft.sources(1), vec!["One file", "{n} files"]);
        draft.set(1, 1, "{n} items");
        assert!(draft.edited(1));
        draft.set(1, 7, "no such form");
        assert_eq!(draft.texts(1).len(), 2);
    }

    #[test]
    fn reset_returns_to_source_tree() {
        let (mut draft, _dir) = draft();
        draft.reset(2);
        assert_eq!(draft.texts(2), ["Close"]);
        assert!(!draft.edited(2) && draft.unsaved(2));
    }

    #[test]
    fn save_writes_unsaved_and_reloads() {
        let (mut draft, _dir) = draft();
        draft.set(0, 0, "Show");
        draft.set(1, 1, "{n} items");
        draft.save().unwrap();
        assert_eq!(draft.unsaved_count(), 0);
        let again = Draft::load(draft.path()).unwrap();
        assert_eq!(again.texts(0), ["Show"]);
        assert_eq!(again.texts(1), ["One file", "{n} items"]);
        assert_eq!(again.texts(2), ["Shut"]);
    }

    #[test]
    fn save_refuses_changed_file() {
        let (mut draft, _dir) = draft();
        draft.set(0, 0, "Show");
        let mut text = std::fs::read_to_string(draft.path()).unwrap();
        text.push_str("\n# a hand edit\n");
        std::fs::write(draft.path(), &text).unwrap();
        let error = draft.save().unwrap_err();
        assert!(error.contains("changed on disk"), "{error}");
        assert_eq!(std::fs::read_to_string(draft.path()).unwrap(), text);
        assert_eq!(draft.unsaved_count(), 1, "the edit stays in the editor");
    }

    #[test]
    fn save_clean_writes_nothing() {
        let (mut draft, _dir) = draft();
        std::fs::remove_file(draft.path()).unwrap();
        draft.save().unwrap();
        assert!(!draft.path().exists());
    }

    #[test]
    fn missing_file_error_names_it() {
        let error = Draft::load(Path::new("/nonexistent/review.po"))
            .err()
            .unwrap();
        assert!(error.starts_with("/nonexistent/review.po"), "{error}");
    }
}
