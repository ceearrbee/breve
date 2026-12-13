//! Reads one Mallard page into blocks for the manual window, for the elements `help/C/` uses.
//! An unknown inline element gives its text, and an unknown block element gives its blocks.

use std::fmt::Write as _;

use roxmltree::{Document, Node};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Block {
    Heading { id: String, text: String },
    Para(String),
    Bullet(String),
    Term { term: String, meaning: String },
    Links { group: String },
    Figure { src: String, alt: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Page {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) desc: String,
    /// Group of the index that lists this page, from its guide link.
    pub(crate) group: Option<String>,
    pub(crate) blocks: Vec<Block>,
}

impl Page {
    pub(crate) fn plain_text(&self) -> String {
        let mut text = format!("{} {}", self.title, self.desc);
        for block in &self.blocks {
            let part = match block {
                Block::Heading { text, .. } => text.clone(),
                Block::Para(markup) | Block::Bullet(markup) => strip_markup(markup),
                Block::Term { term, meaning } => {
                    format!("{} {}", strip_markup(term), strip_markup(meaning))
                }
                Block::Figure { alt, .. } => alt.clone(),
                Block::Links { .. } => String::new(),
            };
            text.push(' ');
            text.push_str(&part);
        }
        text
    }
}

/// Reads page `id` from its XML `source`, and `title_of` titles a link with no text of its own.
pub(crate) fn parse(
    id: &str,
    source: &str,
    title_of: &dyn Fn(&str) -> Option<String>,
) -> Result<Page, String> {
    let document = Document::parse(source).map_err(|error| format!("{id}: {error}"))?;
    let root = document.root_element();
    let mut page = Page {
        id: id.to_owned(),
        title: String::new(),
        desc: String::new(),
        group: None,
        blocks: Vec::new(),
    };
    for child in root.children().filter(Node::is_element) {
        match child.tag_name().name() {
            "info" => read_info(child, &mut page, title_of),
            "title" => page.title = plain(child),
            _ => read_block(child, &mut page.blocks, title_of),
        }
    }
    Ok(page)
}

fn read_info(info: Node<'_, '_>, page: &mut Page, title_of: &dyn Fn(&str) -> Option<String>) {
    for child in info.children().filter(Node::is_element) {
        match child.tag_name().name() {
            "desc" => page.desc = strip_markup(&inline(child, title_of)),
            "link" if child.attribute("type") == Some("guide") => {
                page.group = child.attribute("group").map(str::to_owned);
            }
            _ => {}
        }
    }
}

fn read_block(
    node: Node<'_, '_>,
    blocks: &mut Vec<Block>,
    title_of: &dyn Fn(&str) -> Option<String>,
) {
    match node.tag_name().name() {
        "section" => {
            let id = node.attribute("id").unwrap_or_default().to_owned();
            for child in node.children().filter(Node::is_element) {
                if child.tag_name().name() == "title" {
                    blocks.push(Block::Heading {
                        id: id.clone(),
                        text: plain(child),
                    });
                } else {
                    read_block(child, blocks, title_of);
                }
            }
        }
        "p" => blocks.push(Block::Para(inline(node, title_of))),
        "list" => {
            for item in children_named(node, "item") {
                let text: Vec<String> = children_named(item, "p")
                    .map(|p| inline(p, title_of))
                    .collect();
                blocks.push(Block::Bullet(text.join(" ")));
            }
        }
        "steps" => {
            for (number, item) in (1..).zip(children_named(node, "item")) {
                let text: Vec<String> = children_named(item, "p")
                    .map(|p| inline(p, title_of))
                    .collect();
                blocks.push(Block::Bullet(format!("{number}. {}", text.join(" "))));
            }
        }
        "terms" => {
            for item in children_named(node, "item") {
                let term = children_named(item, "title")
                    .map(|title| inline(title, title_of))
                    .next()
                    .unwrap_or_default();
                let meaning: Vec<String> = children_named(item, "p")
                    .map(|p| inline(p, title_of))
                    .collect();
                blocks.push(Block::Term {
                    term,
                    meaning: meaning.join(" "),
                });
            }
        }
        "media" => {
            if let Some(src) = node.attribute("src") {
                let alt: Vec<String> = children_named(node, "p").map(plain).collect();
                blocks.push(Block::Figure {
                    src: src.to_owned(),
                    alt: alt.join(" "),
                });
            }
        }
        "links" => {
            if let Some(group) = node.attribute("groups") {
                blocks.push(Block::Links {
                    group: group.to_owned(),
                });
            }
        }
        // Text that a page keeps out of the window, and elements that hold nothing to read.
        "title" | "desc" | "info" => {}
        // An unknown block element contributes its child blocks.
        _ => {
            for child in node.children().filter(Node::is_element) {
                read_block(child, blocks, title_of);
            }
        }
    }
}

fn children_named<'a, 'input>(
    node: Node<'a, 'input>,
    name: &'static str,
) -> impl Iterator<Item = Node<'a, 'input>> {
    node.children()
        .filter(move |child| child.is_element() && child.tag_name().name() == name)
}

fn plain(node: Node<'_, '_>) -> String {
    squeeze(
        &node
            .descendants()
            .filter(Node::is_text)
            .filter_map(|n| n.text())
            .collect::<String>(),
    )
}

pub(crate) fn inline(node: Node<'_, '_>, title_of: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    for child in node.children() {
        if let Some(text) = child.text().filter(|_| child.is_text()) {
            out.push_str(&glib::markup_escape_text(text));
            continue;
        }
        if !child.is_element() {
            continue;
        }
        let inner = inline(child, title_of);
        match child.tag_name().name() {
            "gui" => {
                let _ = write!(out, "<b>{inner}</b>");
            }
            "em" => {
                let _ = write!(out, "<i>{inner}</i>");
            }
            "code" | "cmd" | "key" => {
                let _ = write!(out, "<tt>{inner}</tt>");
            }
            "keyseq" => {
                let keys: Vec<String> = children_named(child, "key")
                    .map(|key| glib::markup_escape_text(&plain(key)).into())
                    .collect();
                let _ = write!(out, "<tt>{}</tt>", keys.join("+"));
            }
            "link" => {
                let target = child
                    .attribute("xref")
                    .or_else(|| child.attribute("href"))
                    .unwrap_or_default();
                let text = if inner.trim().is_empty() {
                    glib::markup_escape_text(&title_of(target).unwrap_or_else(|| target.to_owned()))
                        .into()
                } else {
                    inner
                };
                let _ = write!(
                    out,
                    "<a href=\"{}\">{text}</a>",
                    glib::markup_escape_text(target)
                );
            }
            _ => out.push_str(&inner),
        }
    }
    squeeze(&out)
}

fn squeeze(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn strip_markup(markup: &str) -> String {
    let mut out = String::with_capacity(markup.len());
    let mut in_tag = false;
    for c in markup.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stripped_markup_reads_entities_back() {
        let text = r#"Tom's <b> & "quotes""#;
        assert_eq!(
            strip_markup(&format!("<b>{}</b>", glib::markup_escape_text(text))),
            text
        );
    }

    const PAGE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<page xmlns="http://projectmallard.org/1.0/" type="topic" id="demo">
  <info>
    <link type="guide" xref="index" group="daily"/>
    <desc>A page for the test.</desc>
  </info>
  <title>Demo</title>
  <p>Press <keyseq><key>Ctrl</key><key>K</key></keyseq> and select
  <gui>Open</gui>. See <link xref="other"/> &amp; <link xref="other#part">this</link>.</p>
  <section id="part">
    <title>A part</title>
    <list><item><p>One <code>a&lt;b</code>.</p></item></list>
    <terms><item><title><gui>Room</gui></title><p>A group.</p></item></terms>
    <links type="topic" groups="first" style="linklist"/>
    <media type="image" src="figures/demo.png"><p>A demo
    picture.</p></media>
  </section>
</page>"#;

    fn titles(target: &str) -> Option<String> {
        match target {
            "other" => Some("Other page".to_owned()),
            "other#part" => Some("A part".to_owned()),
            _ => None,
        }
    }

    #[test]
    fn numbered_steps_become_bullets() {
        let source = r#"<page xmlns="http://projectmallard.org/1.0/" id="d"><title>T</title>
    <steps><item><p>Right-click a tab.</p></item><item><p>Select <gui>Split Right</gui>.</p></item></steps></page>"#;
        let page = parse("d", source, &titles).expect("parses");
        assert_eq!(
            page.blocks,
            vec![
                Block::Bullet("1. Right-click a tab.".into()),
                Block::Bullet("2. Select <b>Split Right</b>.".into())
            ]
        );
    }

    #[test]
    fn split_steps_reach_manual() {
        let page = crate::manual::pages::find("conversations").expect("the page");
        assert!(page.plain_text().contains("Right-click a tab"));
    }

    #[test]
    fn page_reads_title_desc_group() {
        let page = parse("demo", PAGE, &titles).expect("parses");
        assert_eq!(page.title, "Demo");
        assert_eq!(page.desc, "A page for the test.");
        assert_eq!(page.group.as_deref(), Some("daily"));
    }

    #[test]
    fn inline_elements_become_markup() {
        let page = parse("demo", PAGE, &titles).expect("parses");
        let Block::Para(markup) = &page.blocks[0] else {
            panic!("a paragraph comes first");
        };
        assert!(markup.contains("<tt>Ctrl+K</tt>"), "{markup}");
        assert!(markup.contains("<b>Open</b>"), "{markup}");
        assert!(
            markup.contains("<a href=\"other\">Other page</a>"),
            "{markup}"
        );
        assert!(
            markup.contains("<a href=\"other#part\">this</a>"),
            "{markup}"
        );
        assert!(markup.contains("&amp;"), "{markup}");
    }

    #[test]
    fn section_gives_heading_then_blocks() {
        let page = parse("demo", PAGE, &titles).expect("parses");
        assert_eq!(
            page.blocks[1],
            Block::Heading {
                id: "part".into(),
                text: "A part".into()
            }
        );
        assert_eq!(page.blocks[2], Block::Bullet("One <tt>a&lt;b</tt>.".into()));
        assert_eq!(
            page.blocks[3],
            Block::Term {
                term: "<b>Room</b>".into(),
                meaning: "A group.".into()
            }
        );
        assert_eq!(
            page.blocks[4],
            Block::Links {
                group: "first".into()
            }
        );
    }

    #[test]
    fn figure_gives_path_and_alt() {
        let page = parse("demo", PAGE, &titles).expect("parses");
        assert_eq!(
            page.blocks[5],
            Block::Figure {
                src: "figures/demo.png".into(),
                alt: "A demo picture.".into()
            }
        );
        assert!(page.plain_text().contains("A demo picture."));
    }

    #[test]
    fn plain_text_drops_markup() {
        let page = parse("demo", PAGE, &titles).expect("parses");
        let text = page.plain_text();
        assert!(text.contains("Ctrl+K"));
        assert!(text.contains("a<b"));
        assert!(!text.contains("<tt>"));
    }

    #[test]
    fn broken_xml_is_error() {
        assert!(parse("bad", "<page><p>", &titles).is_err());
    }
}
