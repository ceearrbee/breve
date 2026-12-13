// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! An icon-only control must carry a name a screen reader can read.
//! A tooltip doesn't count, because Orca speaks it as a description and not as a name.

use std::path::{Path, PathBuf};

const CONTROLS: [&str; 4] = ["Button", "ToggleButton", "MenuButton", "SplitButton"];

#[derive(Debug)]
struct Unnamed {
    file: String,
    line: usize,
    control: String,
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn blueprints(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![root.join("src")];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "blp") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

// Brace-matched body of the block at `open`; nested blocks stay with their control.
fn block_at(text: &str, open: usize) -> &str {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    for (offset, byte) in bytes[open..].iter().enumerate() {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return &text[open..=open + offset];
                }
            }
            _ => {}
        }
    }
    &text[open..]
}

// Whether `name` is a whole token at `at`; a leading dot is fine, a letter before it isn't.
fn is_whole_token(text: &str, at: usize, name: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    let before = text[..at].chars().next_back();
    let after = text[at + name.len()..].chars().next();
    !before.is_some_and(part) && !after.is_some_and(part)
}

// The block minus its `popover:` sub-blocks, whose words name menu items, not the button.
fn without_popovers(block: &str) -> String {
    let mut kept = String::with_capacity(block.len());
    let mut rest = block;
    while let Some(at) = rest.find("popover") {
        let Some(open) = rest[at..].find('{').map(|o| at + o) else {
            break;
        };
        // Only a `popover:` property counts: colon after the word, no `;` before the brace.
        let property = rest[at + "popover".len()..].trim_start().starts_with(':');
        if !property || rest[at..open].contains(';') {
            kept.push_str(&rest[..=at]);
            rest = &rest[at + 1..];
            continue;
        }
        kept.push_str(&rest[..at]);
        let inner = block_at(rest, open);
        rest = &rest[open + inner.len()..];
    }
    kept.push_str(rest);
    kept
}

// Controls with an icon and no `accessibility` label or visible `label`, own or in their content.
fn unnamed_controls(file: &str, text: &str) -> Vec<Unnamed> {
    let mut found = Vec::new();
    for control in CONTROLS {
        let mut from = 0usize;
        while let Some(offset) = text[from..].find(control) {
            let at = from + offset;
            from = at + control.len();
            if !is_whole_token(text, at, control) {
                continue;
            }
            let Some(open) = text[at..].find('{').map(|o| at + o) else {
                continue;
            };
            // Only the id sits between the type and its brace; anything else is another item.
            if text[at..open].contains(';') || text[at..open].contains('\n') {
                continue;
            }
            let block = without_popovers(block_at(text, open));
            if !block.contains("icon-name:") {
                continue;
            }
            if block.contains("label:") {
                continue;
            }
            found.push(Unnamed {
                file: file.to_owned(),
                line: text[..at].lines().count(),
                control: control.to_owned(),
            });
        }
    }
    found
}

#[test]
fn icon_only_controls_named() {
    let root = root();
    let mut unnamed = Vec::new();
    let mut scanned = 0;
    for path in blueprints(&root) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        scanned += 1;
        let file = path
            .strip_prefix(&root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        unnamed.extend(unnamed_controls(&file, &text));
    }
    assert!(
        scanned >= 20,
        "the scan read only {scanned} blueprint files"
    );
    let report: Vec<String> = unnamed
        .iter()
        .map(|u| format!("{}:{} {}", u.file, u.line, u.control))
        .collect();
    assert!(
        report.is_empty(),
        "these controls show a picture and carry no name a screen reader can \
         read. Give each an `accessibility {{ label: _(\"…\"); }}` or a \
         visible label. A tooltip is not a name:\n  {}",
        report.join("\n  ")
    );
}

#[test]
fn scan_reports_unnamed_control() {
    let bare = r#"Button close_button { icon-name: "window-close-symbolic"; }"#;
    assert_eq!(unnamed_controls("t.blp", bare).len(), 1);

    let tip = r#"Button b { icon-name: "x"; tooltip-text: _("Close"); }"#;
    assert_eq!(unnamed_controls("t.blp", tip).len(), 1);

    for named in [
        r#"Button b { icon-name: "x"; accessibility { label: _("Close"); } }"#,
        r#"Button b { icon-name: "x"; label: _("Close"); }"#,
    ] {
        assert!(
            unnamed_controls("t.blp", named).is_empty(),
            "a named control was reported: {named}"
        );
    }

    assert!(unnamed_controls("t.blp", r#"Button b { label: _("Send"); }"#).is_empty());
    let menu = r#"MenuButton m { icon-name: "view-more-symbolic"; }"#;
    assert_eq!(unnamed_controls("t.blp", menu).len(), 1);

    let namespaced = r#"Gtk.MenuButton attach { icon-name: "mail-attachment-symbolic"; }"#;
    assert_eq!(unnamed_controls("t.blp", namespaced).len(), 1);
    let named = r#"Gtk.Button b { icon-name: "x"; accessibility { label: _("Go"); } }"#;
    assert!(unnamed_controls("t.blp", named).is_empty());

    let menu_words = r#"Gtk.MenuButton m {
        icon-name: "x";
        popover: Gtk.Popover { Gtk.Box { Gtk.Button { label: _("Send a file"); } } };
    }"#;
    assert_eq!(unnamed_controls("t.blp", menu_words).len(), 1);

    // A `popover` word in a comment must not cut off the label that follows.
    let comment = r#"Gtk.MenuButton m {
        icon-name: "x";
        // It builds its popover menu later
        accessibility { label: _("Menu"); }
    }"#;
    assert!(unnamed_controls("t.blp", comment).is_empty());

    let content =
        r#"Gtk.Button b { icon-name: "x"; child: Adw.ButtonContent { label: _("Go"); }; }"#;
    assert!(unnamed_controls("t.blp", content).is_empty());
}

// `text` up to the first `#[cfg(test)]` module; a test-only non-module item doesn't end it.
fn production(text: &str) -> &str {
    for (at, _) in text.match_indices("#[cfg(test)]") {
        let mut rest = text[at + "#[cfg(test)]".len()..].trim_start();
        while rest.starts_with("#[") {
            rest = rest
                .split_once(']')
                .map_or("", |(_, after)| after)
                .trim_start();
        }
        if ["mod ", "pub mod ", "pub(crate) mod "]
            .iter()
            .any(|start| rest.starts_with(start))
        {
            return &text[..at];
        }
    }
    text
}

// `before` is the text up to the `fn`. True if the attributes directly above it mark a
// test-only item (`#[test]` or `#[cfg(test)]`), with only other attributes and `fn` modifiers
// between.
fn marked_for_tests(before: &str) -> bool {
    let (above, own) = before.rsplit_once('\n').unwrap_or(("", before));
    let own = own.trim();
    let lines = above.lines().rev();
    if !own.split_whitespace().all(|word| {
        matches!(
            word,
            "pub" | "pub(crate)" | "pub(super)" | "async" | "const" | "unsafe"
        )
    }) {
        return false;
    }
    for line in lines {
        let line = line.trim();
        if line == "#[test]" || line == "#[cfg(test)]" {
            return true;
        }
        if !line.starts_with("#[") && !line.starts_with("///") {
            return false;
        }
    }
    false
}

// Functions, split at each `fn`, that build a tooltip-only icon button with no name. Skips tests.
fn unnamed_rust_controls(file: &str, text: &str) -> Vec<String> {
    let text = production(text);
    let starts: Vec<usize> = text.match_indices("fn ").map(|(at, _)| at).collect();
    let mut found = Vec::new();
    for (index, &start) in starts.iter().enumerate() {
        let end = starts.get(index + 1).copied().unwrap_or(text.len());
        let span = &text[start + "fn ".len()..end];
        if marked_for_tests(&text[..start]) {
            continue;
        }
        let builds = span.contains("Button") && span.contains("icon_name");
        let tooltip = span.contains("tooltip_text(");
        let named = span.contains("Property::Label")
            || span.contains(".label(")
            || span.contains("name_control(");
        if builds && tooltip && !named {
            let name = span.split(['(', '<']).next().unwrap_or("").trim();
            found.push(format!("{file} fn {name}"));
        }
    }
    found
}

fn rust_sources(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![root.join("src")];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

// Rust-built icon buttons need a name too; `support::widgets::name_control` sets name and tooltip.
#[test]
fn rust_icon_buttons_named() {
    let root = root();
    let mut unnamed = Vec::new();
    let mut scanned = 0;
    for path in rust_sources(&root) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        scanned += 1;
        let file = path
            .strip_prefix(&root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        unnamed.extend(unnamed_rust_controls(&file, &text));
    }
    assert!(scanned >= 200, "the scan read only {scanned} Rust files");
    assert!(
        unnamed.is_empty(),
        "these functions build an icon button with a tooltip and no name. Use \
         `support::widgets::name_control`:\n  {}",
        unnamed.join("\n  ")
    );
}

#[test]
fn rust_scan_reports_tooltip_only() {
    let bare =
        r#"fn f() { let b = gtk::Button::from_icon_name("x"); b.set_tooltip_text(Some("Go")); }"#;
    assert_eq!(unnamed_rust_controls("t.rs", bare), ["t.rs fn f"]);
    let named = r#"fn f() { let b = gtk::Button::from_icon_name("x"); name_control(&b, "Go"); }"#;
    assert!(unnamed_rust_controls("t.rs", named).is_empty());
    let test_only = format!("#[cfg(test)]\nmod tests {{ {bare} }}");
    assert!(unnamed_rust_controls("t.rs", &test_only).is_empty());
}

#[test]
fn rust_scan_skips_test_items() {
    let bare =
        r#"fn f() { let b = gtk::Button::from_icon_name("x"); b.set_tooltip_text(Some("Go")); }"#;
    assert_eq!(
        unnamed_rust_controls("t.rs", &format!("#[cfg(test)]\nuse x::y;\n{bare}")),
        ["t.rs fn f"]
    );
    assert!(
        unnamed_rust_controls("t.rs", &format!("#[cfg(test)]\n{bare}")).is_empty(),
        "a test-only fn is no production control"
    );
}
