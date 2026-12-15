use super::record::restore;
use super::{Direction, Layout, Node, PaneId, Side};

fn ids(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

fn tabs_of(layout: &Layout, pane: PaneId) -> Vec<String> {
    layout
        .pane(pane)
        .map(|pane| pane.tabs.clone())
        .unwrap_or_default()
}

// A on the left, B at the top right and C at the bottom right.
fn three() -> (Layout, PaneId, PaneId, PaneId) {
    let mut layout = Layout::single(ids(&["!a"]));
    let a = layout.active();
    let b = layout.split(a, Direction::Row).expect("split a");
    let c = layout.split(b, Direction::Column).expect("split b");
    (layout, a, b, c)
}

#[test]
fn split_focuses_new_empty_pane() {
    let mut layout = Layout::single(ids(&["!a", "!b"]));
    let first = layout.active();
    let second = layout.split(first, Direction::Row).expect("split");

    assert_ne!(first, second);
    assert_eq!(layout.active(), second);
    let order: Vec<PaneId> = layout.panes().iter().map(|pane| pane.id).collect();
    assert_eq!(order, vec![first, second]);
    assert_eq!(tabs_of(&layout, first), ids(&["!a", "!b"]));
    assert!(tabs_of(&layout, second).is_empty());
}

#[test]
fn split_of_unknown_pane_is_noop() {
    let mut layout = Layout::single(ids(&["!a"]));
    let before = layout.clone();
    assert_eq!(layout.split(PaneId(42), Direction::Column), None);
    assert_eq!(layout, before);
}

#[test]
fn last_pane_does_not_close() {
    let mut layout = Layout::single(ids(&["!a"]));
    let only = layout.active();
    assert_eq!(layout.close(only), None);
    assert_eq!(tabs_of(&layout, only), ids(&["!a"]));
}

#[test]
fn closed_pane_returns_tabs() {
    let mut layout = Layout::single(ids(&["!a"]));
    let first = layout.active();
    let second = layout.split(first, Direction::Row).expect("split");
    layout.set_tabs(second, ids(&["!b"]));

    assert_eq!(layout.close(second), Some(ids(&["!b"])));
    assert_eq!(layout.root(), &Layout::single(ids(&["!a"])).root().clone());
    assert_eq!(layout.active(), first, "focus on remaining pane");
}

#[test]
fn closing_pane_moves_sibling_up() {
    let (mut layout, a, b, c) = three();
    layout.set_tabs(b, ids(&["!b"]));

    assert_eq!(layout.close(a), Some(ids(&["!a"])));
    let Node::Split {
        direction,
        first,
        second,
        ..
    } = layout.root()
    else {
        panic!("the node of B and C is now the root");
    };
    assert_eq!(*direction, Direction::Column);
    assert!(matches!(first.as_ref(), Node::Leaf(pane) if pane.id == b));
    assert!(matches!(second.as_ref(), Node::Leaf(pane) if pane.id == c));
}

#[test]
fn nested_close_preserves_other_branch() {
    let (mut layout, a, b, c) = three();
    assert_eq!(layout.close(c), Some(Vec::new()));
    let order: Vec<PaneId> = layout.panes().iter().map(|pane| pane.id).collect();
    assert_eq!(order, vec![a, b]);
    assert_eq!(layout.close(PaneId(99)), None, "an unknown pane");
}

#[test]
fn tab_move_appends_to_pane() {
    let (mut layout, a, b, _) = three();
    layout.set_tabs(a, ids(&["!a", "!x"]));
    layout.set_tabs(b, ids(&["!b"]));

    assert!(layout.move_tab("!a", b));
    assert_eq!(tabs_of(&layout, a), ids(&["!x"]));
    assert_eq!(tabs_of(&layout, b), ids(&["!b", "!a"]));
    assert!(layout.move_tab("!a", b), "own-pane move is no-op");
    assert_eq!(tabs_of(&layout, b), ids(&["!b", "!a"]));
    assert!(!layout.move_tab("!gone", a));
    assert!(!layout.move_tab("!x", PaneId(99)));
    assert_eq!(tabs_of(&layout, a), ids(&["!x"]));
}

#[test]
fn neighbor_is_pane_touching_side() {
    let (layout, a, b, c) = three();
    assert_eq!(
        layout.neighbor(a, Side::Right),
        Some(b),
        "longest edge, then first"
    );
    assert_eq!(layout.neighbor(b, Side::Left), Some(a));
    assert_eq!(layout.neighbor(c, Side::Left), Some(a));
    assert_eq!(layout.neighbor(b, Side::Down), Some(c));
    assert_eq!(layout.neighbor(c, Side::Up), Some(b));
}

#[test]
fn no_neighbor_at_window_edge() {
    let (layout, a, b, c) = three();
    assert_eq!(layout.neighbor(a, Side::Left), None);
    assert_eq!(layout.neighbor(a, Side::Up), None);
    assert_eq!(layout.neighbor(a, Side::Down), None);
    assert_eq!(layout.neighbor(b, Side::Right), None);
    assert_eq!(layout.neighbor(b, Side::Up), None);
    assert_eq!(layout.neighbor(c, Side::Down), None);
    assert_eq!(layout.neighbor(PaneId(99), Side::Right), None);
    let single = Layout::single(Vec::new());
    assert_eq!(single.neighbor(single.active(), Side::Right), None);
}

#[test]
fn next_pane_wraps_reading_order() {
    let (layout, a, b, c) = three();
    assert_eq!(layout.next_pane(a), b);
    assert_eq!(layout.next_pane(b), c);
    assert_eq!(layout.next_pane(c), a);
    let single = Layout::single(Vec::new());
    assert_eq!(single.next_pane(single.active()), single.active());
}

#[test]
fn focus_only_moves_to_panes() {
    let (mut layout, a, _, _) = three();
    assert!(layout.focus(a));
    assert!(!layout.focus(PaneId(99)));
    assert_eq!(layout.active(), a);
}

#[test]
fn layout_reads_back_from_record() {
    let (mut layout, a, b, c) = three();
    layout.set_tabs(b, ids(&["!b"]));
    layout.set_tabs(c, ids(&["!c|$root"]));
    layout.focus(a);
    let flat = ids(&["!a", "!b", "!c|$root"]);

    assert_eq!(restore(&flat, Some(&layout.to_record())), layout);
}

#[test]
fn old_flat_record_restores_pane() {
    let flat = ids(&["!a", "!b"]);
    assert_eq!(restore(&flat, None), Layout::single(flat.clone()));
    assert_eq!(restore(&flat, Some("")), Layout::single(flat.clone()));
    assert_eq!(
        restore(&flat, Some("{not a layout")),
        Layout::single(flat.clone())
    );
    assert_eq!(restore(&[], None), Layout::single(Vec::new()));
}

#[test]
fn flat_list_decides_open_entries() {
    let (mut layout, a, b, c) = three();
    layout.set_tabs(a, ids(&["!a", "!dropped"]));
    layout.set_tabs(b, ids(&["!b", "!a"]));
    layout.focus(c);
    let flat = ids(&["!a", "!b", "!new"]);

    let restored = restore(&flat, Some(&layout.to_record()));
    assert_eq!(tabs_of(&restored, a), ids(&["!a"]), "the cap dropped one");
    assert_eq!(tabs_of(&restored, b), ids(&["!b"]), "entry in one pane");
    assert_eq!(
        tabs_of(&restored, c),
        ids(&["!new"]),
        "active pane gets new"
    );
}

#[test]
fn damaged_layout_record_made_safe() {
    let flat = ids(&["!a"]);
    let twins = r#"{"root":{"Split":{"direction":"Row","ratio":0.5,
        "first":{"Leaf":{"id":1,"tabs":["!a"]}},"second":{"Leaf":{"id":1,"tabs":[]}}}},"active":1}"#;
    assert_eq!(restore(&flat, Some(twins)), Layout::single(flat.clone()));

    let wild = r#"{"root":{"Split":{"direction":"Column","ratio":7.0,
        "first":{"Leaf":{"id":1,"tabs":[]}},"second":{"Leaf":{"id":2,"tabs":[]}}}},"active":9}"#;
    let restored = restore(&flat, Some(wild));
    assert_eq!(restored.active(), PaneId(1), "unknown focus uses first");
    assert_eq!(tabs_of(&restored, PaneId(1)), ids(&["!a"]));
    let Node::Split { ratio, .. } = restored.root() else {
        panic!("the split stays");
    };
    assert!((*ratio - 0.9).abs() < 1e-9, "the ratio is bounded");
}

#[test]
fn split_left_up_new_first() {
    let mut layout = Layout::single(ids(&["!a"]));
    let old = layout.active();
    let left = layout.split_to(old, Side::Left).expect("split left");
    assert_eq!(layout.active(), left);
    let order: Vec<PaneId> = layout.panes().iter().map(|pane| pane.id).collect();
    assert_eq!(order, vec![left, old]);
    assert_eq!(layout.neighbor(left, Side::Right), Some(old));

    let up = layout.split_to(old, Side::Up).expect("split up");
    assert_eq!(layout.neighbor(up, Side::Down), Some(old));
    assert_eq!(layout.neighbor(old, Side::Left), Some(left));
}

#[test]
fn split_right_down_new_second() {
    let mut layout = Layout::single(ids(&["!a"]));
    let old = layout.active();
    let right = layout.split_to(old, Side::Right).expect("split right");
    assert_eq!(layout.neighbor(old, Side::Right), Some(right));
    let below = layout.split_to(right, Side::Down).expect("split down");
    assert_eq!(layout.neighbor(right, Side::Down), Some(below));
    assert_eq!(
        layout.split_to(PaneId(99), Side::Left),
        None,
        "unknown pane"
    );
}

#[test]
fn previous_pane_wraps_reading_order() {
    let (layout, a, b, c) = three();
    assert_eq!(layout.previous_pane(a), c);
    assert_eq!(layout.previous_pane(c), b);
    assert_eq!(layout.previous_pane(b), a);
    let single = Layout::single(Vec::new());
    assert_eq!(single.previous_pane(single.active()), single.active());
}

#[test]
fn ratios_read_write_split_order() {
    let (mut layout, ..) = three();
    assert_eq!(layout.ratios(), vec![0.5, 0.5]);
    assert!(layout.set_ratios(&[0.3, 2.0]));
    assert_eq!(layout.ratios(), vec![0.3, 0.9], "ratio stays in bounds");
    assert!(!layout.set_ratios(&[0.4]), "count mismatch ignored");
    assert_eq!(layout.ratios(), vec![0.3, 0.9]);
    assert!(Layout::single(Vec::new()).ratios().is_empty());
}

#[test]
fn top_right_pane_is_corner() {
    let (layout, _, b, _) = three();
    assert_eq!(layout.top_right(), b);
    let single = Layout::single(Vec::new());
    assert_eq!(single.top_right(), single.active());
    let mut stacked = Layout::single(Vec::new());
    let top = stacked.active();
    stacked.split(top, Direction::Column);
    assert_eq!(stacked.top_right(), top);
}

#[test]
fn top_left_pane_is_corner() {
    let mut row = Layout::single(Vec::new());
    let first = row.active();
    row.split(first, Direction::Row);
    assert_eq!(row.top_left(), first);
    assert_ne!(row.top_right(), first);
    let mut stacked = Layout::single(Vec::new());
    let top = stacked.active();
    stacked.split(top, Direction::Column);
    assert_eq!(stacked.top_left(), top);
}

#[test]
fn split_record_round_trips() {
    let mut layout = Layout::single(ids(&["!a", "!b"]));
    assert_eq!(layout.split_record(), None, "empty record, one pane");
    let first = layout.active();
    let second = layout.split(first, Direction::Row).expect("split");
    assert!(layout.move_tab("!b", second));
    let text = layout.split_record().expect("a split is recorded");
    assert_eq!(restore(&ids(&["!a", "!b"]), Some(&text)), layout);
}

#[test]
fn tabless_plan_keeps_shape_focus() {
    let (layout, a, b, c) = three();
    let plan = layout.without_tabs();
    assert_eq!(plan.active(), layout.active());
    assert_eq!(plan.ratios(), layout.ratios());
    for pane in [a, b, c] {
        assert!(tabs_of(&plan, pane).is_empty());
    }
}
