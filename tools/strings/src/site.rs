// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The web site's strings in a review: which entries they are, and the edits that a local server
//! (`just site-live`) overlays on the pages while the editor holds them.

use std::path::Path;

use crate::draft::Draft;
use crate::po::Entry;

/// The context of each phrase of a page, from `po/its/breve-site.its`.
pub const CONTEXT: &str = "web site";

pub const LIVE: &str = "_site/.live-edits.json";

pub fn is_site(entry: &Entry) -> bool {
    entry.context.as_deref() == Some(CONTEXT)
        || entry.references.iter().any(|r| r.file.starts_with("site/"))
}

/// Each phrase of the web site with a text in the editor that differs from the page, saved or not.
pub fn live_edits(draft: &Draft) -> Vec<(String, String)> {
    (0..draft.entries.len())
        .filter(|&index| is_site(&draft.entries[index]))
        .filter_map(|index| {
            let to = draft.texts(index).first()?;
            let from = &draft.entries[index].id;
            (!to.is_empty() && to != from).then(|| (from.clone(), to.clone()))
        })
        .collect()
}

/// The edits as a JSON list of `[from, to]` pairs, for a server with no PO parser.
pub fn live_json(edits: &[(String, String)]) -> String {
    let pairs: Vec<String> = edits
        .iter()
        .map(|(from, to)| format!("[{},{}]", quote(from), quote(to)))
        .collect();
    format!("[{}]\n", pairs.join(",\n"))
}

/// Writes the live edits of `draft` under `root`. A tree with no site gets no file.
pub fn write_live(root: &Path, draft: &Draft) -> std::io::Result<()> {
    if !root.join("site").is_dir() {
        return Ok(());
    }
    let path = root.join(LIVE);
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(path, live_json(&live_edits(draft)))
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
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::po::Reference;

    fn entry(context: Option<&str>, file: &str) -> Entry {
        Entry {
            id: "Help".to_owned(),
            context: context.map(ToOwned::to_owned),
            references: vec![Reference {
                file: file.to_owned(),
                line: 1,
            }],
            ..Entry::default()
        }
    }

    #[test]
    fn phrase_matches_context_or_page() {
        assert!(is_site(&entry(Some(CONTEXT), "x/y.html")));
        assert!(is_site(&entry(None, "site/index.html")));
        assert!(!is_site(&entry(None, "src/window.blp")));
        assert!(!is_site(&entry(Some("menu"), "src/window.blp")));
    }

    #[test]
    fn live_file_escapes_specials() {
        let edits = vec![
            ("Say \"hi\"".to_owned(), "a\\b\nc\t\u{1}".to_owned()),
            ("Plain".to_owned(), "Text".to_owned()),
        ];
        assert_eq!(
            live_json(&edits),
            "[[\"Say \\\"hi\\\"\",\"a\\\\b\\nc\\t\\u0001\"],\n[\"Plain\",\"Text\"]]\n"
        );
        assert_eq!(live_json(&[]), "[]\n");
    }

    #[test]
    fn only_edited_phrase_goes_live() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("review.po");
        std::fs::write(
            &path,
            "msgid \"\"\nmsgstr \"\"\n\n\
             #: site/index.html:3\nmsgctxt \"web site\"\nmsgid \"Get Breve\"\nmsgstr \"Get Breve\"\n\n\
             #: site/index.html:4\nmsgctxt \"web site\"\nmsgid \"Help\"\nmsgstr \"Help\"\n\n\
             #: src/window.blp:9\nmsgid \"Help\"\nmsgstr \"Help\"\n",
        )
        .unwrap();
        let mut draft = Draft::load(&path).unwrap();
        let site = (0..draft.entries.len())
            .find(|&i| draft.entries[i].id == "Get Breve")
            .unwrap();
        let app = (0..draft.entries.len())
            .find(|&i| draft.entries[i].id == "Help" && draft.entries[i].context.is_none())
            .unwrap();
        draft.set(site, 0, "Download Breve");
        draft.set(app, 0, "Manual");
        assert_eq!(
            live_edits(&draft),
            [("Get Breve".to_owned(), "Download Breve".to_owned())]
        );
        draft.set(site, 0, "");
        assert!(live_edits(&draft).is_empty(), "an empty text is no edit");
    }

    #[test]
    fn no_site_no_live_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("review.po");
        std::fs::write(&path, "msgid \"\"\nmsgstr \"\"\n").unwrap();
        let draft = Draft::load(&path).unwrap();
        write_live(dir.path(), &draft).unwrap();
        assert!(!dir.path().join(LIVE).exists());
        std::fs::create_dir(dir.path().join("site")).unwrap();
        write_live(dir.path(), &draft).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join(LIVE)).unwrap(),
            "[]\n"
        );
    }
}
