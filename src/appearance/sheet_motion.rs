//! Guards against animations that repeat forever.
//! An unmapped stack page or tab still lets an `infinite` animation keep the frame clock running.

use std::path::{Path, PathBuf};

// Rules whose widget is `set_visible(false)` at rest.
const ALLOWED: &[&str] = &[".typing-dot"];

fn css_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("src is readable").flatten() {
        let path = entry.path();
        if path.is_dir() {
            css_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "css") {
            out.push(path);
        }
    }
}

fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(open) = rest.find("/*") {
        out.push_str(&rest[..open]);
        rest = rest[open..]
            .find("*/")
            .map_or("", |close| &rest[open + close + 2..]);
    }
    out.push_str(rest);
    out
}

fn blocks(css: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let (mut depth, mut start, mut open) = (0_usize, 0, 0);
    for (i, c) in css.char_indices() {
        match c {
            '{' => {
                if depth == 0 {
                    open = i;
                }
                depth += 1;
            }
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    out.push((css[start..open].trim(), &css[open + 1..i]));
                    start = i + 1;
                }
            }
            ';' if depth == 0 => start = i + 1,
            _ => {}
        }
    }
    out
}

fn repeating(css: &str) -> Vec<String> {
    blocks(css)
        .into_iter()
        .flat_map(|(prelude, body)| {
            if prelude.starts_with("@keyframes") {
                Vec::new()
            } else if prelude.starts_with('@') {
                repeating(body)
            } else if body.contains("infinite") {
                vec![prelude.split_whitespace().collect::<Vec<_>>().join(" ")]
            } else {
                Vec::new()
            }
        })
        .collect()
}

#[test]
fn keyframes_comments_not_flagged() {
    let css = "/* infinite */ @keyframes spin { from { opacity: 0 } to { opacity: 1 } }\n\
               .a { animation: spin 1s; }";
    assert!(repeating(&strip_comments(css)).is_empty());
}

#[test]
fn repeating_rule_found_inside_media() {
    let css = "@import url(x.css);\n.a { color: red; }\n\
               @media (min-width: 1px) { .b\n  .c { animation: spin 1s infinite; } }";
    assert_eq!(repeating(&strip_comments(css)), vec![".b .c".to_owned()]);
}

#[test]
fn no_sheet_repeats_hidden_animation() {
    let mut files = Vec::new();
    css_files(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    assert!(!files.is_empty(), "sheets under src");
    let found: Vec<String> = files
        .iter()
        .flat_map(|path| repeating(&strip_comments(&std::fs::read_to_string(path).unwrap())))
        .filter(|selector| !ALLOWED.contains(&selector.as_str()))
        .collect();
    assert!(found.is_empty(), "endless rules: {found:?}");
}

#[test]
fn arrival_pulse_lasts_arrival_time() {
    let css = strip_comments(super::sheets::STYLE);
    let (_, body) = blocks(&css)
        .into_iter()
        .find(|(prelude, _)| *prelude == ".recency-arrive")
        .expect("the base sheet has .recency-arrive");
    let animation = body
        .split(';')
        .find_map(|declaration| declaration.trim().strip_prefix("animation:"))
        .expect("the rule has an animation");
    let parts: Vec<&str> = animation.split_whitespace().collect();
    let ms: u64 = parts
        .iter()
        .find_map(|part| part.strip_suffix("ms")?.parse().ok())
        .expect("a duration in ms");
    let count: u64 = parts
        .last()
        .and_then(|part| part.parse().ok())
        .expect("a count of pulses");
    assert_eq!(ms * count, crate::support::time::ARRIVAL_MS);
}
