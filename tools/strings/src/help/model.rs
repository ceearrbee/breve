// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! One help page as data between its Mallard and Markdown files, limited to the Mallard that `help/C/` uses.
//! Both readers produce it and both writers take it; a page then round-trips with nothing lost.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inline {
    Text(String),
    /// The name of a control: `<gui>`, Markdown `**…**`.
    Gui(Vec<Inline>),
    Em(Vec<Inline>),
    Code(String),
    Cmd(String),
    File(String),
    /// Keys pressed together: `<keyseq>` or one `<key>`, Markdown
    /// `<kbd>Ctrl+K</kbd>`.
    Keys(Vec<String>),
    /// `<link xref>`, Markdown `[text](target)`. No text takes the title of
    /// the target.
    Link {
        xref: String,
        text: Vec<Inline>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Para(Vec<Inline>),
    List(Vec<Vec<Inline>>),
    Steps(Vec<Vec<Inline>>),
    /// The paragraphs of a `<note>`, Markdown `> …` with one line for each.
    Note(Vec<Vec<Inline>>),
    Terms(Vec<(Vec<Inline>, Vec<Vec<Inline>>)>),
    /// A list of the pages of `groups`, which the index uses.
    Links {
        groups: String,
    },
    /// An image: `<media type="image">` with its alt text as a child `<p>`, Markdown `![alt](src)`.
    Media {
        src: String,
        alt: String,
    },
    Section {
        id: String,
        title: String,
        body: Vec<Block>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Page {
    pub id: String,
    pub kind: String,
    /// The guides that list this page, as the guide and the group.
    pub guides: Vec<(String, String)>,
    pub seealso: Vec<String>,
    /// The short title that a trail of links shows, where the page has one.
    pub trail: Option<String>,
    pub desc: Vec<Inline>,
    pub title: String,
    pub body: Vec<Block>,
}

/// `text` with each run of white space made one space. A space at either end stays, since it
/// separates this text from the element beside it.
pub fn squeeze(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            if !space {
                out.push(' ');
            }
            space = true;
        } else {
            out.push(c);
            space = false;
        }
    }
    out
}

/// `inlines` with adjacent texts joined and white space at both ends trimmed; two readers
/// that split a text at different places then agree.
pub fn tidy(inlines: Vec<Inline>) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::new();
    for inline in inlines {
        let inline = match inline {
            Inline::Gui(inner) => Inline::Gui(tidy(inner)),
            Inline::Em(inner) => Inline::Em(tidy(inner)),
            Inline::Link { xref, text } => Inline::Link {
                xref,
                text: tidy(text),
            },
            other => other,
        };
        match (out.last_mut(), inline) {
            (Some(Inline::Text(before)), Inline::Text(text)) => {
                before.push_str(&text);
                *before = squeeze(before);
            }
            (_, Inline::Text(text)) => out.push(Inline::Text(squeeze(&text))),
            (_, other) => out.push(other),
        }
    }
    trim_ends(&mut out);
    out.retain(|inline| !matches!(inline, Inline::Text(text) if text.is_empty()));
    out
}

fn trim_ends(inlines: &mut [Inline]) {
    if let Some(Inline::Text(first)) = inlines.first_mut() {
        *first = first.trim_start().to_owned();
    }
    if let Some(Inline::Text(last)) = inlines.last_mut() {
        *last = last.trim_end().to_owned();
    }
}
