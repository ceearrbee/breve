// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Every icon the UI names must ship in the app resource, because a host icon theme can lack an Adwaita
//! icon and show the missing-image icon. A bundled icon that nothing uses fails too.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const ICON_DIR: &str = "src/icons/scalable/actions";

// Icons that GTK ships in its own resource; the app does not bundle them.
const TOOLKIT: [&str; 2] = ["pan-down-symbolic", "pan-end-symbolic"];

const APP_ICON_DIR: &str = "data/icons";

// shared-mime-info recognizes an SVG only if `<svg` starts within these first bytes.
const SVG_SNIFF_BYTES: usize = 256;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn sources(root: &Path, extensions: &[&str]) -> Vec<PathBuf> {
    files(&root.join("src"), extensions)
}

fn files(dir: &Path, extensions: &[&str]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| extensions.contains(&e))
            {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

fn names_in(line: &str) -> Vec<String> {
    let mut names = Vec::new();
    let quoted: Vec<&str> = line.split('"').skip(1).step_by(2).collect();
    for value in &quoted {
        let is_name = value.starts_with(|c: char| c.is_ascii_alphanumeric())
            && value
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.' || c == '_');
        if is_name && value.ends_with("-symbolic") {
            names.push((*value).to_owned());
        }
    }
    if let (Some(value), true) = (quoted.first(), line.trim_start().starts_with("icon-name:")) {
        if !value.ends_with("-symbolic") {
            names.push((*value).to_owned());
        }
    }
    names
}

fn used(root: &Path) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for path in sources(root, &["blp", "rs"]) {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let file = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .display()
            .to_string();
        for (index, line) in text.lines().enumerate() {
            for name in names_in(line) {
                found.push((name, format!("{file}:{}", index + 1)));
            }
        }
    }
    found
}

fn bundled(root: &Path) -> BTreeSet<String> {
    std::fs::read_dir(root.join(ICON_DIR))
        .expect("the icon directory reads")
        .flatten()
        .filter_map(|entry| {
            entry
                .file_name()
                .to_str()
                .and_then(|name| name.strip_suffix(".svg"))
                .map(str::to_owned)
        })
        .collect()
}

fn listed(root: &Path) -> BTreeSet<String> {
    let xml = std::fs::read_to_string(root.join("src/breve.gresource.xml"))
        .expect("the resource file reads");
    xml.lines()
        .filter_map(|line| line.split("icons/scalable/actions/").nth(1))
        .filter_map(|rest| rest.split(".svg").next())
        .map(str::to_owned)
        .collect()
}

fn is_provided(name: &str, bundle: &BTreeSet<String>) -> bool {
    bundle.contains(name)
        || TOOLKIT.contains(&name)
        || name.starts_with("adw-")
        || name.starts_with("io.github.ceearrbee.Breve")
}

#[test]
fn ui_icon_names_bundled() {
    let root = root();
    let bundle = bundled(&root);
    let missing: Vec<String> = used(&root)
        .into_iter()
        .filter(|(name, _)| !is_provided(name, &bundle))
        .map(|(name, place)| format!("{place}: {name}"))
        .collect();
    assert!(
        missing.is_empty(),
        "copy each icon from the Adwaita theme into {ICON_DIR} and list it in \
         src/breve.gresource.xml:\n{}",
        missing.join("\n")
    );
}

#[test]
fn resource_lists_bundled_icons() {
    let root = root();
    let bundle = bundled(&root);
    let list = listed(&root);
    let unlisted: Vec<_> = bundle.difference(&list).collect();
    let absent: Vec<_> = list.difference(&bundle).collect();
    assert!(unlisted.is_empty(), "not in the resource: {unlisted:?}");
    assert!(absent.is_empty(), "listed, but no file: {absent:?}");
}

#[test]
fn every_bundled_icon_is_used() {
    let root = root();
    let names: BTreeSet<String> = used(&root).into_iter().map(|(name, _)| name).collect();
    let unused: Vec<_> = bundled(&root)
        .into_iter()
        .filter(|name| !names.contains(name))
        .collect();
    assert!(unused.is_empty(), "bundled and never named: {unused:?}");
}

// glycin sniffs the image type from content; an unreadable icon stops `appstreamcli compose`.
#[test]
fn svg_element_in_sniffed_bytes() {
    let root = root();
    let late: Vec<String> = [APP_ICON_DIR, ICON_DIR]
        .iter()
        .flat_map(|dir| files(&root.join(dir), &["svg"]))
        .filter(|path| {
            let text = std::fs::read_to_string(path).unwrap_or_default();
            text.find("<svg").is_none_or(|at| at >= SVG_SNIFF_BYTES)
        })
        .map(|path| {
            path.strip_prefix(&root)
                .unwrap_or(&path)
                .display()
                .to_string()
        })
        .collect();
    assert!(
        late.is_empty(),
        "the <svg> tag must start in the first {SVG_SNIFF_BYTES} bytes. Put each \
         comment after it:\n{}",
        late.join("\n")
    );
}

#[test]
fn name_read_from_either_language() {
    assert_eq!(
        names_in(r#"        .icon_name("edit-clear-symbolic")"#),
        ["edit-clear-symbolic"]
    );
    assert_eq!(
        names_in(r#"      icon-name: "io.github.ceearrbee.Breve";"#),
        ["io.github.ceearrbee.Breve"]
    );
    assert!(names_in(r#"    label: _("Not an icon");"#).is_empty());
    assert!(names_in(r#"    let text = "a sentence with -symbolic in it";"#).is_empty());
    assert!(names_in(r#"    assert!(name.ends_with("-symbolic"));"#).is_empty());
}
