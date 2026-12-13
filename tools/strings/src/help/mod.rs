// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Edit the help as Markdown and write it back as Mallard. `just help-export` writes `help/C/` to
//! `help/edit/`; `just help-apply` writes it back and lists new pages in `help/meson.build` and the manual.

mod check;
mod mallard;
mod markdown;
mod model;

use std::collections::BTreeMap;
use std::path::Path;

fn files(dir: &Path, ext: &str) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.extension().and_then(|e| e.to_str()) != Some(ext) {
            continue;
        }
        let id = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_owned();
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        out.insert(id, text);
    }
    Ok(out)
}

pub use check::check_page;

pub fn ids(edit: &Path) -> Result<Vec<String>, String> {
    Ok(files(edit, "md")?.into_keys().collect())
}

fn exported(source: &str) -> Result<String, String> {
    Ok(markdown::write(&mallard::read(source)?))
}

/// The edits in `edit` that `apply` hasn't written yet: a file that differs from its page's
/// export, and a file with no page.
pub fn pending(edit: &Path, help: &Path) -> Result<Vec<String>, String> {
    if !edit.exists() {
        return Ok(Vec::new());
    }
    let pages = files(help, "page")?;
    let mut out = Vec::new();
    for (id, text) in files(edit, "md")? {
        // The export copy is the reference where it exists; a pulled page isn't an edit.
        let base = std::fs::read_to_string(base_path(edit, &id)).ok();
        match base.as_ref().or(pages.get(&id)) {
            Some(source) if exported(source)? == text => {}
            Some(_) => out.push(format!("{id}.md: edited")),
            None => out.push(format!("{id}.md: a new page")),
        }
    }
    Ok(out)
}

// The copy of each page as it was at export; `apply` can tell a page that changed since.
fn base_path(edit: &Path, id: &str) -> std::path::PathBuf {
    edit.join(".base").join(format!("{id}.page"))
}

pub fn export(help: &Path, edit: &Path) -> Result<usize, String> {
    std::fs::create_dir_all(edit.join(".base")).map_err(|e| format!("{}: {e}", edit.display()))?;
    let pages = files(help, "page")?;
    for (id, source) in &pages {
        let text = exported(source).map_err(|e| format!("{id}.page: {e}"))?;
        std::fs::write(edit.join(format!("{id}.md")), text).map_err(|e| e.to_string())?;
        std::fs::write(base_path(edit, id), source).map_err(|e| e.to_string())?;
    }
    Ok(pages.len())
}

/// Writes each file of `edit` back to `help` as Mallard and lists new pages in `meson` and
/// `manual`. Every file is read first; one error writes nothing. Returns what it wrote.
pub fn apply(edit: &Path, help: &Path, meson: &Path, manual: &Path) -> Result<Vec<String>, String> {
    let existing = files(help, "page")?;
    let mut written = Vec::new();
    let mut out: Vec<(String, String)> = Vec::new();
    for (id, text) in files(edit, "md")? {
        let page = markdown::read(&text).map_err(|e| format!("{id}.md: {e}"))?;
        if page.id != id {
            return Err(format!("{id}.md: its id is {}, and must be {id}", page.id));
        }
        let xml = mallard::write(&page);
        let back = mallard::read(&xml).map_err(|e| format!("{id}.md: {e}"))?;
        if back != page {
            return Err(format!("{id}.md: the page doesn't read back the same"));
        }
        // An unedited copy is skipped; an edited one must not revert a page changed since export.
        match (
            std::fs::read_to_string(base_path(edit, &id)),
            existing.get(&id),
        ) {
            (Ok(base), _) if exported(&base).ok().as_deref() == Some(text.as_str()) => continue,
            (Ok(base), Some(page)) if *page == base => {}
            (Ok(_), Some(_)) => {
                return Err(format!(
                    "{id}.page changed after the export. Copy your edits out, export again, and redo them."
                ));
            }
            (Ok(_), None) => return Err(format!("{id}.page was removed after the export")),
            (Err(_), Some(_)) => {
                return Err(format!(
                    "{id}.page has no copy from the export. Export again."
                ));
            }
            (Err(_), None) => {}
        }
        out.push((id, xml));
    }
    for (id, xml) in &out {
        // The same content with different line wrapping is not an edit.
        let old = existing.get(id);
        if old.is_some_and(|old| old == xml || mallard::read(old).ok() == mallard::read(xml).ok()) {
            continue;
        }
        std::fs::write(help.join(format!("{id}.page")), xml).map_err(|e| e.to_string())?;
        if let Some(parent) = base_path(edit, id).parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(base_path(edit, id), xml).map_err(|e| e.to_string())?;
        written.push(if existing.contains_key(id) {
            format!("{id}.page: changed")
        } else {
            format!("{id}.page: new")
        });
    }
    let ids: Vec<&str> = out.iter().map(|(id, _)| id.as_str()).collect();
    register_meson(meson, &ids)?;
    register_manual(manual, &ids)?;
    Ok(written)
}

fn register_meson(meson: &Path, ids: &[&str]) -> Result<(), String> {
    let text = std::fs::read_to_string(meson).map_err(|e| e.to_string())?;
    let close = text
        .find("\n)")
        .ok_or("help/meson.build has no list of pages")?;
    let mut added = String::new();
    for id in ids {
        if !text.contains(&format!("'C/{id}.page'")) {
            added.push_str(&format!("\n  'C/{id}.page',"));
        }
    }
    if added.is_empty() {
        return Ok(());
    }
    let mut out = text.clone();
    out.insert_str(close, &added);
    std::fs::write(meson, out).map_err(|e| e.to_string())
}

fn register_manual(manual: &Path, ids: &[&str]) -> Result<(), String> {
    const END: &str = "// help-pages: end";
    let text = std::fs::read_to_string(manual).map_err(|e| e.to_string())?;
    let end = text
        .find(END)
        .ok_or("src/manual/pages.rs has no \"// help-pages: end\"")?;
    let close = text[..end]
        .rfind("];")
        .ok_or("src/manual/pages.rs has no list end")?;
    let mut added = String::new();
    for id in ids {
        if !text.contains(&format!("help/C/{id}.page\"")) {
            added.push_str(&format!(
                "    (\"{id}\", include_str!(\"../../help/C/{id}.page\")),\n"
            ));
        }
    }
    if added.is_empty() {
        return Ok(());
    }
    let mut out = text.clone();
    out.insert_str(close, &added);
    std::fs::write(manual, out).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn help_dir() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../help/C")
    }

    #[test]
    fn every_page_round_trips() {
        for (id, source) in files(&help_dir(), "page").expect("help/C") {
            let page = mallard::read(&source).unwrap_or_else(|e| panic!("{id}: {e}"));
            let text = markdown::write(&page);
            let back = markdown::read(&text).unwrap_or_else(|e| panic!("{id}.md: {e}\n{text}"));
            assert_eq!(back, page, "{id} changed on the way through Markdown");
            let xml = mallard::write(&page);
            assert_eq!(
                mallard::read(&xml).expect("written XML reads"),
                page,
                "{id}"
            );
        }
    }

    #[test]
    fn markdown_loses_no_element() {
        fn tags(xml: &str) -> std::collections::BTreeMap<String, usize> {
            let document = roxmltree::Document::parse(xml).expect("XML");
            let mut out = std::collections::BTreeMap::new();
            for node in document.descendants().filter(roxmltree::Node::is_element) {
                *out.entry(node.tag_name().name().to_owned()).or_default() += 1;
            }
            out
        }
        for (id, source) in files(&help_dir(), "page").expect("help/C") {
            let page = mallard::read(&source).unwrap_or_else(|e| panic!("{id}: {e}"));
            let back = markdown::read(&markdown::write(&page)).expect("Markdown reads");
            assert_eq!(tags(&mallard::write(&back)), tags(&source), "{id}");
        }
    }

    #[test]
    fn unknown_element_errors() {
        let page = |body: &str| {
            format!(
                "<page xmlns=\"http://projectmallard.org/1.0/\" id=\"x\"><title>T</title>{body}</page>"
            )
        };
        assert!(mallard::read(&page("<table/>")).is_err());
        assert!(mallard::read(&page("<p><sys>x</sys></p>")).is_err());
        assert!(mallard::read(&page("<info><credit/></info>")).is_err());
        assert!(mallard::read(&page("<list><item><p>a</p><list/></item></list>")).is_err());
        assert!(mallard::read(&page("<note><title>T</title><p>a</p></note>")).is_err());
    }

    // An unedited page writes back unchanged; an apply after an export touches only edits.
    #[test]
    fn written_page_is_stable() {
        for (id, source) in files(&help_dir(), "page").expect("help/C") {
            let once = mallard::write(&mallard::read(&source).expect("reads"));
            let twice = mallard::write(&mallard::read(&once).expect("reads"));
            assert_eq!(once, twice, "{id}");
        }
    }

    #[test]
    fn second_title_or_desc_errors() {
        let page = |body: &str| {
            format!(
                "<page xmlns=\"http://projectmallard.org/1.0/\" id=\"x\"><title>T</title>{body}</page>"
            )
        };
        assert!(mallard::read(&page(
            "<terms><item><title>a</title><title>b</title><p>c</p></item></terms>"
        ))
        .is_err());
        assert!(mallard::read(&page(
            "<section id=\"s\"><title>a</title><title>b</title></section>"
        ))
        .is_err());
        assert!(mallard::read(&page("<title>U</title>")).is_err());
        assert!(mallard::read(
            "<page xmlns=\"http://projectmallard.org/1.0/\" id=\"x\"><title/><title>U</title></page>"
        )
        .is_err());
        assert!(mallard::read(&page("<info><desc>a</desc><desc>b</desc></info>")).is_err());
        assert!(mallard::read(&page(
            "<info><title type=\"link\">a</title><title type=\"link\">b</title></info>"
        ))
        .is_err());
    }

    #[test]
    fn quote_in_text_stays() {
        let source = "<page xmlns=\"http://projectmallard.org/1.0/\" type=\"topic\" id=\"x\"><title>T</title><p>Say &quot;hi&quot;.</p></page>";
        let xml = mallard::write(&mallard::read(source).expect("reads"));
        assert!(xml.contains("<p>Say \"hi\".</p>"), "{xml}");
    }

    #[test]
    fn apply_leaves_unedited_page_alone() {
        let dir = std::env::temp_dir().join(format!("breve-help-apply-{}", std::process::id()));
        let (help, edit) = (dir.join("C"), dir.join("edit"));
        std::fs::create_dir_all(&help).expect("help dir");
        let source = "<page xmlns=\"http://projectmallard.org/1.0/\" type=\"topic\" id=\"x\">\n<title>T</title>\n<p>One\n two.</p>\n</page>\n";
        std::fs::write(help.join("x.page"), source).expect("write");
        let meson = dir.join("meson.build");
        std::fs::write(&meson, "help_pages = files(\n  'C/x.page',\n)\n").expect("write");
        let manual = dir.join("pages.rs");
        std::fs::write(
            &manual,
            "const SOURCES: &[(&str, &str)] = &[\n    (\"x\", include_str!(\"../../help/C/x.page\")),\n];\n// help-pages: end\n",
        )
        .expect("write");
        export(&help, &edit).expect("export");
        let written = apply(&edit, &help, &meson, &manual).expect("apply");
        let after = std::fs::read_to_string(help.join("x.page")).expect("read");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(written.is_empty(), "{written:?}");
        assert_eq!(after, source);
    }

    #[test]
    fn apply_refuses_changed_page() {
        let dir = std::env::temp_dir().join(format!("breve-help-stale-{}", std::process::id()));
        let (help, edit) = (dir.join("C"), dir.join("edit"));
        std::fs::create_dir_all(&help).expect("help dir");
        let page = |words: &str| {
            format!("<page xmlns=\"http://projectmallard.org/1.0/\" type=\"topic\" id=\"x\">\n<title>T</title>\n<p>{words}</p>\n</page>\n")
        };
        std::fs::write(help.join("x.page"), page("Old.")).expect("write");
        let meson = dir.join("meson.build");
        std::fs::write(&meson, "help_pages = files(\n  'C/x.page',\n)\n").expect("write");
        let manual = dir.join("pages.rs");
        std::fs::write(
            &manual,
            "const SOURCES: &[(&str, &str)] = &[\n    (\"x\", include_str!(\"../../help/C/x.page\")),\n];\n// help-pages: end\n",
        )
        .expect("write");
        export(&help, &edit).expect("export");
        let md = edit.join("x.md");
        let text = std::fs::read_to_string(&md).expect("read md");
        std::fs::write(&md, text.replace("Old.", "Mine.")).expect("edit md");
        std::fs::write(help.join("x.page"), page("Pulled.")).expect("write");
        let result = apply(&edit, &help, &meson, &manual);
        let after = std::fs::read_to_string(help.join("x.page")).expect("read");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(result.is_err(), "{result:?}");
        assert_eq!(after, page("Pulled."));
    }

    #[test]
    fn apply_skips_unedited_changed_page() {
        let dir = std::env::temp_dir().join(format!("breve-help-pulled-{}", std::process::id()));
        let (help, edit) = (dir.join("C"), dir.join("edit"));
        std::fs::create_dir_all(&help).expect("help dir");
        let page = |words: &str| {
            format!("<page xmlns=\"http://projectmallard.org/1.0/\" type=\"topic\" id=\"x\">\n<title>T</title>\n<p>{words}</p>\n</page>\n")
        };
        std::fs::write(help.join("x.page"), page("Old.")).expect("write");
        let meson = dir.join("meson.build");
        std::fs::write(&meson, "help_pages = files(\n  'C/x.page',\n)\n").expect("write");
        let manual = dir.join("pages.rs");
        std::fs::write(
            &manual,
            "const SOURCES: &[(&str, &str)] = &[\n    (\"x\", include_str!(\"../../help/C/x.page\")),\n];\n// help-pages: end\n",
        )
        .expect("write");
        export(&help, &edit).expect("export");
        std::fs::write(help.join("x.page"), page("Pulled.")).expect("write");
        let result = apply(&edit, &help, &meson, &manual);
        let after = std::fs::read_to_string(help.join("x.page")).expect("read");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(after, page("Pulled."));
    }

    // An edited copy with no export base can't tell whether the page changed; it's refused.
    #[test]
    fn apply_refuses_edit_without_base() {
        let dir = std::env::temp_dir().join(format!("breve-help-nobase-{}", std::process::id()));
        let (help, edit) = (dir.join("C"), dir.join("edit"));
        std::fs::create_dir_all(&help).expect("help dir");
        let source = "<page xmlns=\"http://projectmallard.org/1.0/\" type=\"topic\" id=\"x\">\n<title>T</title>\n<p>Old.</p>\n</page>\n";
        std::fs::write(help.join("x.page"), source).expect("write");
        export(&help, &edit).expect("export");
        std::fs::remove_dir_all(edit.join(".base")).expect("drop base");
        let md = edit.join("x.md");
        let text = std::fs::read_to_string(&md).expect("read md");
        std::fs::write(&md, text.replace("Old.", "Mine.")).expect("edit md");
        let result = apply(
            &edit,
            &help,
            &dir.join("meson.build"),
            &dir.join("pages.rs"),
        );
        let after = std::fs::read_to_string(help.join("x.page")).expect("read");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(result.is_err(), "{result:?}");
        assert_eq!(after, source);
    }

    #[test]
    fn new_page_in_meson_manual() {
        let dir = std::env::temp_dir().join(format!("breve-help-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let meson = dir.join("meson.build");
        std::fs::write(&meson, "help_pages = files(\n  'C/index.page',\n)\n").expect("write");
        let manual = dir.join("pages.rs");
        std::fs::write(
            &manual,
            "const SOURCES: &[(&str, &str)] = &[\n    (\"index\", include_str!(\"../../help/C/index.page\")),\n];\n// help-pages: end\n",
        )
        .expect("write");
        register_meson(&meson, &["index", "new-page"]).expect("meson");
        register_manual(&manual, &["index", "new-page"]).expect("manual");
        let meson = std::fs::read_to_string(meson).expect("read");
        let manual = std::fs::read_to_string(manual).expect("read");
        assert_eq!(meson.matches("'C/index.page'").count(), 1);
        assert!(meson.contains("'C/new-page.page',\n)"));
        assert!(
            manual.contains("(\"new-page\", include_str!(\"../../help/C/new-page.page\")),\n];")
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
