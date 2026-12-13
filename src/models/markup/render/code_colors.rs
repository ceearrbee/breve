//! Syntax colors for a render off the GTK thread. The worker lists the blocks, the GTK thread
//! colors them (the highlighter needs it), and the render reads this map.

use std::collections::HashMap;

use ruma_html::NodeRef;

const MAX_BLOCKS: usize = 32;

#[derive(Clone, Debug, Default)]
pub(crate) enum CodeColors {
    /// Highlight during the render, on the GTK thread.
    #[default]
    Live,
    /// Plain monospace, for a one-line preview or reply line.
    Off,
    /// Colored markup per `(language, code)` block, computed before the render.
    Given(std::sync::Arc<HashMap<(String, String), String>>),
}

impl CodeColors {
    /// Must run on the GTK thread.
    pub(crate) fn of(blocks: Vec<(String, String)>, look: super::Look) -> Self {
        let colored = blocks
            .into_iter()
            .filter_map(|(language, code)| {
                let markup = super::color_block(&language, &code, look)?;
                Some(((language, code), markup))
            })
            .collect();
        Self::Given(std::sync::Arc::new(colored))
    }
}

/// This runs on the worker, and the parse tree it builds can nest deeply.
pub(crate) fn blocks_of(html: &str) -> Vec<(String, String)> {
    let parsed = crate::support::html::parse(html);
    parsed.sanitize();
    let mut blocks = Vec::new();
    for child in parsed.children() {
        collect(&child, &mut blocks);
    }
    blocks
}

fn collect(node: &NodeRef, blocks: &mut Vec<(String, String)>) {
    if blocks.len() >= MAX_BLOCKS {
        return;
    }
    let is_pre = node
        .as_element()
        .is_some_and(|element| element.name.local.as_ref() == "pre");
    if is_pre {
        if let Some((code, language)) = super::fenced_code(node) {
            if super::super::syntax::within_cap(&code)
                && !blocks.iter().any(|(l, c)| *l == language && *c == code)
            {
                blocks.push((language, code));
            }
        }
        return;
    }
    for child in node.children() {
        collect(&child, blocks);
    }
}
