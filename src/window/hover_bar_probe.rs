//! Probe that draws the timeline's hover bar on the real window, over a one-line message with
//! seen-by avatars and on the top row of the view.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::screenshots::{let_the_pane_fill, prepare, sample_room, window_with, Pane, SIZE};
use crate::appearance::figures::{settle, shoot};
use crate::chat::ChatRow;

// Timeline rows in `window`, top to bottom.
fn rows(window: &impl IsA<gtk::Widget>) -> Vec<ChatRow> {
    let mut rows = Vec::new();
    let mut stack = vec![window.clone().upcast::<gtk::Widget>()];
    while let Some(widget) = stack.pop() {
        if let Some(row) = widget.downcast_ref::<ChatRow>() {
            if row.is_mapped() && row.imp().message_box.get_visible() {
                rows.push(row.clone());
            }
            continue;
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            stack.push(current.clone());
            child = current.next_sibling();
        }
    }
    let top = |row: &ChatRow| {
        row.compute_point(window, &gtk::graphene::Point::new(0.0, 0.0))
            .map_or(0.0, |point| point.y())
    };
    rows.sort_by(|a, b| top(a).total_cmp(&top(b)));
    rows
}

fn hover(row: &ChatRow) {
    row.imp().hovered.set(true);
    row.update_actions();
    settle();
}

// Run with `GSETTINGS_SCHEMA_DIR=_build/data BREVE_FIGURE_DIR=<folder> cargo nextest run
// --all-features --run-ignored only -E 'test(hover_bar_probe)'`.
#[test]
#[ignore = "draws PNG files of the hover bar"]
fn hover_bar_probe() {
    skip_without_gtk!();
    let directory =
        std::env::var("BREVE_FIGURE_DIR").unwrap_or_else(|_| "target/figures/hover-bar".to_owned());
    std::fs::create_dir_all(&directory).expect("the folder of the figures");
    prepare();
    let (_server, room) = sample_room();
    // The row to hover, as a percent of the way down the view.
    for (name, percent) in [("middle", 60), ("top", 0)] {
        let window = window_with(&Pane::Rooms(std::slice::from_ref(&room)), None, SIZE);
        let_the_pane_fill();
        let rows = rows(&window);
        assert!(!rows.is_empty(), "the log shows rows");
        let at = (rows.len() - 1) * percent / 100;
        let row = &rows[at];
        row.rebuild_receipts(&[
            "@priya:localhost".to_owned(),
            "@sam:localhost".to_owned(),
            "@mia:localhost".to_owned(),
            "@ana:localhost".to_owned(),
        ]);
        if at > 0 {
            rows[at - 1].rebuild_receipts(&["@sam:localhost".to_owned()]);
        }
        hover(row);
        shoot(
            window.upcast_ref(),
            &format!("{directory}/hover-bar-{name}.png"),
        );
        window.destroy();
    }
}
