//! Control case per the GNOME HIG: button labels use header capitalization, tooltips sentence
//! capitalization. The tests read every blueprint and Rust file that builds either.

use std::path::{Path, PathBuf};

use super::faults;

// Words that keep a capital in the middle of a sentence.
const PROPER: [&str; 21] = [
    "Breve",
    "Matrix",
    "Markdown",
    "Element",
    "Home",
    "Ctrl",
    "Shift",
    "Alt",
    "Enter",
    "Escape",
    "Tab",
    "Space",
    "Wikipedia",
    "DuckDuckGo",
    "Bing",
    "Openverse",
    "Wikimedia",
    "Commons",
    "YouTube",
    "Vimeo",
    "Selawik",
];

// Blueprint blocks whose `label` is a button's text.
const BUTTONS: [&str; 5] = [
    "Gtk.Button",
    "Gtk.ToggleButton",
    "Gtk.MenuButton",
    "Adw.SplitButton",
    "Adw.ButtonContent",
];

// Rust constructors whose label is a button's text.
const RUST_BUTTONS: [&str; 5] = [
    "gtk::Button::",
    "gtk::ToggleButton::",
    "gtk::MenuButton::",
    "adw::SplitButton::",
    "adw::ButtonContent::",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Button,
    Tooltip,
}

// The translation call, split so the `po/POTFILES.in` scan doesn't take this file
// for one that holds strings.
const CALL: &str = concat!("get", "text(\"");

#[derive(Debug)]
struct Found {
    place: String,
    kind: Kind,
    text: String,
}

// The words of `text` that break sentence capitalization. A proper noun, an
// acronym and the first word of a sentence keep their capital.
fn sentence_faults(text: &str) -> Vec<String> {
    let text = text.replace('_', "");
    let mut after_stop = true;
    let mut out = Vec::new();
    for word in text.split_whitespace() {
        let core = word.trim_matches(|c: char| !c.is_alphanumeric());
        let capital = core.chars().next().is_some_and(char::is_uppercase);
        let acronym = core.chars().filter(|c| c.is_uppercase()).count() > 1;
        let numbered = core.chars().any(|c| c.is_ascii_digit());
        if capital && !after_stop && !acronym && !numbered && !PROPER.contains(&core) {
            out.push(core.to_owned());
        }
        after_stop = word.ends_with(['.', '?', '!', ':']);
    }
    out
}

fn src() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn files(dir: &Path, ext: &str) -> Vec<PathBuf> {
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
            } else if path.extension().is_some_and(|e| e == ext) {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

// `line` with string literal contents removed. A brace in a label doesn't
// count as a block.
fn without_strings(line: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    let mut escaped = false;
    for c in line.chars() {
        if inside {
            match (escaped, c) {
                (false, '\\') => escaped = true,
                (false, '"') => inside = false,
                _ => escaped = false,
            }
        } else if c == '"' {
            inside = true;
        } else {
            out.push(c);
        }
    }
    out
}

// The text of `_("…")` after `prefix` at the start of `line`.
fn translated(line: &str, prefix: &str) -> Option<String> {
    let rest = line.trim().strip_prefix(prefix)?.strip_prefix("_(\"")?;
    Some(rest.split("\")").next().unwrap_or_default().to_owned())
}

fn block_type(line: &str) -> String {
    let code = without_strings(line);
    let head = code.split('{').next().unwrap_or_default();
    head.split(|c: char| !(c.is_alphanumeric() || c == '.'))
        .find(|token| token.starts_with("Gtk.") || token.starts_with("Adw."))
        .unwrap_or_default()
        .to_owned()
}

fn blueprint_strings(name: &str, text: &str) -> Vec<Found> {
    let mut stack: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let code = without_strings(line);
        let opens = code.matches('{').count();
        for n in 0..opens {
            stack.push(if n == 0 {
                block_type(line)
            } else {
                String::new()
            });
        }
        let place = format!("{name}:{}", index + 1);
        let in_button = stack
            .last()
            .is_some_and(|top| BUTTONS.contains(&top.as_str()));
        if let Some(text) = translated(line, "label: ").filter(|_| in_button) {
            out.push(Found {
                place: place.clone(),
                kind: Kind::Button,
                text,
            });
        }
        if let Some(text) = translated(line, "tooltip-text: ") {
            out.push(Found {
                place,
                kind: Kind::Tooltip,
                text,
            });
        }
        for _ in 0..code.matches('}').count() {
            stack.pop();
        }
    }
    out
}

// The literal of the first [`CALL`] in `text`, if only a borrow, `Some(` or a path
// stands before it.
fn leading_call(text: &str) -> Option<String> {
    let at = text.find(CALL)?;
    let before = &text[..at];
    let plain = before
        .chars()
        .all(|c| c.is_whitespace() || matches!(c, '&' | '(' | ':') || c.is_alphanumeric());
    if !plain || before.contains(')') {
        return None;
    }
    let rest = &text[at + CALL.len()..];
    Some(rest.split('"').next().unwrap_or_default().to_owned())
}

fn rust_strings(name: &str, text: &str) -> Vec<Found> {
    let line_of = |at: usize| text[..at].matches('\n').count() + 1;
    let mut out = Vec::new();
    for (at, _) in text.match_indices("tooltip_text(") {
        let rest = &text[at + "tooltip_text(".len()..];
        if let Some(found) = leading_call(&rest[..rest.len().min(80)]) {
            let place = format!("{name}:{}", line_of(at));
            out.push(Found {
                place,
                kind: Kind::Tooltip,
                text: found,
            });
        }
    }
    for kind in RUST_BUTTONS {
        for (at, _) in text.match_indices(kind) {
            let rest = &text[at + kind.len()..];
            let label = if let Some(args) = rest.strip_prefix("with_label(") {
                leading_call(&args[..args.len().min(80)])
            } else if rest.starts_with("builder()") {
                let chain = rest.split(".build()").next().unwrap_or_default();
                chain
                    .find(".label(")
                    .and_then(|i| leading_call(&chain[i + ".label(".len()..]))
            } else {
                None
            };
            if let Some(text) = label {
                let place = format!("{name}:{}", line_of(at));
                out.push(Found {
                    place,
                    kind: Kind::Button,
                    text,
                });
            }
        }
    }
    out
}

fn every_control_string() -> Vec<Found> {
    let root = src();
    let mut out = Vec::new();
    for (ext, scan) in [
        ("blp", blueprint_strings as fn(&str, &str) -> Vec<Found>),
        ("rs", rust_strings),
    ] {
        for path in files(&root, ext) {
            let name = path
                .strip_prefix(&root)
                .unwrap_or(&path)
                .display()
                .to_string();
            let text = std::fs::read_to_string(&path).expect("a source file");
            out.extend(scan(&name, &text));
        }
    }
    out
}

#[test]
fn tooltip_capital_sentence_or_name() {
    assert!(sentence_faults("Show the buddy list").is_empty());
    assert!(sentence_faults("Open in Breve. Then wait").is_empty());
    assert!(sentence_faults("Copy the user ID").is_empty());
    assert!(sentence_faults("Send (Ctrl+Enter)").is_empty());
    assert_eq!(sentence_faults("Show Buddy List"), ["Buddy", "List"]);
}

#[test]
fn scan_finds_buttons_and_tooltips() {
    let blueprint = "Gtk.Button {\n  label: _(\"Try again\");\n  tooltip-text: _(\"Try Again\");\n}\nGtk.Label {\n  label: _(\"not a button\");\n}\n";
    let found = blueprint_strings("x.blp", blueprint);
    let kinds: Vec<_> = found.iter().map(|f| (f.kind, f.text.as_str())).collect();
    assert_eq!(
        kinds,
        [(Kind::Button, "Try again"), (Kind::Tooltip, "Try Again")]
    );

    let rust = "let b = gtk::Button::with_label(&T\"Add answer\"));\nlet c = gtk::CheckButton::builder().label(T\"Keep it\")).build();\nb.set_tooltip_text(Some(&T\"Add An Answer\")));\n"
        .replace("T\"", &format!("gettextrs::{CALL}"));
    let found = rust_strings("x.rs", &rust);
    let kinds: Vec<_> = found.iter().map(|f| (f.kind, f.text.as_str())).collect();
    assert_eq!(
        kinds,
        [
            (Kind::Tooltip, "Add An Answer"),
            (Kind::Button, "Add answer")
        ]
    );
}

#[test]
fn controls_follow_case_rules() {
    let found = every_control_string();
    let buttons = found.iter().filter(|f| f.kind == Kind::Button).count();
    let tooltips = found.len() - buttons;
    assert!(
        buttons > 80 && tooltips > 80,
        "scan finds controls: {buttons} {tooltips}"
    );
    let broken: Vec<String> = found
        .iter()
        .filter_map(|f| {
            let faults = match f.kind {
                Kind::Button => faults(&f.text),
                Kind::Tooltip => sentence_faults(&f.text),
            };
            (!faults.is_empty())
                .then(|| format!("{} {:?} {:?}: {faults:?}", f.place, f.kind, f.text))
        })
        .collect();
    assert!(
        broken.is_empty(),
        "{} out of case:\n{}",
        broken.len(),
        broken.join("\n")
    );
}
