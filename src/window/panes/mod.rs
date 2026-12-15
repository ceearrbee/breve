//! Widget-free tree of the panes in a window. A leaf is a pane with its tabs, as record entries
//! (`reopen::encode_tab`). A node splits its area in two along a direction.

mod geometry;
pub(crate) mod record;
#[cfg(test)]
mod tests;

pub(crate) use geometry::Side;

use serde::{Deserialize, Serialize};

// The smallest and largest share of a split that one child can get.
const RATIO_MIN: f64 = 0.1;
const RATIO_MAX: f64 = 0.9;

const PLACEHOLDER: PaneId = PaneId(u32::MAX);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct PaneId(pub(crate) u32);

/// How a node arranges its two children: `Row` puts the second on the right, `Column` below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Direction {
    Row,
    Column,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Pane {
    pub(crate) id: PaneId,
    pub(crate) tabs: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) enum Node {
    Leaf(Pane),
    Split {
        direction: Direction,
        ratio: f64,
        first: Box<Node>,
        second: Box<Node>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Layout {
    root: Node,
    active: PaneId,
}

impl Layout {
    pub(crate) fn single(tabs: Vec<String>) -> Self {
        let id = PaneId(0);
        Self {
            root: Node::Leaf(Pane { id, tabs }),
            active: id,
        }
    }

    pub(crate) fn root(&self) -> &Node {
        &self.root
    }

    pub(crate) fn active(&self) -> PaneId {
        self.active
    }

    pub(crate) fn focus(&mut self, pane: PaneId) -> bool {
        let known = self.pane(pane).is_some();
        if known {
            self.active = pane;
        }
        known
    }

    pub(crate) fn panes(&self) -> Vec<&Pane> {
        let mut out = Vec::new();
        collect(&self.root, &mut out);
        out
    }

    pub(crate) fn pane(&self, id: PaneId) -> Option<&Pane> {
        self.panes().into_iter().find(|pane| pane.id == id)
    }

    pub(crate) fn pane_of(&self, entry: &str) -> Option<PaneId> {
        self.panes()
            .into_iter()
            .find(|pane| pane.tabs.iter().any(|tab| tab == entry))
            .map(|pane| pane.id)
    }

    /// The new pane is empty, comes second and gets the focus. Returns its ID.
    #[cfg(test)]
    pub(crate) fn split(&mut self, pane: PaneId, direction: Direction) -> Option<PaneId> {
        let side = match direction {
            Direction::Row => Side::Right,
            Direction::Column => Side::Down,
        };
        self.split_to(pane, side)
    }

    /// The new pane is empty and gets the focus. Returns its ID.
    pub(crate) fn split_to(&mut self, pane: PaneId, side: Side) -> Option<PaneId> {
        let new_id = self.next_id();
        let leaf = find_leaf_mut(&mut self.root, pane)?;
        let Node::Leaf(old) = std::mem::replace(leaf, Node::Leaf(Pane::empty(new_id))) else {
            return None;
        };
        let (direction, new_first) = match side {
            Side::Left => (Direction::Row, true),
            Side::Right => (Direction::Row, false),
            Side::Up => (Direction::Column, true),
            Side::Down => (Direction::Column, false),
        };
        let (old, new) = (
            Box::new(Node::Leaf(old)),
            Box::new(Node::Leaf(Pane::empty(new_id))),
        );
        let (first, second) = if new_first { (new, old) } else { (old, new) };
        *leaf = Node::Split {
            direction,
            ratio: 0.5,
            first,
            second,
        };
        self.active = new_id;
        Some(new_id)
    }

    /// Returns the tabs the pane held, or `None` for the last pane, which can't close.
    pub(crate) fn close(&mut self, pane: PaneId) -> Option<Vec<String>> {
        let tabs = remove_leaf(&mut self.root, pane)?;
        if self.active == pane {
            self.active = self.panes()[0].id;
        }
        Some(tabs)
    }

    /// Returns `false` for an entry no pane holds or a `to` that isn't in the tree.
    #[cfg(test)]
    pub(crate) fn move_tab(&mut self, entry: &str, to: PaneId) -> bool {
        let Some(from) = self.pane_of(entry) else {
            return false;
        };
        if self.pane(to).is_none() {
            return false;
        }
        if from == to {
            return true;
        }
        if let Some(Node::Leaf(source)) = find_leaf_mut(&mut self.root, from) {
            source.tabs.retain(|tab| tab != entry);
        }
        if let Some(Node::Leaf(target)) = find_leaf_mut(&mut self.root, to) {
            target.tabs.push(entry.to_owned());
        }
        true
    }

    pub(crate) fn set_tabs(&mut self, pane: PaneId, tabs: Vec<String>) -> bool {
        match find_leaf_mut(&mut self.root, pane) {
            Some(Node::Leaf(leaf)) => {
                leaf.tabs = tabs;
                true
            }
            _ => false,
        }
    }

    pub(crate) fn next_pane(&self, pane: PaneId) -> PaneId {
        let panes = self.panes();
        let index = panes.iter().position(|held| held.id == pane).unwrap_or(0);
        panes[(index + 1) % panes.len()].id
    }

    pub(crate) fn previous_pane(&self, pane: PaneId) -> PaneId {
        let panes = self.panes();
        let index = panes.iter().position(|held| held.id == pane).unwrap_or(0);
        panes[(index + panes.len() - 1) % panes.len()].id
    }

    pub(crate) fn neighbor(&self, pane: PaneId, side: Side) -> Option<PaneId> {
        geometry::neighbor(&self.root, pane, side)
    }

    pub(crate) fn top_right(&self) -> PaneId {
        geometry::top_right(&self.root).unwrap_or(self.active)
    }

    pub(crate) fn top_left(&self) -> PaneId {
        geometry::top_left(&self.root).unwrap_or(self.active)
    }

    pub(crate) fn ratios(&self) -> Vec<f64> {
        let mut out = Vec::new();
        collect_ratios(&self.root, &mut out);
        out
    }

    /// A list of another length changes nothing and returns `false`.
    pub(crate) fn set_ratios(&mut self, ratios: &[f64]) -> bool {
        if ratios.len() != self.ratios().len() {
            return false;
        }
        let mut values = ratios.iter().copied();
        write_ratios(&mut self.root, &mut values);
        true
    }

    fn next_id(&self) -> PaneId {
        let top = self.panes().iter().map(|pane| pane.id.0).max().unwrap_or(0);
        PaneId(top + 1)
    }
}

impl Pane {
    fn empty(id: PaneId) -> Self {
        Self {
            id,
            tabs: Vec::new(),
        }
    }
}

fn collect<'a>(node: &'a Node, out: &mut Vec<&'a Pane>) {
    match node {
        Node::Leaf(pane) => out.push(pane),
        Node::Split { first, second, .. } => {
            collect(first, out);
            collect(second, out);
        }
    }
}

fn collect_ratios(node: &Node, out: &mut Vec<f64>) {
    if let Node::Split {
        ratio,
        first,
        second,
        ..
    } = node
    {
        out.push(*ratio);
        collect_ratios(first, out);
        collect_ratios(second, out);
    }
}

fn write_ratios(node: &mut Node, values: &mut impl Iterator<Item = f64>) {
    if let Node::Split {
        ratio,
        first,
        second,
        ..
    } = node
    {
        if let Some(value) = values.next() {
            *ratio = clamp_ratio(value);
        }
        write_ratios(first, values);
        write_ratios(second, values);
    }
}

fn find_leaf_mut(node: &mut Node, id: PaneId) -> Option<&mut Node> {
    match node {
        Node::Leaf(pane) if pane.id == id => Some(node),
        Node::Leaf(_) => None,
        Node::Split { first, second, .. } => {
            find_leaf_mut(first, id).or_else(|| find_leaf_mut(second, id))
        }
    }
}

// A root leaf is never removed.
fn remove_leaf(node: &mut Node, id: PaneId) -> Option<Vec<String>> {
    let Node::Split { first, second, .. } = node else {
        return None;
    };
    let keep = match (first.as_ref(), second.as_ref()) {
        (Node::Leaf(pane), _) if pane.id == id => second.as_mut(),
        (_, Node::Leaf(pane)) if pane.id == id => first.as_mut(),
        _ => return remove_leaf(first, id).or_else(|| remove_leaf(second, id)),
    };
    let kept = std::mem::replace(keep, Node::Leaf(Pane::empty(PLACEHOLDER)));
    let Node::Split { first, second, .. } = std::mem::replace(node, kept) else {
        return None;
    };
    [*first, *second].into_iter().find_map(|child| match child {
        Node::Leaf(pane) if pane.id == id => Some(pane.tabs),
        _ => None,
    })
}

/// A ratio a split can use: within the bounds, and the middle for `NaN`.
pub(crate) fn clamp_ratio(ratio: f64) -> f64 {
    if ratio.is_finite() {
        ratio.clamp(RATIO_MIN, RATIO_MAX)
    } else {
        0.5
    }
}
