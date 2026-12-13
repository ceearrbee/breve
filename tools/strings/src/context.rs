// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Says where a string appears, to let a reviewer read it in context. Blueprint gives the property and its
//! widgets, Rust the comment and function, metainfo the release. The review gets them as `#.` lines.

/// Lines describing the string at `line` (1-based) of `file`; empty if its kind has no reading.
pub fn describe(file: &str, source: &str, line: usize) -> Vec<String> {
    let lines: Vec<&str> = source.lines().collect();
    let Some(index) = line.checked_sub(1).filter(|i| *i < lines.len()) else {
        return Vec::new();
    };
    if file.ends_with(".blp") {
        blueprint(&lines, index)
    } else if file.ends_with(".rs") {
        rust(&lines, index)
    } else if file.ends_with(".metainfo.xml.in") {
        metainfo(&lines, index)
    } else if file.ends_with(".desktop.in") {
        desktop(lines[index])
    } else {
        Vec::new()
    }
}

const DEPTH: usize = 4;

fn blueprint(lines: &[&str], index: usize) -> Vec<String> {
    let here = lines[index].trim();
    let property = if here.starts_with("strings") {
        "an item of the list".to_owned()
    } else {
        match here.split(':').next().unwrap_or("text").trim() {
            "tooltip-text" => "tooltip".to_owned(),
            other => other.to_owned(),
        }
    };
    let blocks = enclosing_blocks(lines, index);
    let mut notes = Vec::new();
    let Some(owner) = blocks.first() else {
        return vec![format!("Blueprint: the {property}.")];
    };
    if owner.header == "accessibility" {
        let widget = blocks.get(1).map_or("widget", |b| b.header.as_str());
        notes.push(format!(
            "Blueprint: the name a screen reader says for {widget}."
        ));
    } else {
        let owner_name = match owner.header.as_str() {
            "item" => "a menu item".to_owned(),
            other => other.to_owned(),
        };
        notes.push(format!("Blueprint: the {property} of {owner_name}."));
    }
    let siblings = sibling_texts(lines, index, owner.start);
    if !siblings.is_empty() {
        notes.push(format!("Beside it: {}.", siblings.join("; ")));
    }
    // An accessible name already named its widget in the first note.
    let skip = if owner.header == "accessibility" {
        2
    } else {
        1
    };
    let mut outer: Vec<String> = Vec::new();
    for block in blocks.iter().skip(skip) {
        if block.header == "accessibility" || !(block.title.is_some() || block.named()) {
            continue;
        }
        outer.push(block.label());
        // Past a titled page is the frame of the window, which says nothing.
        if outer.len() == DEPTH || (block.is_page() && block.title.is_some()) {
            break;
        }
    }
    if !outer.is_empty() {
        notes.push(format!("Inside: {}.", outer.join(" › ")));
    }
    notes
}

struct Block {
    header: String,
    title: Option<String>,
    start: usize,
}

impl Block {
    fn named(&self) -> bool {
        self.header.contains(' ') || self.header.starts_with('$')
    }

    fn is_page(&self) -> bool {
        self.header.contains("Page ") || self.header.ends_with("Page")
    }

    fn label(&self) -> String {
        match &self.title {
            Some(title) => format!("{} \"{title}\"", self.header),
            None => self.header.clone(),
        }
    }
}

// Blocks that hold line `index`, innermost first. A `title:` at a block's own level belongs to it.
fn enclosing_blocks(lines: &[&str], index: usize) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    let mut title: Option<String> = None;
    let mut depth: i32 = 0;
    for i in (0..index).rev() {
        let (opens, closes) = braces(lines[i]);
        depth += closes - opens;
        if depth < 0 {
            blocks.push(Block {
                header: header(lines[i]),
                title: title.take(),
                start: i,
            });
            depth = 0;
        } else if depth == 0 && title.is_none() {
            title = titled(lines[i]);
        }
    }
    blocks
}

fn braces(line: &str) -> (i32, i32) {
    let (mut opens, mut closes, mut quoted, mut escaped) = (0, 0, false, false);
    for c in line.chars() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            '{' if !quoted => opens += 1,
            '}' if !quoted => closes += 1,
            '/' if !quoted && line.trim_start().starts_with("//") => break,
            _ => {}
        }
    }
    (opens, closes)
}

// Block declaration from its opening line, without the child slot, property name or `template`.
fn header(line: &str) -> String {
    let mut text = line.trim().trim_end_matches('{').trim();
    if let Some(rest) = text.strip_prefix('[') {
        text = rest.split_once(']').map_or(text, |(_, r)| r.trim());
    }
    if let Some((name, rest)) = text.split_once(':') {
        if !name.contains(' ') {
            text = rest.trim();
        }
    }
    let text = text.strip_prefix("template ").unwrap_or(text);
    // `$ChatRow: Adw.Bin` names the template; its parent class says nothing.
    if text.starts_with('$') {
        return text.split(':').next().unwrap_or(text).trim().to_owned();
    }
    text.to_owned()
}

fn titled(line: &str) -> Option<String> {
    let rest = line.trim().strip_prefix("title:")?;
    quoted(rest)
}

fn quoted(text: &str) -> Option<String> {
    let start = text.find('"')? + 1;
    let len = text[start..].find('"')?;
    Some(text[start..start + len].to_owned())
}

fn sibling_texts(lines: &[&str], index: usize, start: usize) -> Vec<String> {
    let mut found = Vec::new();
    let mut depth = 0;
    for (i, line) in lines.iter().enumerate().skip(start + 1) {
        let (opens, closes) = braces(line);
        if depth == 0 && i != index {
            let text = line.trim();
            if let Some((name, value)) = text.split_once(':') {
                let wanted = matches!(
                    name,
                    "title" | "subtitle" | "label" | "description" | "tooltip-text" | "action"
                );
                if let (true, Some(value)) = (wanted, quoted(value)) {
                    found.push(format!("{name} \"{value}\""));
                }
            }
        }
        depth += opens - closes;
        if depth < 0 {
            break;
        }
    }
    found
}

const COMMENT_LINES: usize = 3;

fn rust(lines: &[&str], index: usize) -> Vec<String> {
    let mut notes = Vec::new();
    let item = enclosing_item(lines, index);
    if let Some((kind, name, _)) = &item {
        notes.push(format!("Rust: in {kind} {name}."));
    }
    let mut comment = nearest_comment(lines, index);
    if comment.is_empty() {
        if let Some((_, _, at)) = item {
            comment = comment_above(lines, at);
        }
    }
    if !comment.is_empty() {
        notes.push(format!("Code note: {comment}"));
    }
    notes
}

fn enclosing_item(lines: &[&str], index: usize) -> Option<(&'static str, String, usize)> {
    let depth = indent(lines[index]);
    (0..index).rev().find_map(|i| {
        let line = lines[i];
        if indent(line) >= depth {
            return None;
        }
        ["fn", "const", "static"].into_iter().find_map(|kind| {
            let at = line.find(&format!("{kind} "))?;
            let before = &line[..at];
            if !(before.is_empty() || before.ends_with(' ') || before.ends_with('(')) {
                return None;
            }
            // A one-line constant holds no string below it.
            if kind != "fn" && line.trim_end().ends_with(';') {
                return None;
            }
            let name: String = line[at + kind.len() + 1..]
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            (!name.is_empty()).then_some((kind, name, i))
        })
    })
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

// The nearest run of `//` lines just above the statement at `index`, joined into one sentence.
fn nearest_comment(lines: &[&str], index: usize) -> String {
    let first = (index.saturating_sub(6)..=index)
        .rev()
        .find(|i| is_comment(lines[*i]));
    first.map_or_else(String::new, |last| comment_ending_at(lines, last))
}

fn comment_above(lines: &[&str], at: usize) -> String {
    let last = (0..at)
        .rev()
        .find(|i| !lines[*i].trim_start().starts_with("#["));
    match last {
        Some(last) if is_comment(lines[last]) => comment_ending_at(lines, last),
        _ => String::new(),
    }
}

fn comment_ending_at(lines: &[&str], last: usize) -> String {
    let mut run: Vec<&str> = lines[..=last]
        .iter()
        .rev()
        .take_while(|line| is_comment(line))
        .map(|line| {
            line.trim()
                .trim_start_matches('/')
                .trim_start_matches('!')
                .trim()
        })
        .collect();
    run.truncate(COMMENT_LINES);
    run.reverse();
    run.join(" ")
}

fn is_comment(line: &str) -> bool {
    line.trim_start().starts_with("//")
}

fn metainfo(lines: &[&str], index: usize) -> Vec<String> {
    let here = lines[index].trim();
    let release = lines[..=index].iter().rev().find_map(|line| {
        let line = line.trim();
        if line.starts_with("</release>") || line.starts_with("<releases") {
            return Some(None);
        }
        let rest = line.strip_prefix("<release ")?;
        Some(quoted(rest.split("version=").nth(1)?))
    });
    if let Some(Some(version)) = release {
        let part = if here.starts_with("<li>") {
            "one bullet"
        } else {
            "the summary line"
        };
        return vec![format!(
            "Release notes of {version}: {part}. Shows on the What's new page and in the changelog of About."
        )];
    }
    let part = match here.split(['>', ' ']).next().unwrap_or("") {
        "<name" => "the name of the application",
        "<summary" => "the one-line summary in the software store",
        "<caption" => "the caption of a screenshot in the store",
        "<li" => "a bullet of the store description",
        _ => "the description in the software store",
    };
    vec![format!("Application metadata: {part}.")]
}

fn desktop(line: &str) -> Vec<String> {
    let key = line.split('=').next().unwrap_or("").trim();
    let what = match key {
        "Name" => "the name in the application grid",
        "Comment" => "the tooltip of the launcher",
        "Keywords" => "the search words of the launcher (separated by ;)",
        _ => "a value of the desktop entry",
    };
    vec![format!("Desktop file, key {key}: {what}.")]
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREFERENCES: &str = r#"Adw.ViewStackPage {
  title: _("Privacy");
  child: Adw.PreferencesPage {
    Adw.PreferencesGroup {
      title: _("Room events");

      Adw.SwitchRow show_joins_row {
        title: _("Joins");
        subtitle: _("Somebody joined");

        accessibility {
          label: _("Show joins");
        }
      }
    }
  };
}
"#;

    #[test]
    fn row_names_widget_sibling_page() {
        let notes = describe("src/preferences.blp", PREFERENCES, 9);
        assert_eq!(
            notes[0],
            "Blueprint: the subtitle of Adw.SwitchRow show_joins_row."
        );
        assert_eq!(notes[1], "Beside it: title \"Joins\".");
        assert_eq!(
            notes[2],
            "Inside: Adw.PreferencesGroup \"Room events\" › Adw.ViewStackPage \"Privacy\"."
        );
    }

    #[test]
    fn accessible_label_notes_screen_reader() {
        let notes = describe("src/preferences.blp", PREFERENCES, 12);
        assert_eq!(
            notes[0],
            "Blueprint: the name a screen reader says for Adw.SwitchRow show_joins_row."
        );
    }

    #[test]
    fn menu_item_names_action() {
        let menu = "menu main_menu {\n  item {\n    label: _(\"_Help\");\n    action: \"app.help\";\n  }\n}\n";
        let notes = describe("src/window.blp", menu, 3);
        assert_eq!(notes[0], "Blueprint: the label of a menu item.");
        assert_eq!(notes[1], "Beside it: action \"app.help\".");
        assert_eq!(notes[2], "Inside: menu main_menu.");
    }

    #[test]
    fn rust_string_names_function_comment() {
        let code = "impl X {\n    fn prompt(&self) {\n        // Escape keeps the window:\n        // a key that dismisses must not hide it.\n        dialog.add(gettext(\"Cancel\"));\n    }\n}\n";
        let notes = describe("src/a.rs", code, 5);
        assert_eq!(notes[0], "Rust: in fn prompt.");
        assert_eq!(
            notes[1],
            "Code note: Escape keeps the window: a key that dismisses must not hide it."
        );
    }

    #[test]
    fn uncommented_rust_string_names_function() {
        let code = "fn f() {\n    let a = 1;\n    let b = 2;\n    gettext(\"Open\");\n}\n";
        assert_eq!(describe("src/a.rs", code, 4), vec!["Rust: in fn f."]);
    }

    #[test]
    fn release_bullet_names_release() {
        let xml = "<releases>\n  <release version=\"0.1.91\" date=\"x\">\n    <description>\n      <p>Summary.</p>\n      <ul>\n        <li>A bullet.</li>\n";
        assert!(describe("d.metainfo.xml.in", xml, 6)[0]
            .starts_with("Release notes of 0.1.91: one bullet."));
        assert!(describe("d.metainfo.xml.in", xml, 4)[0].contains("the summary line"));
        let head = "<component>\n  <summary>Chat</summary>\n";
        assert_eq!(
            describe("d.metainfo.xml.in", head, 2),
            vec!["Application metadata: the one-line summary in the software store."]
        );
    }

    #[test]
    fn desktop_key_names_itself() {
        assert_eq!(
            describe("d.desktop.in", "[Desktop Entry]\nComment=Chat\n", 2),
            vec!["Desktop file, key Comment: the tooltip of the launcher."]
        );
    }

    #[test]
    fn unknown_place_says_nothing() {
        assert!(describe("src/a.rs", "fn f() {}\n", 9).is_empty());
        assert!(describe("data/x.gschema.xml", "<key/>\n", 1).is_empty());
    }

    #[test]
    fn template_tooltip_names_template() {
        let row = "template $ChatRow : Adw.Bin {\n  Gtk.Button retry_button {\n    tooltip-text: _(\"Retry\");\n  }\n}\n";
        let notes = describe("src/chat_row.blp", row, 3);
        assert_eq!(
            notes[0],
            "Blueprint: the tooltip of Gtk.Button retry_button."
        );
        assert_eq!(notes[1], "Inside: $ChatRow.");
        let framed = format!(
            "Adw.NavigationPage content_page {{\n  title: _(\"Start\");\n{PREFERENCES}}}\n"
        );
        let notes = describe("src/preferences.blp", &framed, 11);
        assert!(
            notes[2].ends_with("Adw.ViewStackPage \"Privacy\"."),
            "{notes:?}"
        );
    }

    #[test]
    fn table_string_names_table_doc() {
        let code = "/// The lines of the sample.\n/// Two senders.\nconst SAMPLE: [Line; 1] = [\n    Line {\n        body: N_(\"Hi\"),\n    },\n];\n";
        let notes = describe("src/p.rs", code, 5);
        assert_eq!(notes[0], "Rust: in const SAMPLE.");
        assert_eq!(notes[1], "Code note: The lines of the sample. Two senders.");
    }

    #[test]
    fn one_line_constant_keeps_function() {
        let code =
            "fn f() {\n    const N: u32 = 4;\n    show(\n        gettext(\"Hi\"),\n    );\n}\n";
        assert_eq!(describe("src/a.rs", code, 4)[0], "Rust: in fn f.");
    }
}
