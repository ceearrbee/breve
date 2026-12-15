//! Each pane's position in a unit square, used to move the focus to a neighboring pane.

use super::{Direction, Node, PaneId};

// Tolerance for comparing sums of ratios.
const EPSILON: f64 = 1e-9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug)]
struct Area {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

fn areas(node: &Node, area: Area, out: &mut Vec<(PaneId, Area)>) {
    match node {
        Node::Leaf(pane) => out.push((pane.id, area)),
        Node::Split {
            direction,
            ratio,
            first,
            second,
        } => {
            let ratio = super::clamp_ratio(*ratio);
            let (a, b) = match direction {
                Direction::Row => {
                    let cut = area.x0 + (area.x1 - area.x0) * ratio;
                    (Area { x1: cut, ..area }, Area { x0: cut, ..area })
                }
                Direction::Column => {
                    let cut = area.y0 + (area.y1 - area.y0) * ratio;
                    (Area { y1: cut, ..area }, Area { y0: cut, ..area })
                }
            };
            areas(first, a, out);
            areas(second, b, out);
        }
    }
}

fn overlap(a0: f64, a1: f64, b0: f64, b1: f64) -> f64 {
    (a1.min(b1) - a0.max(b0)).max(0.0)
}

const UNIT: Area = Area {
    x0: 0.0,
    y0: 0.0,
    x1: 1.0,
    y1: 1.0,
};

pub(super) fn top_right(root: &Node) -> Option<PaneId> {
    let mut all = Vec::new();
    areas(root, UNIT, &mut all);
    all.iter()
        .find(|(_, area)| (area.x1 - 1.0).abs() < EPSILON && area.y0.abs() < EPSILON)
        .map(|(id, _)| *id)
}

pub(super) fn top_left(root: &Node) -> Option<PaneId> {
    let mut all = Vec::new();
    areas(root, UNIT, &mut all);
    all.iter()
        .find(|(_, area)| area.x0.abs() < EPSILON && area.y0.abs() < EPSILON)
        .map(|(id, _)| *id)
}

/// The pane that touches `pane` on `side`. If more than one does, the one that shares the longest
/// edge wins, then the first in reading order.
pub(super) fn neighbor(root: &Node, pane: PaneId, side: Side) -> Option<PaneId> {
    let mut all = Vec::new();
    areas(root, UNIT, &mut all);
    let (_, from) = *all.iter().find(|(id, _)| *id == pane)?;
    let mut best: Option<(PaneId, f64)> = None;
    for (id, to) in &all {
        let (touches, shared) = match side {
            Side::Right => (
                (to.x0 - from.x1).abs() < EPSILON,
                overlap(from.y0, from.y1, to.y0, to.y1),
            ),
            Side::Left => (
                (to.x1 - from.x0).abs() < EPSILON,
                overlap(from.y0, from.y1, to.y0, to.y1),
            ),
            Side::Down => (
                (to.y0 - from.y1).abs() < EPSILON,
                overlap(from.x0, from.x1, to.x0, to.x1),
            ),
            Side::Up => (
                (to.y1 - from.y0).abs() < EPSILON,
                overlap(from.x0, from.x1, to.x0, to.x1),
            ),
        };
        if touches && shared > EPSILON && best.is_none_or(|(_, held)| shared > held + EPSILON) {
            best = Some((*id, shared));
        }
    }
    best.map(|(id, _)| id)
}
