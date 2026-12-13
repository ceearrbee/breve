// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Canonical strings registry. Strings in this list are exempt from the prose checks. Edits
//! applied from the string editor become canonical automatically.

use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

#[derive(Debug, Default, Clone)]
pub struct Canonical {
    entries: HashSet<String>,
}

impl Canonical {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, text: &str) {
        let raw = text.to_owned();
        let trimmed = text.trim().to_owned();
        let flat = flat(text);
        let no_mnem = text.replace('_', "");
        let flat_no_mnem = flat.replace('_', "");

        self.entries.insert(raw);
        self.entries.insert(trimmed);
        self.entries.insert(flat);
        self.entries.insert(no_mnem.trim().to_owned());
        self.entries.insert(flat_no_mnem);
    }

    /// Whether `text` is in the registry. A text from an XML file keeps its entities (`&amp;`) and is
    /// also read with them decoded.
    pub fn contains(&self, text: &str) -> bool {
        let decoded = decode_entities(text);
        decoded != text && self.contains_plain(&decoded) || self.contains_plain(text)
    }

    fn contains_plain(&self, text: &str) -> bool {
        if self.entries.contains(text) || self.entries.contains(text.trim()) {
            return true;
        }
        let flat_text = flat(text);
        if self.entries.contains(&flat_text) {
            return true;
        }
        let no_mnem = text.replace('_', "");
        if self.entries.contains(&no_mnem) || self.entries.contains(no_mnem.trim()) {
            return true;
        }
        let flat_no_mnem = flat_text.replace('_', "");
        self.entries.contains(&flat_no_mnem)
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

fn decode_entities(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn parse(content: &str) -> Canonical {
    let mut canonical = Canonical::new();
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let unescaped = if line.starts_with('"') && line.ends_with('"') && line.len() >= 2 {
            unquote(line).unwrap_or_else(|| line[1..line.len() - 1].to_owned())
        } else {
            line.to_owned()
        };
        canonical.insert(&unescaped);
    }
    canonical
}

/// Returns an empty registry if the file doesn't exist.
pub fn load(path: &Path) -> Canonical {
    std::fs::read_to_string(path)
        .map(|content| parse(&content))
        .unwrap_or_default()
}

/// Loads from the default paths (`docs/ste/canonical.txt` or relative). The file is re-read only
/// when its modification time changes, because the string editor asks on every keystroke.
pub fn load_default() -> Canonical {
    use std::sync::Mutex;
    use std::time::SystemTime;
    static CACHE: Mutex<Option<(std::path::PathBuf, SystemTime, Canonical)>> = Mutex::new(None);
    let found = [
        Path::new("docs/ste/canonical.txt"),
        Path::new("../../docs/ste/canonical.txt"),
        Path::new("../../../docs/ste/canonical.txt"),
    ]
    .into_iter()
    .find(|candidate| candidate.is_file());
    let Some(path) = found else {
        return Canonical::default();
    };
    let changed = std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let mut cache = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((held, at, canonical)) = cache.as_ref() {
        if held == path && *at == changed {
            return canonical.clone();
        }
    }
    let canonical = load(path);
    *cache = Some((path.to_owned(), changed, canonical.clone()));
    canonical
}

fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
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
        match chars.next()? {
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            '\\' => out.push('\\'),
            '"' => out.push('"'),
            other => out.push(other),
        }
    }
    Some(out)
}

// REUSE-IgnoreStart
const HEADER: &str = "# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>\n\
# SPDX-License-Identifier: AGPL-3.0-or-later\n\
#\n\
# Strings exempt from ASD-STE100 checks. Edits from the string editor become canonical.\n";
// REUSE-IgnoreEnd

pub fn append(path: &Path, texts: &[String]) -> std::io::Result<Vec<String>> {
    let mut existing = if path.is_file() {
        load(path)
    } else {
        Canonical::new()
    };

    let mut to_add = Vec::new();
    for text in texts {
        let trimmed = text.trim();
        if trimmed.is_empty() || existing.contains(trimmed) {
            continue;
        }
        existing.insert(text);
        to_add.push(text.clone());
    }

    if to_add.is_empty() {
        return Ok(Vec::new());
    }

    let needs_header = !path.exists()
        || std::fs::metadata(path)
            .map(|m| m.len() == 0)
            .unwrap_or(false);

    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    let mut file = OpenOptions::new().create(true).append(true).open(path)?;

    if needs_header {
        file.write_all(HEADER.as_bytes())?;
    }

    for text in &to_add {
        let formatted = if text.contains('\n')
            || text.contains('\r')
            || text.starts_with('"')
            || text.starts_with('#')
            || text.trim() != text
        {
            quote(text)
        } else {
            text.trim().to_owned()
        };
        writeln!(file, "{formatted}")?;
    }

    Ok(to_add)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_lines_skip_comments() {
        let text = "# Comment\n\nFirst string\n\"Second\\nwith newline\"\n";
        let canonical = parse(text);
        assert!(canonical.contains("First string"));
        assert!(canonical.contains("Second\nwith newline"));
        assert!(!canonical.contains("Third"));
    }

    #[test]
    fn xml_entity_matches_character() {
        let canonical = parse("Open & close\n");
        assert!(canonical.contains("Open &amp; close"));
        assert!(!canonical.contains("Open &amp; shut"));
    }

    #[test]
    fn mnemonic_and_whitespace_are_matched() {
        let text = "Look and feel\n_Preferences\n";
        let canonical = parse(text);
        assert!(canonical.contains("Look and feel"));
        assert!(canonical.contains("  Look and feel  "));
        assert!(canonical.contains("_Preferences"));
        assert!(canonical.contains("Preferences"));
    }

    #[test]
    fn append_adds_only_new_entries() {
        let dir = std::env::temp_dir().join(format!("ste-canonical-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("canonical.txt");
        let _ = std::fs::remove_file(&path);

        let added1 = append(
            &path,
            &["First string".to_owned(), "Second string".to_owned()],
        )
        .unwrap();
        assert_eq!(added1.len(), 2);

        let added2 = append(
            &path,
            &["Second string".to_owned(), "Third string".to_owned()],
        )
        .unwrap();
        assert_eq!(added2, vec!["Third string"]);

        let loaded = load(&path);
        assert!(loaded.contains("First string"));
        assert!(loaded.contains("Second string"));
        assert!(loaded.contains("Third string"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
