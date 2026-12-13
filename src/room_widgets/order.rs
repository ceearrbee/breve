//! Row order is pinned widgets first, in layout order, then the others by name. Element shows at
//! most [`MAX_PINNED`] at the top and moves the rest to the side, and this list does the same.

use crate::matrix::{RoomWidget, WidgetLayout};

pub(super) const MAX_PINNED: usize = 3;

pub(super) fn can_pin_more(pinned: usize) -> bool {
    pinned < MAX_PINNED
}

/// Each with whether it is pinned. Only the first [`MAX_PINNED`] by index count as pinned.
pub(super) fn ordered(widgets: &[RoomWidget], layout: &WidgetLayout) -> Vec<(RoomWidget, bool)> {
    let top = layout.top();
    let mut pinned: Vec<(usize, RoomWidget)> = Vec::new();
    let mut rest: Vec<RoomWidget> = Vec::new();
    for widget in widgets {
        match top.iter().position(|id| *id == widget.state_key) {
            Some(at) => pinned.push((at, widget.clone())),
            None => rest.push(widget.clone()),
        }
    }
    pinned.sort_by_key(|(at, _)| *at);
    if pinned.len() > MAX_PINNED {
        rest.extend(pinned.split_off(MAX_PINNED).into_iter().map(|(_, w)| w));
    }
    rest.sort_by_cached_key(|widget| widget.name.to_lowercase());
    pinned
        .into_iter()
        .map(|(_, widget)| (widget, true))
        .chain(rest.into_iter().map(|widget| (widget, false)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn widget(id: &str, name: &str) -> RoomWidget {
        let mut widget = super::super::test_widget("https://w.example.org/", name, "m.custom");
        widget.state_key = id.to_owned();
        widget
    }

    fn layout(content: &serde_json::Value) -> WidgetLayout {
        WidgetLayout::parse(content)
    }

    fn names(rows: &[(RoomWidget, bool)]) -> Vec<(&str, bool)> {
        rows.iter()
            .map(|(widget, pinned)| (widget.name.as_str(), *pinned))
            .collect()
    }

    #[test]
    fn no_layout_sorts_by_name() {
        let rows = ordered(
            &[
                widget("a", "board"),
                widget("b", "Agenda"),
                widget("c", "call"),
            ],
            &WidgetLayout::default(),
        );
        assert_eq!(
            names(&rows),
            [("Agenda", false), ("board", false), ("call", false)]
        );
    }

    #[test]
    fn pinned_sort_by_index_first() {
        let rows = ordered(
            &[
                widget("a", "Agenda"),
                widget("b", "Board"),
                widget("c", "Call"),
            ],
            &layout(&serde_json::json!({ "widgets": {
                "c": { "container": "top", "index": 0 },
                "b": { "container": "top", "index": 1 },
                "a": { "container": "right", "index": 0 },
            }})),
        );
        assert_eq!(
            names(&rows),
            [("Call", true), ("Board", true), ("Agenda", false)]
        );
    }

    #[test]
    fn orphan_layout_adds_no_row() {
        let rows = ordered(
            &[widget("a", "Agenda")],
            &layout(&serde_json::json!({ "widgets": {
                "gone": { "container": "top", "index": 0 },
            }})),
        );
        assert_eq!(names(&rows), [("Agenda", false)]);
    }

    #[test]
    fn only_first_three_indexes_pinned() {
        let rows = ordered(
            &[
                widget("a", "Agenda"),
                widget("b", "Board"),
                widget("c", "Call"),
                widget("d", "Docs"),
            ],
            &layout(&serde_json::json!({ "widgets": {
                "a": { "container": "top", "index": 3 },
                "b": { "container": "top", "index": 2 },
                "c": { "container": "top", "index": 1 },
                "d": { "container": "top", "index": 0 },
            }})),
        );
        assert_eq!(
            names(&rows),
            [
                ("Docs", true),
                ("Call", true),
                ("Board", true),
                ("Agenda", false)
            ]
        );
    }

    #[test]
    fn fourth_pin_is_not_offered() {
        assert!(can_pin_more(0));
        assert!(can_pin_more(MAX_PINNED - 1));
        assert!(!can_pin_more(MAX_PINNED));
        assert!(!can_pin_more(MAX_PINNED + 2));
    }
}
