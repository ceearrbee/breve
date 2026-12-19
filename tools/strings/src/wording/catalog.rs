// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Writes and checks the catalog of one wording set against the template `po/breve.pot`.

use std::collections::{BTreeSet, HashMap, HashSet};

use super::{rewrite, Set, KEEP};
use crate::po::{self, Entry, Key};

/// The catalog of `set`: each template entry that holds a mapped word. A text already in
/// `existing` wins, since it was reviewed; an entry the template dropped goes.
pub fn generate(template: &str, existing: Option<&str>, set: &Set) -> Result<String, String> {
    let reviewed: HashMap<Key, Vec<String>> = match existing {
        Some(source) => po::parse(source)?
            .into_iter()
            .map(|entry| (entry.key(), entry.texts))
            .collect(),
        None => HashMap::new(),
    };
    let mut out = header(set);
    for entry in po::parse(template)? {
        let Some(drafted) = drafted_texts(&entry, set) else {
            continue;
        };
        let texts = reviewed.get(&entry.key()).cloned().unwrap_or(drafted);
        write_entry(&mut out, &entry, &texts);
    }
    Ok(out)
}

fn drafted_texts(entry: &Entry, set: &Set) -> Option<Vec<String>> {
    let mut texts = vec![rewrite(&entry.id, set)];
    if let Some(plural) = &entry.plural {
        texts.push(rewrite(plural, set));
    }
    let changed = texts[0] != entry.id || entry.plural.as_ref().is_some_and(|p| &texts[1] != p);
    changed.then_some(texts)
}

// REUSE-IgnoreStart: the catalog's own tags, which REUSE would read as this file's.
fn header(set: &Set) -> String {
    format!(
        "# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>\n\
         # SPDX-License-Identifier: AGPL-3.0-or-later\n\
         #\n\
         # The {} wording set. `just wording` updates it from po/breve.pot; edit the texts here.\n\
         msgid \"\"\n\
         msgstr \"\"\n\
         \"Project-Id-Version: breve\\n\"\n\
         \"Language: en\\n\"\n\
         \"MIME-Version: 1.0\\n\"\n\
         \"Content-Type: text/plain; charset=UTF-8\\n\"\n\
         \"Content-Transfer-Encoding: 8bit\\n\"\n\
         \"Plural-Forms: nplurals=2; plural=(n != 1);\\n\"\n",
        set.name
    )
}
// REUSE-IgnoreEnd

fn write_entry(out: &mut String, entry: &Entry, texts: &[String]) {
    out.push('\n');
    if let Some(context) = &entry.context {
        out.push_str(&format!("msgctxt {}\n", po::quote(context)));
    }
    out.push_str(&format!("msgid {}\n", po::quote(&entry.id)));
    match &entry.plural {
        Some(plural) => {
            out.push_str(&format!("msgid_plural {}\n", po::quote(plural)));
            for (index, text) in texts.iter().enumerate() {
                out.push_str(&format!("msgstr[{index}] {}\n", po::quote(text)));
            }
        }
        None => out.push_str(&format!("msgstr {}\n", po::quote(&texts[0]))),
    }
}

/// Every fault of `catalog`: an entry the template lacks, a template entry with a mapped word
/// that the catalog lacks, a changed placeholder, and a Matrix word left in a text.
pub fn check(template: &str, catalog: &str, set: &Set) -> Result<Vec<String>, String> {
    let template = po::parse(template)?;
    let catalog = po::parse(catalog)?;
    let known: HashMap<Key, &Entry> = template.iter().map(|e| (e.key(), e)).collect();
    let mut faults = Vec::new();
    let mut present = HashSet::new();
    for entry in &catalog {
        present.insert(entry.key());
        let Some(source) = known.get(&entry.key()) else {
            faults.push(format!("not in the template: {:?}", entry.id));
            continue;
        };
        faults.extend(text_faults(source, entry, set));
    }
    for entry in &template {
        if !present.contains(&entry.key()) && drafted_texts(entry, set).is_some() {
            faults.push(format!("missing: {:?}", entry.id));
        }
    }
    Ok(faults)
}

fn text_faults(source: &Entry, entry: &Entry, set: &Set) -> Vec<String> {
    let mut faults = Vec::new();
    let sources = [Some(&source.id), source.plural.as_ref()];
    for (index, text) in entry.texts.iter().enumerate() {
        let original = sources.get(index).copied().flatten().unwrap_or(&source.id);
        if placeholders(text) != placeholders(original) {
            faults.push(format!("placeholders differ: {text:?}"));
        }
        if !KEEP.contains(&source.id.as_str()) && holds_matrix_word(text, set) {
            faults.push(format!("Matrix word left: {text:?}"));
        }
    }
    if entry.texts.iter().all(String::is_empty) {
        faults.push(format!("no text: {:?}", entry.id));
    }
    faults
}

fn placeholders(text: &str) -> BTreeSet<&str> {
    let mut found = BTreeSet::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else {
            break;
        };
        found.insert(&rest[open..open + close + 1]);
        rest = &rest[open + close + 1..];
    }
    found
}

// Whether `text` still holds a source word once the set's own words are taken out; the
// "room" inside "chat room" or "chat-room" doesn't count.
fn holds_matrix_word(text: &str, set: &Set) -> bool {
    let mut stripped = text.to_lowercase();
    for &(_, to) in set.words {
        let to = to.to_lowercase();
        stripped = stripped
            .replace(&to, " ")
            .replace(&to.replace(' ', "-"), " ");
    }
    rewrite(&stripped, set) != stripped
}

#[cfg(test)]
mod tests {
    use super::super::set;
    use super::*;

    const TEMPLATE: &str = "msgid \"\"\nmsgstr \"\"\n\n\
        #: src/a.rs:1\nmsgid \"Leave the room\"\nmsgstr \"\"\n\n\
        msgid \"Quit\"\nmsgstr \"\"\n\n\
        msgid \"{n} room\"\nmsgid_plural \"{n} rooms\"\nmsgstr[0] \"\"\nmsgstr[1] \"\"\n\n\
        msgctxt \"menu\"\nmsgid \"Space\"\nmsgstr \"\"\n";

    fn discord() -> &'static Set {
        set("discord").unwrap()
    }

    #[test]
    fn generate_drafts_mapped_entries_only() {
        let out = generate(TEMPLATE, None, discord()).unwrap();
        assert!(out.contains("msgid \"Leave the room\"\nmsgstr \"Leave the channel\""));
        assert!(out.contains("msgstr[1] \"{n} channels\""));
        assert!(out.contains("msgctxt \"menu\"\nmsgid \"Space\"\nmsgstr \"Server\""));
        assert!(!out.contains("Quit"));
        assert!(check(TEMPLATE, &out, discord()).unwrap().is_empty());
    }

    #[test]
    fn reviewed_text_survives_update() {
        let first = generate(TEMPLATE, None, discord()).unwrap();
        let edited = first.replace("Leave the channel", "Leave this channel");
        let again = generate(TEMPLATE, Some(&edited), discord()).unwrap();
        assert!(again.contains("Leave this channel"));
    }

    #[test]
    fn check_reports_stale_missing_left() {
        let catalog = "msgid \"Gone\"\nmsgstr \"x\"\n\n\
            msgid \"Leave the room\"\nmsgstr \"Leave the room\"\n";
        let faults = check(TEMPLATE, catalog, discord()).unwrap();
        assert!(faults.iter().any(|f| f.starts_with("not in the template")));
        assert!(faults.iter().any(|f| f.starts_with("Matrix word left")));
        assert!(faults.iter().any(|f| f.contains("{n} room")));
    }

    #[test]
    fn check_reports_changed_placeholder() {
        let catalog = generate(TEMPLATE, None, discord())
            .unwrap()
            .replace("{n} channels", "{count} channels");
        let faults = check(TEMPLATE, &catalog, discord()).unwrap();
        assert!(faults.iter().any(|f| f.starts_with("placeholders differ")));
    }

    #[test]
    fn set_word_with_source_ok() {
        let classic = set("classic").unwrap();
        assert!(!holds_matrix_word("Join a chat room", classic));
        assert!(holds_matrix_word("Join a room", classic));
        // The draft of "Per-Room" is "Per-Chat-Room".
        assert!(!holds_matrix_word("Edit Per-Chat-Room Profile…", classic));
    }
}
