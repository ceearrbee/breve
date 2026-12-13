// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Reads a gettext PO file: the references, the source text and the edited text of each entry.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    pub file: String,
    pub line: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    pub references: Vec<Reference>,
    pub notes: Vec<String>,
    pub context: Option<String>,
    pub id: String,
    pub plural: Option<String>,
    pub texts: Vec<String>,
}

#[derive(Clone, Copy)]
enum Field {
    Context,
    Id,
    Plural,
    Text(usize),
}

pub fn parse(source: &str) -> Result<Vec<Entry>, String> {
    let mut entries = Vec::new();
    let mut entry = Entry::default();
    let mut field: Option<Field> = None;
    let mut obsolete = false;
    for (index, raw) in source.lines().enumerate() {
        let line = raw.trim();
        let fail = |what: &str| format!("line {}: {what}", index + 1);
        if line.is_empty() {
            finish(&mut entries, &mut entry, &mut obsolete);
            field = None;
            continue;
        }
        if line.starts_with("#~") {
            obsolete = true;
            continue;
        }
        if let Some(list) = line.strip_prefix("#:") {
            entry.references.extend(references(list));
            continue;
        }
        if let Some(note) = line.strip_prefix("#.") {
            entry.notes.push(note.trim().to_owned());
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let (name, rest) = match line.split_once(char::is_whitespace) {
            Some((name, rest)) if !line.starts_with('"') => (name, rest.trim()),
            _ => ("", line),
        };
        let text = unquote(rest).ok_or_else(|| fail("a string has no closing quote"))?;
        field = Some(match name {
            "" => field.ok_or_else(|| fail("a string follows no keyword"))?,
            "msgctxt" => Field::Context,
            "msgid" => Field::Id,
            "msgid_plural" => Field::Plural,
            "msgstr" => Field::Text(0),
            other => Field::Text(plural_index(other).ok_or_else(|| fail("unknown keyword"))?),
        });
        let first = !name.is_empty();
        append(&mut entry, field.expect("set above"), &text, first);
    }
    finish(&mut entries, &mut entry, &mut obsolete);
    Ok(entries)
}

fn finish(entries: &mut Vec<Entry>, entry: &mut Entry, obsolete: &mut bool) {
    let done = std::mem::take(entry);
    let header = done.id.is_empty() && done.plural.is_none();
    if !*obsolete && !header {
        entries.push(done);
    }
    *obsolete = false;
}

fn append(entry: &mut Entry, field: Field, text: &str, first: bool) {
    let slot = match field {
        Field::Context => entry.context.get_or_insert_with(String::new),
        Field::Id => &mut entry.id,
        Field::Plural => entry.plural.get_or_insert_with(String::new),
        Field::Text(index) => {
            if entry.texts.len() <= index {
                entry.texts.resize(index + 1, String::new());
            }
            &mut entry.texts[index]
        }
    };
    if first {
        slot.clear();
    }
    slot.push_str(text);
}

fn plural_index(keyword: &str) -> Option<usize> {
    keyword
        .strip_prefix("msgstr[")?
        .strip_suffix(']')?
        .parse()
        .ok()
}

/// The `file:line` pairs of a `#:` line. A pair without a line number is dropped.
pub fn references(list: &str) -> impl Iterator<Item = Reference> + '_ {
    list.split_whitespace().filter_map(|pair| {
        let pair = pair.trim_matches(['\u{2068}', '\u{2069}']);
        let (file, line) = pair.rsplit_once(':')?;
        Some(Reference {
            file: file.to_owned(),
            line: line.parse().ok()?,
        })
    })
}

/// Whether the reference path `file` stays inside the tree (relative, no `..`). A review file can
/// come from elsewhere, and its `#:` lines name the files a write changes.
pub fn inside_tree(file: &str) -> bool {
    let path = std::path::Path::new(file);
    !file.is_empty()
        && path.components().all(|part| {
            matches!(
                part,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        })
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub context: Option<String>,
    pub id: String,
}

impl Entry {
    pub fn key(&self) -> Key {
        Key {
            context: self.context.clone(),
            id: self.id.clone(),
        }
    }
}

/// `source` with the `msgstr` lines of each entry in `edits` rewritten. Every other line stays
/// as it is, and a key that no entry has changes nothing.
pub fn set_texts(source: &str, edits: &[(Key, Vec<String>)]) -> String {
    let mut out = String::with_capacity(source.len());
    for block in source
        .split_inclusive('\n')
        .collect::<Vec<_>>()
        .split_inclusive(|l| l.trim().is_empty())
    {
        let text: String = block.concat();
        let found = parse(&text).ok().and_then(|entries| {
            let key = entries.first()?.key();
            edits
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, texts)| texts)
        });
        let Some(texts) = found else {
            out.push_str(&text);
            continue;
        };
        let first = block
            .iter()
            .position(|l| l.trim_start().starts_with("msgstr"))
            .unwrap_or(block.len());
        let end = block
            .iter()
            .rposition(|l| !l.trim().is_empty())
            .map_or(block.len(), |i| i + 1);
        out.push_str(&block[..first].concat());
        for (index, value) in texts.iter().enumerate() {
            let keyword = if block[first..end].iter().any(|l| l.contains("msgstr[")) {
                format!("msgstr[{index}]")
            } else {
                "msgstr".to_owned()
            };
            out.push_str(&field(&keyword, value));
        }
        out.push_str(&block[end..].concat());
    }
    out
}

fn field(keyword: &str, value: &str) -> String {
    let lines: Vec<&str> = value.split_inclusive('\n').collect();
    if lines.len() < 2 {
        return format!("{keyword} {}\n", quote(value));
    }
    let mut out = format!("{keyword} \"\"\n");
    for line in lines {
        out.push_str(&quote(line));
        out.push('\n');
    }
    out
}

pub fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn unquote(quoted: &str) -> Option<String> {
    let inner = quoted.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        out.push(match chars.next()? {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            'a' => '\u{7}',
            'b' => '\u{8}',
            'f' => '\u{c}',
            'v' => '\u{b}',
            other => other,
        });
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"msgid ""
msgstr ""
"Project-Id-Version: x\n"

#. / A comment for the translator.
#: src/a.rs:3 src/b.blp:10
#, rust-format
msgid ""
"Hello, "
"{name}."
msgstr "Hi, {name}."

#: src/c.rs:7
msgid "One \"file\""
msgid_plural "{n} files"
msgstr[0] "One \"file\""
msgstr[1] "{n} items"

#: src/d.rs:1
msgctxt "verb"
msgid "Open"
msgstr "Open"

#~ msgid "Gone"
#~ msgstr "Gone"
"#;

    #[test]
    fn header_and_obsolete_entry_dropped() {
        let entries = parse(SAMPLE).unwrap();
        assert_eq!(entries.len(), 3);
        assert!(entries.iter().all(|e| e.id != "Gone" && !e.id.is_empty()));
    }

    #[test]
    fn outside_reference_refused() {
        assert!(inside_tree("src/a.rs"));
        assert!(inside_tree("./src/a.rs"));
        for path in ["../etc/passwd", "src/../../x.rs", "/etc/passwd", ""] {
            assert!(!inside_tree(path), "{path}");
        }
    }

    #[test]
    fn continuation_joins_references_split() {
        let entry = &parse(SAMPLE).unwrap()[0];
        assert_eq!(entry.id, "Hello, {name}.");
        assert_eq!(entry.texts, vec!["Hi, {name}.".to_owned()]);
        let places: Vec<_> = entry
            .references
            .iter()
            .map(|r| (r.file.as_str(), r.line))
            .collect();
        assert_eq!(places, vec![("src/a.rs", 3), ("src/b.blp", 10)]);
    }

    #[test]
    fn plural_entry_keeps_forms_escapes() {
        let entry = &parse(SAMPLE).unwrap()[1];
        assert_eq!(entry.id, "One \"file\"");
        assert_eq!(entry.plural.as_deref(), Some("{n} files"));
        assert_eq!(entry.texts[1], "{n} items");
    }

    #[test]
    fn context_kept() {
        let entry = &parse(SAMPLE).unwrap()[2];
        assert_eq!(entry.context.as_deref(), Some("verb"));
    }

    #[test]
    fn broken_string_names_line() {
        let error = parse("msgid \"open\nmsgstr \"\"\n").unwrap_err();
        assert!(error.starts_with("line 1:"), "{error}");
    }

    #[test]
    fn stray_string_errors() {
        assert!(parse("\"loose\"\n").is_err());
    }

    #[test]
    fn escape_resolves() {
        assert_eq!(unquote(r#""a\nb\\c\"d""#).unwrap(), "a\nb\\c\"d");
        assert_eq!(unquote("\"no end"), None);
    }

    #[test]
    fn entry_notes_kept() {
        let entry = &parse(SAMPLE).unwrap()[0];
        assert_eq!(
            entry.notes,
            vec!["/ A comment for the translator.".to_owned()]
        );
    }

    #[test]
    fn set_texts_touches_only_entry() {
        let key = Key {
            context: None,
            id: "Hello, {name}.".to_owned(),
        };
        let out = set_texts(SAMPLE, &[(key, vec!["Good day, \"{name}\".".to_owned()])]);
        let entries = parse(&out).unwrap();
        assert_eq!(entries[0].texts, vec!["Good day, \"{name}\".".to_owned()]);
        assert_eq!(entries[1..], parse(SAMPLE).unwrap()[1..]);
        assert!(out.contains("#. / A comment for the translator.\n#: src/a.rs:3"));
        assert!(out.contains("#, rust-format\n"));
        assert!(out.contains("#~ msgid \"Gone\""));
    }

    #[test]
    fn set_texts_plural_by_context() {
        let plural = Key {
            context: None,
            id: "One \"file\"".to_owned(),
        };
        let verb = Key {
            context: Some("verb".to_owned()),
            id: "Open".to_owned(),
        };
        let edits = [
            (plural, vec!["A file".to_owned(), "{n} files".to_owned()]),
            (verb, vec!["Show".to_owned()]),
        ];
        let entries = parse(&set_texts(SAMPLE, &edits)).unwrap();
        assert_eq!(entries[1].texts, vec!["A file", "{n} files"]);
        assert_eq!(entries[2].texts, vec!["Show"]);
    }

    #[test]
    fn set_texts_splits_newline() {
        let key = Key {
            context: Some("verb".to_owned()),
            id: "Open".to_owned(),
        };
        let out = set_texts(SAMPLE, &[(key, vec!["One\nTwo".to_owned()])]);
        assert!(out.contains("msgstr \"\"\n\"One\\n\"\n\"Two\"\n"), "{out}");
        assert_eq!(parse(&out).unwrap()[2].texts, vec!["One\nTwo"]);
    }

    #[test]
    fn set_texts_unknown_key_noop() {
        let key = Key {
            context: None,
            id: "Absent".to_owned(),
        };
        assert_eq!(set_texts(SAMPLE, &[(key, vec!["x".to_owned()])]), SAMPLE);
    }

    #[test]
    fn quote_escapes_what_unquote_resolves() {
        let text = "a\\b \"c\"\td";
        assert_eq!(unquote(&quote(text)).unwrap(), text);
    }
}
