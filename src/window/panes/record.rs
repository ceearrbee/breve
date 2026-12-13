//! The layout in the `open-rooms` record. The flat list of entries is the source of truth for what
//! opens. The layout only says where each entry goes.

use std::collections::HashSet;

use super::{clamp_ratio, Layout, Node};

impl Layout {
    pub(crate) fn to_record(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// The text for the record, or `None` for one pane: an empty record is one pane.
    pub(crate) fn split_record(&self) -> Option<String> {
        (self.panes().len() > 1).then(|| self.to_record())
    }

    pub(crate) fn without_tabs(&self) -> Self {
        let mut empty = self.clone();
        for id in self.panes().iter().map(|pane| pane.id) {
            empty.set_tabs(id, Vec::new());
        }
        empty
    }
}

/// The layout for the entries of `flat`, from the recorded `layout` text. An old record has no
/// layout, and text that fails to parse counts as none. Both read as one pane. A layout entry
/// missing from `flat` is dropped, and an entry of `flat` that no pane names goes to the active
/// pane.
pub(crate) fn restore(flat: &[String], layout: Option<&str>) -> Layout {
    let parsed = layout
        .filter(|text| !text.is_empty())
        .and_then(|text| serde_json::from_str::<Layout>(text).ok())
        .filter(ids_are_unique);
    let Some(mut layout) = parsed else {
        return Layout::single(flat.to_vec());
    };
    let wanted: HashSet<&str> = flat.iter().map(String::as_str).collect();
    let mut seen: HashSet<String> = HashSet::new();
    trim(&mut layout.root, &wanted, &mut seen);
    if layout.pane(layout.active).is_none() {
        layout.active = layout.panes()[0].id;
    }
    let active = layout.active;
    let missing: Vec<String> = flat
        .iter()
        .filter(|entry| !seen.contains(*entry))
        .cloned()
        .collect();
    if let Some(Node::Leaf(pane)) = super::find_leaf_mut(&mut layout.root, active) {
        pane.tabs.extend(missing);
    }
    layout
}

fn trim(node: &mut Node, wanted: &HashSet<&str>, seen: &mut HashSet<String>) {
    match node {
        Node::Leaf(pane) => pane
            .tabs
            .retain(|tab| wanted.contains(tab.as_str()) && seen.insert(tab.clone())),
        Node::Split {
            ratio,
            first,
            second,
            ..
        } => {
            *ratio = clamp_ratio(*ratio);
            trim(first, wanted, seen);
            trim(second, wanted, seen);
        }
    }
}

// Two panes with the same ID make every operation ambiguous.
fn ids_are_unique(layout: &Layout) -> bool {
    let panes = layout.panes();
    let ids: HashSet<_> = panes.iter().map(|pane| pane.id).collect();
    ids.len() == panes.len() && !ids.contains(&super::PLACEHOLDER)
}
