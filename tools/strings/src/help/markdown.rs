// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Write a [`Page`] as Markdown to edit by hand, and read it back.
//!
//! The syntax is small, and each piece maps to one Mallard element:
//!
//! ```text
//! ---
//! id: buddy-list              the file name of the page
//! type: topic                 topic, or guide for the index
//! guide: index#daily          the guide and the group that list it
//! seealso: window-tour        a page to see as well
//! trail: Breve                the short title of a trail, rarely used
//! desc: One line under the title.
//! ---
//!
//! # The title of the page
//!
//! A paragraph. **Settings** is a control, *this* is stressed, `code` is code,
//! `/jumptodate`{cmd} is a command, <kbd>Ctrl+K</kbd> is a key press,
//! [a link](home#panes) goes to a section, and [](home) takes its title.
//!
//! ## A section {#its-id}
//!
//! ### A section inside it {#its-id}
//!
//! - One item of a list.
//! - Another item.
//!
//! **A term**
//! : What the term means.
//!
//! {{links first}}             the pages of the group "first", in the index
//!
//! ![What the picture shows.](figures/home.png)
//! ```
//!
//! A `\` before `*`, `` ` ``, `[`, `]`, `<`, `{` or `\` makes it plain text.

use super::model::{tidy, Block, Inline, Page};

const SPECIAL: &[char] = &['\\', '*', '`', '[', ']', '<', '{'];

pub fn write(page: &Page) -> String {
    let mut out = String::from("---\n");
    out.push_str(&format!("id: {}\n", page.id));
    out.push_str(&format!("type: {}\n", page.kind));
    for (xref, group) in &page.guides {
        out.push_str(&format!("guide: {xref}#{group}\n"));
    }
    for xref in &page.seealso {
        out.push_str(&format!("seealso: {xref}\n"));
    }
    if let Some(trail) = &page.trail {
        out.push_str(&format!("trail: {trail}\n"));
    }
    out.push_str(&format!("desc: {}\n", inline_md(&page.desc)));
    out.push_str("---\n\n");
    out.push_str(&format!("# {}\n", page.title));
    write_blocks(&mut out, &page.body, 2);
    out
}

// `level` is this section's heading level: `##`, plus one for each section it is nested in.
fn write_blocks(out: &mut String, blocks: &[Block], level: usize) {
    for block in blocks {
        out.push('\n');
        match block {
            Block::Para(inlines) => out.push_str(&format!("{}\n", line_md(inlines))),
            Block::List(items) => {
                for item in items {
                    out.push_str(&format!("- {}\n", line_md(item)));
                }
            }
            Block::Steps(items) => {
                for (number, item) in items.iter().enumerate() {
                    out.push_str(&format!("{}. {}\n", number + 1, line_md(item)));
                }
            }
            Block::Note(paras) => {
                for para in paras {
                    out.push_str(&format!("> {}\n", line_md(para)));
                }
            }
            Block::Terms(items) => {
                for (term, meaning) in items {
                    out.push_str(&format!("{}\n", line_md(term)));
                    for para in meaning {
                        out.push_str(&format!(": {}\n", line_md(para)));
                    }
                }
            }
            Block::Links { groups } => out.push_str(&format!("{{{{links {groups}}}}}\n")),
            Block::Media { src, alt } => out.push_str(&format!("![{}]({src})\n", escape(alt))),
            Block::Section { id, title, body } => {
                out.push_str(&format!("{} {title} {{#{id}}}\n", "#".repeat(level)));
                write_blocks(out, body, level + 1);
            }
        }
    }
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if SPECIAL.contains(&c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

const LINE_START: &[char] = &['#', '-', '!', ':', '>'];

// `inline_md` with a backslash before a leading block mark; the text reads back as text.
fn line_md(inlines: &[Inline]) -> String {
    let text = inline_md(inlines);
    if text.starts_with(LINE_START) || step_text(&text).is_some() {
        format!("\\{text}")
    } else {
        text
    }
}

fn inline_md(inlines: &[Inline]) -> String {
    let mut out = String::new();
    for inline in inlines {
        match inline {
            Inline::Text(text) => out.push_str(&escape(text)),
            Inline::Gui(inner) => out.push_str(&format!("**{}**", inline_md(inner))),
            Inline::Em(inner) => out.push_str(&format!("*{}*", inline_md(inner))),
            Inline::Code(text) => out.push_str(&format!("`{text}`")),
            Inline::Cmd(text) => out.push_str(&format!("`{text}`{{cmd}}")),
            Inline::File(text) => out.push_str(&format!("`{text}`{{file}}")),
            Inline::Keys(keys) => out.push_str(&format!("<kbd>{}</kbd>", keys.join("+"))),
            Inline::Link { xref, text } => {
                out.push_str(&format!("[{}]({xref})", inline_md(text)));
            }
        }
    }
    out
}

pub fn read(text: &str) -> Result<Page, String> {
    let mut page = Page {
        kind: "topic".to_owned(),
        ..Page::default()
    };
    let body = read_front_matter(text, &mut page)?;
    let lines: Vec<&str> = body.lines().collect();
    let mut index = 0;
    // Open sections with their heading level; a heading closes each open one of its level or
    // deeper.
    let mut open: Vec<(usize, Block)> = Vec::new();
    let mut top: Vec<Block> = Vec::new();
    while index < lines.len() {
        let line = lines[index];
        if let Some(title) = line.strip_prefix("# ") {
            page.title = title.trim().to_owned();
            index += 1;
        } else if let Some((level, heading)) = section_heading(line) {
            let (title, id) = heading_parts(heading)
                .ok_or_else(|| format!("line {}: a section needs {{#id}}", index + 1))?;
            close_sections(&mut open, &mut top, level);
            open.push((
                level,
                Block::Section {
                    id,
                    title,
                    body: Vec::new(),
                },
            ));
            index += 1;
        } else if line.trim().is_empty() {
            index += 1;
        } else {
            let (block, next) = read_block(&lines, index)?;
            match open.last_mut() {
                Some((_, Block::Section { body, .. })) => body.push(block),
                _ => top.push(block),
            }
            index = next;
        }
    }
    close_sections(&mut open, &mut top, 0);
    if page.id.is_empty() {
        return Err("the front matter needs an id".to_owned());
    }
    if page.title.is_empty() {
        return Err("the page needs a # title".to_owned());
    }
    page.body = top;
    Ok(page)
}

fn read_front_matter<'a>(text: &'a str, page: &mut Page) -> Result<&'a str, String> {
    let rest = text
        .strip_prefix("---\n")
        .ok_or("a page starts with a --- line")?;
    let end = rest
        .find("\n---\n")
        .ok_or("the front matter needs a closing ---")?;
    for line in rest[..end].lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim().to_owned();
        match key.trim() {
            "id" => page.id = value,
            "type" => page.kind = value,
            "guide" => {
                let (xref, group) = value.split_once('#').unwrap_or((&value, ""));
                page.guides.push((xref.to_owned(), group.to_owned()));
            }
            "seealso" => page.seealso.push(value),
            "trail" => page.trail = Some(value),
            "desc" => page.desc = read_inline(&value)?,
            other => return Err(format!("front matter: unknown key {other}")),
        }
    }
    Ok(&rest[end + 5..])
}

fn section_heading(line: &str) -> Option<(usize, &str)> {
    let level = line.chars().take_while(|&c| c == '#').count();
    let heading = line[level..].strip_prefix(' ')?;
    (level >= 2).then_some((level, heading))
}

fn close_sections(open: &mut Vec<(usize, Block)>, top: &mut Vec<Block>, level: usize) {
    while open
        .last()
        .is_some_and(|(open_level, _)| *open_level >= level)
    {
        let Some((_, section)) = open.pop() else {
            break;
        };
        match open.last_mut() {
            Some((_, Block::Section { body, .. })) => body.push(section),
            _ => top.push(section),
        }
    }
}

fn heading_parts(heading: &str) -> Option<(String, String)> {
    let open = heading.rfind("{#")?;
    let id = heading[open + 2..]
        .trim()
        .strip_suffix('}')?
        .trim()
        .to_owned();
    Some((heading[..open].trim().to_owned(), id))
}

fn read_block(lines: &[&str], start: usize) -> Result<(Block, usize), String> {
    let line = lines[start].trim();
    if let Some(groups) = line
        .strip_prefix("{{links ")
        .and_then(|l| l.strip_suffix("}}"))
    {
        return Ok((
            Block::Links {
                groups: groups.trim().to_owned(),
            },
            start + 1,
        ));
    }
    let mut end = start;
    while end < lines.len() && !lines[end].trim().is_empty() && !is_heading(lines[end]) {
        end += 1;
    }
    let group = &lines[start..end];
    let fail = |error: String| format!("line {}: {error}", start + 1);
    if let Some(link) = group.join(" ").trim().strip_prefix('!') {
        return Ok((read_media(link).map_err(fail)?, end));
    }
    if group.iter().all(|l| l.trim_start().starts_with("- ")) {
        let items = group
            .iter()
            .map(|l| read_inline(l.trim_start().trim_start_matches("- ")))
            .collect::<Result<_, _>>()
            .map_err(fail)?;
        return Ok((Block::List(items), end));
    }
    if group.iter().all(|l| step_text(l.trim_start()).is_some()) {
        let items = group
            .iter()
            .filter_map(|l| step_text(l.trim_start()))
            .map(read_inline)
            .collect::<Result<_, _>>()
            .map_err(fail)?;
        return Ok((Block::Steps(items), end));
    }
    if group.iter().all(|l| l.trim_start().starts_with("> ")) {
        let paras = group
            .iter()
            .map(|l| read_inline(l.trim_start().trim_start_matches("> ")))
            .collect::<Result<_, _>>()
            .map_err(fail)?;
        return Ok((Block::Note(paras), end));
    }
    if group.len() >= 2 && group[1].starts_with(": ") {
        // A term line, then one `: ` line per paragraph that explains it.
        let mut items: Vec<(Vec<Inline>, Vec<Vec<Inline>>)> = Vec::new();
        for line in group {
            match (line.strip_prefix(": "), items.last_mut()) {
                (Some(para), Some((_, meaning))) => meaning.push(read_inline(para).map_err(fail)?),
                (Some(_), None) => {
                    return Err(fail("a `: ` line needs a term above it".to_owned()))
                }
                (None, Some((_, meaning))) if meaning.is_empty() => {
                    return Err(fail("a term needs a `: ` line".to_owned()));
                }
                (None, _) => items.push((read_inline(line).map_err(fail)?, Vec::new())),
            }
        }
        if items.last().is_some_and(|(_, meaning)| meaning.is_empty()) {
            return Err(fail("a term needs a `: ` line".to_owned()));
        }
        return Ok((Block::Terms(items), end));
    }
    let joined = group.join(" ");
    Ok((Block::Para(read_inline(&joined).map_err(fail)?), end))
}

// An image from the `[alt](src)` that follows its `!`. The alt text is plain words, since a
// screen reader reads it as one run.
fn read_media(link: &str) -> Result<Block, String> {
    let inlines = read_inline(link)?;
    let [Inline::Link { xref, text }] = inlines.as_slice() else {
        return Err("a picture is ![alt text](figures/name.png)".to_owned());
    };
    let alt = text
        .iter()
        .map(|inline| match inline {
            Inline::Text(text) => Ok(text.as_str()),
            _ => Err("the alt text of a picture is plain words".to_owned()),
        })
        .collect::<Result<String, _>>()?;
    Ok(Block::Media {
        src: xref.clone(),
        alt,
    })
}

fn step_text(line: &str) -> Option<&str> {
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    (digits > 0).then(|| line[digits..].strip_prefix(". "))?
}

fn is_heading(line: &str) -> bool {
    line.starts_with("# ") || section_heading(line).is_some()
}

pub fn read_inline(text: &str) -> Result<Vec<Inline>, String> {
    let chars: Vec<char> = text.chars().collect();
    let (inlines, at) = inline_until(&chars, 0, None)?;
    if at < chars.len() {
        return Err(format!("unexpected text at column {}", at + 1));
    }
    Ok(tidy(inlines))
}

// Reads inlines from `at` until `end` or the end of the text; returns them and the next index.
fn inline_until(
    chars: &[char],
    mut at: usize,
    end: Option<&str>,
) -> Result<(Vec<Inline>, usize), String> {
    let mut out = Vec::new();
    let mut text = String::new();
    let flush = |text: &mut String, out: &mut Vec<Inline>| {
        if !text.is_empty() {
            out.push(Inline::Text(std::mem::take(text)));
        }
    };
    while at < chars.len() {
        if let Some(end) = end {
            if starts(chars, at, end) {
                flush(&mut text, &mut out);
                return Ok((out, at + end.len()));
            }
        }
        let c = chars[at];
        if c == '\\' && at + 1 < chars.len() {
            text.push(chars[at + 1]);
            at += 2;
        } else if starts(chars, at, "**") {
            flush(&mut text, &mut out);
            let (inner, next) = inline_until(chars, at + 2, Some("**"))?;
            out.push(Inline::Gui(inner));
            at = next;
        } else if c == '*' {
            flush(&mut text, &mut out);
            let (inner, next) = inline_until(chars, at + 1, Some("*"))?;
            out.push(Inline::Em(inner));
            at = next;
        } else if c == '`' {
            flush(&mut text, &mut out);
            let close = find(chars, at + 1, "`").ok_or("a ` has no closing `")?;
            let code: String = chars[at + 1..close].iter().collect();
            at = close + 1;
            if starts(chars, at, "{cmd}") {
                out.push(Inline::Cmd(code));
                at += 5;
            } else if starts(chars, at, "{file}") {
                out.push(Inline::File(code));
                at += 6;
            } else {
                out.push(Inline::Code(code));
            }
        } else if starts(chars, at, "<kbd>") {
            flush(&mut text, &mut out);
            let close = find(chars, at + 5, "</kbd>").ok_or("a <kbd> has no </kbd>")?;
            let keys: String = chars[at + 5..close].iter().collect();
            out.push(Inline::Keys(split_keys(&keys)));
            at = close + 6;
        } else if c == '[' {
            flush(&mut text, &mut out);
            let (inner, next) = inline_until(chars, at + 1, Some("]("))?;
            let close = find(chars, next, ")").ok_or("a link has no closing )")?;
            let xref: String = chars[next..close].iter().collect();
            out.push(Inline::Link {
                xref: xref.trim().to_owned(),
                text: inner,
            });
            at = close + 1;
        } else {
            text.push(c);
            at += 1;
        }
    }
    if let Some(end) = end {
        return Err(format!("a {end} is not closed"));
    }
    flush(&mut text, &mut out);
    Ok((out, at))
}

// The keys of `Ctrl+Shift+T`. A `+` key is written as `Ctrl++`, or `+` alone.
fn split_keys(keys: &str) -> Vec<String> {
    if keys == "+" {
        return vec!["+".to_owned()];
    }
    if let Some(head) = keys.strip_suffix("++") {
        let mut out: Vec<String> = head.split('+').map(str::to_owned).collect();
        out.push("+".to_owned());
        return out;
    }
    keys.split('+').map(str::to_owned).collect()
}

fn starts(chars: &[char], at: usize, text: &str) -> bool {
    let wanted: Vec<char> = text.chars().collect();
    chars.len() >= at + wanted.len() && chars[at..at + wanted.len()] == wanted[..]
}

fn find(chars: &[char], from: usize, text: &str) -> Option<usize> {
    (from..chars.len()).find(|&at| starts(chars, at, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_markdown_reads_each_element() {
        let inlines = read_inline(
            "Press <kbd>Ctrl+K</kbd>, select **Open**, see [](home) and [this](home#panes), \
             type `/jumptodate`{cmd} or `a*b`, and \\*stars\\*.",
        )
        .expect("reads");
        assert!(inlines.contains(&Inline::Keys(vec!["Ctrl".into(), "K".into()])));
        assert!(inlines.contains(&Inline::Gui(vec![Inline::Text("Open".into())])));
        assert!(inlines.contains(&Inline::Link {
            xref: "home".into(),
            text: vec![]
        }));
        assert!(inlines.contains(&Inline::Cmd("/jumptodate".into())));
        assert!(inlines.contains(&Inline::Code("a*b".into())));
        assert!(matches!(inlines.last(), Some(Inline::Text(t)) if t.ends_with("*stars*.")));
    }

    #[test]
    fn plus_key_survives() {
        assert_eq!(split_keys("Ctrl++"), vec!["Ctrl", "+"]);
        assert_eq!(split_keys("+"), vec!["+"]);
        assert_eq!(split_keys("Ctrl+Shift+T"), vec!["Ctrl", "Shift", "T"]);
    }

    fn page_of(body: Vec<Block>) -> Page {
        Page {
            id: "x".into(),
            kind: "topic".into(),
            title: "T".into(),
            body,
            ..Page::default()
        }
    }

    #[test]
    fn steps_notes_files_round_trip() {
        let text = |t: &str| vec![Inline::Text(t.into())];
        let page = page_of(vec![
            Block::Steps(vec![text("one"), text("two")]),
            Block::Note(vec![text("first"), text("second")]),
            Block::Para(text("1. not a step")),
            Block::Para(text("> not a note")),
            Block::Para(vec![Inline::File("/usr/share".into())]),
            Block::Terms(vec![(text("term"), vec![text("a"), text("b")])]),
        ]);
        assert_eq!(read(&write(&page)).expect("reads"), page);
    }

    #[test]
    fn meaning_without_term_errors() {
        let head = "---\nid: x\ndesc: d\n---\n\n# T\n\n";
        assert!(read(&format!("{head}: meaning\n: more\n")).is_err());
        assert!(read(&format!("{head}term\n: a\nterm two\n")).is_err());
    }

    #[test]
    fn open_element_errors_no_panic() {
        assert!(read_inline("**open").is_err());
        assert!(read_inline("`open").is_err());
        assert!(read_inline("[text](home").is_err());
    }

    #[test]
    fn nested_section_round_trip() {
        let para = |text: &str| Block::Para(vec![Inline::Text(text.into())]);
        let section = |id: &str, body| Block::Section {
            id: id.into(),
            title: id.to_uppercase(),
            body,
        };
        let page = Page {
            id: "x".into(),
            kind: "topic".into(),
            title: "Title".into(),
            body: vec![
                section("a", vec![para("in a"), section("b", vec![para("in b")])]),
                section("c", vec![para("in c")]),
            ],
            ..Page::default()
        };
        let text = write(&page);
        assert!(text.contains("### B {#b}"), "{text}");
        assert_eq!(read(&text).expect("reads"), page);
    }

    #[test]
    fn deeper_heading_ends_paragraph() {
        let text = "---\nid: x\ntype: topic\ndesc: A page.\n---\n\n# Title\n\n\
                    ## A {#a}\n\nSome text.\n### B {#b}\n- an item\n#### C {#c}\n";
        let page = read(text).expect("reads");
        let Some(Block::Section { body, .. }) = page.body.first() else {
            panic!("{page:?}");
        };
        assert_eq!(body.len(), 2, "a paragraph and section B: {body:?}");
        let Some(Block::Section { body, .. }) = body.last() else {
            panic!("{body:?}");
        };
        assert!(
            matches!(body.as_slice(), [Block::List(_), Block::Section { .. }]),
            "{body:?}"
        );
    }

    #[test]
    fn picture_makes_round_trip() {
        let text = "---\nid: x\ntype: topic\ndesc: A page.\n---\n\n# Title\n\n\
                    ![Home, with its \\[panes\\].](figures/home.png)\n";
        let page = read(text).expect("reads");
        let media = Block::Media {
            src: "figures/home.png".into(),
            alt: "Home, with its [panes].".into(),
        };
        assert_eq!(page.body, vec![media]);
        assert_eq!(read(&write(&page)).expect("reads again"), page);
        let xml = super::super::mallard::write(&page);
        assert!(
            xml.contains("<media type=\"image\" src=\"figures/home.png\">"),
            "{xml}"
        );
        assert_eq!(super::super::mallard::read(&xml).expect("reads"), page);
    }

    #[test]
    fn picture_alt_markup_errors() {
        assert!(read_media("[**bold**](figures/a.png)").is_err());
        assert!(read_media("[words](figures/a.png) and more").is_err());
        assert!(read_media("no link").is_err());
    }

    #[test]
    fn block_mark_lookalike_round_trip() {
        let text = |t: &str| vec![Inline::Text(t.into())];
        let page = Page {
            id: "x".into(),
            kind: "topic".into(),
            title: "Title".into(),
            body: vec![
                Block::Para(text("# not the title")),
                Block::Para(text("## not a section {#s}")),
                Block::Para(text("- not a list")),
                Block::Para(text("![not](a picture)")),
                Block::List(vec![text("- dash item"), text("#tag")]),
                Block::Terms(vec![(text("#term"), vec![text(": meaning")])]),
            ],
            ..Page::default()
        };
        assert_eq!(read(&write(&page)).expect("reads"), page);
    }

    #[test]
    fn page_missing_id_or_title() {
        assert!(read("---\ntype: topic\n---\n\n# Title\n").is_err());
        assert!(read("---\nid: x\n---\n\nNo title.\n").is_err());
    }
}
