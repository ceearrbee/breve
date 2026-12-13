// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Reads a Mallard page into a [`Page`], and writes a [`Page`] as Mallard in the house form: the
//! SPDX header, two spaces of indent, and paragraphs wrapped at 80 columns.

use roxmltree::{Document, Node};

use super::model::{squeeze, tidy, Block, Inline, Page};

const WIDTH: usize = 80;

pub fn read(source: &str) -> Result<Page, String> {
    let document = Document::parse(source).map_err(|error| error.to_string())?;
    let root = document.root_element();
    let mut page = Page {
        id: root.attribute("id").unwrap_or_default().to_owned(),
        kind: root.attribute("type").unwrap_or("topic").to_owned(),
        ..Page::default()
    };
    let mut titled = false;
    for child in elements(root) {
        match child.tag_name().name() {
            "info" => read_info(child, &mut page)?,
            "title" if titled => return Err("<page> has two <title>".to_owned()),
            "title" => {
                titled = true;
                page.title = plain(child);
            }
            _ => page.body.push(read_block(child)?),
        }
    }
    Ok(page)
}

fn read_info(info: Node<'_, '_>, page: &mut Page) -> Result<(), String> {
    for child in elements(info) {
        match (child.tag_name().name(), child.attribute("type")) {
            ("desc", _) if !page.desc.is_empty() => return Err("<info> has two <desc>".to_owned()),
            ("desc", _) => page.desc = inlines(child)?,
            ("title", _) if page.trail.is_some() => {
                return Err("<info> has two <title>".to_owned());
            }
            ("title", _) => page.trail = Some(plain(child)),
            ("link", Some("guide")) => page.guides.push((
                child.attribute("xref").unwrap_or_default().to_owned(),
                child.attribute("group").unwrap_or_default().to_owned(),
            )),
            ("link", Some("seealso")) => page
                .seealso
                .push(child.attribute("xref").unwrap_or_default().to_owned()),
            (other, _) => return Err(format!("the help tool doesn't know <{other}> in <info>")),
        }
    }
    Ok(())
}

// The child `name` of `node`, if any. The model holds one; a second is an error.
fn one<'a, 'i>(node: Node<'a, 'i>, name: &'static str) -> Result<Option<Node<'a, 'i>>, String> {
    let mut found = named(node, name);
    let first = found.next();
    if found.next().is_some() {
        return Err(format!("<{}> has two <{name}>", node.tag_name().name()));
    }
    Ok(first)
}

// An element the model doesn't hold is an error; an apply never drops text.
fn read_block(node: Node<'_, '_>) -> Result<Block, String> {
    only_children(node)?;
    Ok(match node.tag_name().name() {
        "p" => Block::Para(inlines(node)?),
        "list" => Block::List(
            named(node, "item")
                .map(item_text)
                .collect::<Result<_, _>>()?,
        ),
        "steps" => Block::Steps(
            named(node, "item")
                .map(item_text)
                .collect::<Result<_, _>>()?,
        ),
        "note" => Block::Note(named(node, "p").map(inlines).collect::<Result<_, _>>()?),
        "terms" => Block::Terms(
            named(node, "item")
                .map(|item| {
                    let term = one(item, "title")?.map(inlines).transpose()?;
                    let meaning = named(item, "p").map(inlines).collect::<Result<_, _>>()?;
                    Ok((term.unwrap_or_default(), meaning))
                })
                .collect::<Result<_, String>>()?,
        ),
        "links" => Block::Links {
            groups: node.attribute("groups").unwrap_or_default().to_owned(),
        },
        "media"
            if node
                .descendants()
                .skip(1)
                .any(|n| n.is_element() && n.tag_name().name() != "p") =>
        {
            return Err("the alt text of a picture is plain words".to_owned());
        }
        "media" => Block::Media {
            src: node.attribute("src").unwrap_or_default().to_owned(),
            alt: named(node, "p").map(plain).collect::<Vec<_>>().join(" "),
        },
        "section" => Block::Section {
            id: node.attribute("id").unwrap_or_default().to_owned(),
            title: one(node, "title")?.map(plain).unwrap_or_default(),
            body: elements(node)
                .filter(|child| child.tag_name().name() != "title")
                .map(read_block)
                .collect::<Result<_, _>>()?,
        },
        other => return Err(format!("the help tool doesn't know <{other}>")),
    })
}

// Children the model holds for each block; anything else would vanish on a write.
fn only_children(node: Node<'_, '_>) -> Result<(), String> {
    let allowed: &[&str] = match node.tag_name().name() {
        "list" | "steps" | "terms" => &["item"],
        "note" | "media" => &["p"],
        _ => return Ok(()),
    };
    let items_hold: &[&str] = if node.tag_name().name() == "terms" {
        &["title", "p"]
    } else {
        &["p"]
    };
    for child in elements(node) {
        let name = child.tag_name().name();
        if !allowed.contains(&name) {
            return Err(format!("the help tool doesn't know <{name}> in a block"));
        }
        if name == "item" {
            if let Some(odd) = elements(child).find(|c| !items_hold.contains(&c.tag_name().name()))
            {
                return Err(format!(
                    "the help tool doesn't know <{}> in an item",
                    odd.tag_name().name()
                ));
            }
        }
    }
    Ok(())
}

fn item_text(item: Node<'_, '_>) -> Result<Vec<Inline>, String> {
    let mut out = Vec::new();
    for p in named(item, "p") {
        if !out.is_empty() {
            out.push(Inline::Text(" ".to_owned()));
        }
        out.extend(inlines(p)?);
    }
    Ok(tidy(out))
}

fn elements<'a, 'input>(node: Node<'a, 'input>) -> impl Iterator<Item = Node<'a, 'input>> {
    node.children().filter(Node::is_element)
}

fn named<'a, 'input>(
    node: Node<'a, 'input>,
    name: &'static str,
) -> impl Iterator<Item = Node<'a, 'input>> {
    elements(node).filter(move |child| child.tag_name().name() == name)
}

fn plain(node: Node<'_, '_>) -> String {
    squeeze(
        &node
            .descendants()
            .filter(Node::is_text)
            .filter_map(|n| n.text())
            .collect::<String>(),
    )
    .trim()
    .to_owned()
}

fn inlines(node: Node<'_, '_>) -> Result<Vec<Inline>, String> {
    let mut out = Vec::new();
    for child in node.children() {
        if child.is_text() {
            out.push(Inline::Text(child.text().unwrap_or_default().to_owned()));
            continue;
        }
        if !child.is_element() {
            continue;
        }
        out.push(match child.tag_name().name() {
            "gui" => Inline::Gui(inlines(child)?),
            "em" => Inline::Em(inlines(child)?),
            "code" => Inline::Code(plain(child)),
            "cmd" => Inline::Cmd(plain(child)),
            "file" => Inline::File(plain(child)),
            "key" => Inline::Keys(vec![plain(child)]),
            "keyseq" => Inline::Keys(named(child, "key").map(plain).collect()),
            "link" => Inline::Link {
                xref: child.attribute("xref").unwrap_or_default().to_owned(),
                text: inlines(child)?,
            },
            other => return Err(format!("the help tool doesn't know <{other}>")),
        });
    }
    Ok(tidy(out))
}

fn inline_xml(inlines: &[Inline]) -> String {
    let mut out = String::new();
    for inline in inlines {
        match inline {
            Inline::Text(text) => out.push_str(&crate::write::xml(text)),
            Inline::Gui(inner) => out.push_str(&format!("<gui>{}</gui>", inline_xml(inner))),
            Inline::Em(inner) => out.push_str(&format!("<em>{}</em>", inline_xml(inner))),
            Inline::Code(text) => {
                out.push_str(&format!("<code>{}</code>", crate::write::xml(text)))
            }
            Inline::Cmd(text) => out.push_str(&format!("<cmd>{}</cmd>", crate::write::xml(text))),
            Inline::File(text) => {
                out.push_str(&format!("<file>{}</file>", crate::write::xml(text)))
            }
            Inline::Keys(keys) if keys.len() == 1 => {
                out.push_str(&format!("<key>{}</key>", crate::write::xml(&keys[0])));
            }
            Inline::Keys(keys) => {
                out.push_str("<keyseq>");
                for key in keys {
                    out.push_str(&format!("<key>{}</key>", crate::write::xml(key)));
                }
                out.push_str("</keyseq>");
            }
            Inline::Link { xref, text } if text.is_empty() => {
                out.push_str(&format!(
                    "<link xref=\"{}\"/>",
                    crate::write::attribute(xref)
                ));
            }
            Inline::Link { xref, text } => out.push_str(&format!(
                "<link xref=\"{}\">{}</link>",
                crate::write::attribute(xref),
                inline_xml(text)
            )),
        }
    }
    out
}

// `open` + `body` + `close`, wrapped at [`WIDTH`] with each line at `indent`; no break in a tag.
fn wrapped(indent: &str, open: &str, body: &str, close: &str) -> String {
    let next = indent.to_owned();
    let mut lines: Vec<String> = Vec::new();
    let mut line = indent.to_owned();
    let mut first = true;
    for word in words_outside_tags(&format!("{open}{body}{close}")) {
        if first {
            line.push_str(&word);
            first = false;
        } else if line.chars().count() + 1 + word.chars().count() > WIDTH {
            lines.push(std::mem::replace(&mut line, format!("{next}{word}")));
        } else {
            line.push(' ');
            line.push_str(&word);
        }
    }
    lines.push(line);
    lines.join("\n") + "\n"
}

fn words_outside_tags(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ => {}
        }
        if c == ' ' && !in_tag {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
        } else {
            word.push(c);
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

pub fn write(page: &Page) -> String {
    // The header is split in the source; REUSE doesn't read it as this file's license.
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    out.push_str(concat!(
        "<!-- SPDX-",
        "FileCopyrightText: 2026 ceearrbee <hello@breve.im> -->\n"
    ));
    out.push_str(concat!(
        "<!-- SPDX-",
        "License-Identifier: AGPL-3.0-or-later -->\n"
    ));
    out.push_str(&format!(
        "<page xmlns=\"http://projectmallard.org/1.0/\"\n      type=\"{}\" id=\"{}\">\n",
        crate::write::attribute(&page.kind),
        crate::write::attribute(&page.id)
    ));
    out.push_str("  <info>\n");
    if let Some(trail) = &page.trail {
        out.push_str(&format!(
            "    <title type=\"link\" role=\"trail\">{}</title>\n",
            crate::write::xml(trail)
        ));
    }
    for (xref, group) in &page.guides {
        out.push_str(&format!(
            "    <link type=\"guide\" xref=\"{}\" group=\"{}\"/>\n",
            crate::write::attribute(xref),
            crate::write::attribute(group)
        ));
    }
    for xref in &page.seealso {
        out.push_str(&format!(
            "    <link type=\"seealso\" xref=\"{}\"/>\n",
            crate::write::attribute(xref)
        ));
    }
    out.push_str(&wrapped(
        "    ",
        "<desc>",
        &inline_xml(&page.desc),
        "</desc>",
    ));
    out.push_str("  </info>\n\n");
    out.push_str(&format!(
        "  <title>{}</title>\n",
        crate::write::xml(&page.title)
    ));
    write_blocks(&mut out, &page.body, "  ", false);
    out.push_str("</page>\n");
    out
}

fn write_blocks(out: &mut String, blocks: &[Block], indent: &str, in_section: bool) {
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 || !in_section {
            out.push('\n');
        }
        match block {
            Block::Para(inlines) => {
                out.push_str(&wrapped(indent, "<p>", &inline_xml(inlines), "</p>"))
            }
            Block::List(items) | Block::Steps(items) => {
                let tag = if matches!(block, Block::Steps(_)) {
                    "steps"
                } else {
                    "list"
                };
                out.push_str(&format!("{indent}<{tag}>\n"));
                for item in items {
                    out.push_str(&wrapped(
                        &format!("{indent}  "),
                        "<item><p>",
                        &inline_xml(item),
                        "</p></item>",
                    ));
                }
                out.push_str(&format!("{indent}</{tag}>\n"));
            }
            Block::Note(paras) => {
                out.push_str(&format!("{indent}<note>\n"));
                for para in paras {
                    out.push_str(&wrapped(
                        &format!("{indent}  "),
                        "<p>",
                        &inline_xml(para),
                        "</p>",
                    ));
                }
                out.push_str(&format!("{indent}</note>\n"));
            }
            Block::Terms(items) => {
                out.push_str(&format!("{indent}<terms>\n"));
                for (term, meaning) in items {
                    out.push_str(&format!("{indent}  <item>\n"));
                    out.push_str(&format!(
                        "{indent}    <title>{}</title>\n",
                        inline_xml(term)
                    ));
                    for para in meaning {
                        out.push_str(&wrapped(
                            &format!("{indent}    "),
                            "<p>",
                            &inline_xml(para),
                            "</p>",
                        ));
                    }
                    out.push_str(&format!("{indent}  </item>\n"));
                }
                out.push_str(&format!("{indent}</terms>\n"));
            }
            Block::Links { groups } => out.push_str(&format!(
                "{indent}<links type=\"topic\" groups=\"{}\" style=\"linklist\"/>\n",
                crate::write::attribute(groups)
            )),
            Block::Media { src, alt } => {
                out.push_str(&format!(
                    "{indent}<media type=\"image\" src=\"{}\">\n",
                    crate::write::attribute(src)
                ));
                out.push_str(&wrapped(
                    &format!("{indent}  "),
                    "<p>",
                    &crate::write::xml(alt),
                    "</p>",
                ));
                out.push_str(&format!("{indent}</media>\n"));
            }
            Block::Section { id, title, body } => {
                out.push_str(&format!(
                    "{indent}<section id=\"{}\">\n",
                    crate::write::attribute(id)
                ));
                out.push_str(&format!(
                    "{indent}  <title>{}</title>\n",
                    crate::write::xml(title)
                ));
                write_blocks(out, body, &format!("{indent}  "), true);
                out.push_str(&format!("{indent}</section>\n"));
            }
        }
    }
}

#[cfg(test)]
mod quote_tests {
    use super::super::model::{Block, Inline, Page};

    #[test]
    fn quote_escaped_only_in_attribute() {
        let page = Page {
            id: "a\"b".to_owned(),
            title: "Say \"hi\"".to_owned(),
            body: vec![Block::Para(vec![Inline::Text(
                "For example \"12 people\". Next & <".to_owned(),
            )])],
            ..Page::default()
        };
        let xml = super::write(&page);
        assert!(
            xml.contains("For example \"12 people\". Next &amp; &lt;"),
            "{xml}"
        );
        assert!(xml.contains("<title>Say \"hi\"</title>"), "{xml}");
        assert!(xml.contains("a&quot;b"), "{xml}");
        assert_eq!(super::read(&xml).unwrap(), page);
    }
}
