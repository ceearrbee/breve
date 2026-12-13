// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Write a text back as the literal of its source language.

const MAX_WIDTH: usize = 100;

/// Writes `text` to a staged copy and renames it over `path`; a failed write never leaves a
/// truncated file. An existing file keeps its mode.
pub fn replace_file(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    let mut staged = path.as_os_str().to_owned();
    staged.push(".strings-new");
    let staged = std::path::PathBuf::from(staged);
    let written = std::fs::write(&staged, text)
        .and_then(|()| match std::fs::metadata(path) {
            Ok(old) => std::fs::set_permissions(&staged, old.permissions()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        })
        .and_then(|()| std::fs::rename(&staged, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&staged);
    }
    written
}

/// `value` as a Rust string literal whose opening quote sits at `column`. A literal that doesn't
/// fit wraps at a space with a `\` continuation, which skips the whitespace starting the next
/// line; a break never comes before a second space.
pub fn rust(value: &str, column: usize) -> String {
    let body = escape(
        value,
        &[('\\', "\\\\"), ('"', "\\\""), ('\n', "\\n"), ('\t', "\\t")],
    );
    let chars: Vec<char> = body.chars().collect();
    // The closing quote, and room for the `,` or `)` that follows it.
    if column + chars.len() + 3 <= MAX_WIDTH {
        return format!("\"{body}\"");
    }
    let indent = " ".repeat(column + 1);
    let mut out = String::from("\"");
    let mut width = column + 1;
    let mut rest = chars.as_slice();
    while !rest.is_empty() {
        let room = MAX_WIDTH.saturating_sub(width + 2);
        let take = break_point(rest, room);
        out.extend(&rest[..take]);
        rest = &rest[take..];
        if !rest.is_empty() {
            out.push_str("\\\n");
            out.push_str(&indent);
            width = column + 1;
        }
    }
    out.push('"');
    out
}

// Characters of `text` for a line of `room` columns, up to the last break space that fits.
fn break_point(text: &[char], room: usize) -> usize {
    if text.len() <= room {
        return text.len();
    }
    let breaks = (1..text.len()).filter(|&at| text[at - 1] == ' ' && text[at] != ' ');
    let mut best = None;
    for at in breaks {
        if at > room {
            // The first break that does not fit, when no break fits.
            return best.unwrap_or(at);
        }
        best = Some(at);
    }
    best.unwrap_or(text.len())
}

pub fn blueprint(value: &str) -> String {
    let body = escape(value, &[('\\', "\\\\"), ('"', "\\\""), ('\n', "\\n")]);
    format!("\"{body}\"")
}

pub fn xml(value: &str) -> String {
    escape(value, &[('&', "&amp;"), ('<', "&lt;"), ('>', "&gt;")])
}

pub fn attribute(value: &str) -> String {
    escape(
        value,
        &[
            ('&', "&amp;"),
            ('<', "&lt;"),
            ('>', "&gt;"),
            ('"', "&quot;"),
        ],
    )
}

pub fn desktop(value: &str) -> String {
    escape(value, &[('\\', "\\\\"), ('\n', "\\n"), ('\t', "\\t")])
}

fn escape(value: &str, table: &[(char, &str)]) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match table.iter().find(|(from, _)| *from == c) {
            Some((_, to)) => out.push_str(to),
            None => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn replace_file_creates_new_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new.txt");
        super::replace_file(&path, "one\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "one\n");
    }

    #[test]
    fn failed_replace_leaves_old_text() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("review.po");
        std::fs::write(&path, "old").unwrap();
        // A directory where the staged copy goes makes the write fail.
        std::fs::create_dir(dir.path().join("review.po.strings-new")).unwrap();
        assert!(super::replace_file(&path, "new").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "old");
    }

    use super::*;
    use crate::scan::{marked, Lang};

    fn round_trip(value: &str, column: usize) -> String {
        let source = format!("{}gettext({})", " ".repeat(column - 8), rust(value, column));
        marked(Lang::Rust, &source).remove(0).value
    }

    #[test]
    fn short_text_stays_one_line() {
        assert_eq!(rust("Say \"hi\"\n", 20), "\"Say \\\"hi\\\"\\n\"");
    }

    #[test]
    fn long_text_wraps_round_trip() {
        let value = "This is the picture of {room} itself, not a picture of you. Everyone in the \
                     room sees the new one, and it is long enough to need two breaks here.";
        let written = rust(value, 16);
        assert!(written.lines().count() >= 2, "{written}");
        for line in written.lines() {
            assert!(16 + line.trim_start().len() <= MAX_WIDTH + 1, "{line}");
        }
        assert_eq!(round_trip(value, 16), value);
    }

    #[test]
    fn double_space_survives_wrap() {
        let value = format!("{}  {}", "word ".repeat(18), "end ".repeat(10));
        assert_eq!(round_trip(&value, 16), value);
    }

    #[test]
    fn overlong_word_not_split() {
        let value = format!("short {}", "x".repeat(120));
        let written = rust(&value, 16);
        assert_eq!(round_trip(&value, 16), value);
        assert!(written.contains(&"x".repeat(120)));
    }

    #[test]
    fn each_format_escapes_own_marks() {
        assert_eq!(blueprint("a \"b\""), "\"a \\\"b\\\"\"");
        assert_eq!(xml("Q&A <now>"), "Q&amp;A &lt;now&gt;");
        assert_eq!(desktop("a\\b"), "a\\\\b");
    }
}
