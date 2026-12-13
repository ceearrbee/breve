//! Split panes of a real main window, with rooms that have no client.

use adw::prelude::*;

use super::super::panes::{record::restore, Layout, Side};
use super::MatrixClientWindow;
use crate::chat_window::Raise;
use crate::models::RoomObject;

fn room(id: &str) -> RoomObject {
    crate::test_support::room_object(id, id)
}

fn ids(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

fn window_with(rooms: &[&str]) -> MatrixClientWindow {
    let app = crate::test_support::test_app();
    let window = MatrixClientWindow::new(&app);
    for id in rooms {
        window.open_room_embedded(&room(id), Raise::Now);
    }
    window
}

fn tabs(window: &MatrixClientWindow) -> Vec<Vec<String>> {
    window
        .all_panes()
        .iter()
        .map(|parts| crate::chat_window::open_record_entries_in(&parts.view))
        .collect()
}

#[test]
fn split_moves_tab_to_pane() {
    skip_without_gtk!();
    let window = window_with(&["!a:example.org", "!b:example.org"]);
    window.split_active(Side::Right);

    assert_eq!(window.pane_count(), 2);
    assert_eq!(
        tabs(&window),
        vec![ids(&["!a:example.org"]), ids(&["!b:example.org"])]
    );
    assert_eq!(window.selected_room_id().as_deref(), Some("!b:example.org"));
    assert_eq!(
        window.open_room_ids(),
        ids(&["!a:example.org", "!b:example.org"]),
        "open rooms span panes"
    );
}

#[test]
fn single_tab_pane_no_split() {
    skip_without_gtk!();
    let window = window_with(&["!a:example.org"]);
    window.split_active(Side::Down);
    assert_eq!(window.pane_count(), 1, "only pane keeps tab");
}

#[test]
fn only_focused_pane_has_keys() {
    skip_without_gtk!();
    let window = window_with(&["!a:example.org", "!b:example.org"]);
    window.split_active(Side::Right);
    let panes = window.all_panes();
    assert_eq!(
        panes[1].view.shortcuts(),
        adw::TabViewShortcuts::ALL_SHORTCUTS
    );
    assert_eq!(panes[0].view.shortcuts(), adw::TabViewShortcuts::NONE);
    assert!(panes[1].overview.has_css_class("pane-active"));

    for parts in &panes {
        assert!(
            parts
                .overview
                .has_css_class(crate::support::regions::REGION),
            "F6 reaches each pane"
        );
    }

    window.focus_pane(panes[0].id);
    assert_eq!(
        panes[0].view.shortcuts(),
        adw::TabViewShortcuts::ALL_SHORTCUTS
    );
    assert_eq!(panes[1].view.shortcuts(), adw::TabViewShortcuts::NONE);
    assert_eq!(window.selected_room_id().as_deref(), Some("!a:example.org"));
}

#[test]
fn held_room_raised_not_reopened() {
    skip_without_gtk!();
    let window = window_with(&["!a:example.org", "!b:example.org"]);
    window.split_active(Side::Right);
    let first = window.all_panes()[0].id;
    window.focus_pane(first);

    window.open_room_embedded(&room("!b:example.org"), Raise::Now);
    assert_eq!(
        tabs(&window),
        vec![ids(&["!a:example.org"]), ids(&["!b:example.org"])]
    );
    assert_eq!(window.selected_room_id().as_deref(), Some("!b:example.org"));

    window.open_room_embedded(&room("!c:example.org"), Raise::Now);
    assert_eq!(
        tabs(&window),
        vec![
            ids(&["!a:example.org"]),
            ids(&["!b:example.org", "!c:example.org"])
        ],
        "opens in focused pane"
    );
}

#[test]
fn closed_pane_tabs_to_survivor() {
    skip_without_gtk!();
    let window = window_with(&["!a:example.org", "!b:example.org", "!c:example.org"]);
    window.split_active(Side::Down);
    let second = window.active_pane().expect("a pane").id;
    window.close_pane(second);
    crate::test_support::pump();

    assert_eq!(window.pane_count(), 1);
    assert_eq!(
        tabs(&window),
        vec![ids(&["!a:example.org", "!b:example.org", "!c:example.org"])]
    );
}

#[test]
fn last_pane_does_not_close() {
    skip_without_gtk!();
    let window = window_with(&["!a:example.org"]);
    let only = window.active_pane().expect("a pane").id;
    window.close_pane(only);
    assert_eq!(window.pane_count(), 1);
    assert_eq!(tabs(&window), vec![ids(&["!a:example.org"])]);
}

#[test]
fn split_pane_closes_last_tab() {
    skip_without_gtk!();
    let window = window_with(&["!a:example.org", "!b:example.org"]);
    window.split_active(Side::Right);
    let parts = window.active_pane().expect("the new pane");
    let page = parts.view.selected_page().expect("its tab");
    parts.view.close_page(&page);
    crate::test_support::pump();

    assert_eq!(window.pane_count(), 1, "the empty pane closed");
    assert_eq!(tabs(&window), vec![ids(&["!a:example.org"])]);
    assert!(!window.showing_home(), "remaining pane shows tab");
}

#[test]
fn emptied_panes_leave_no_blank() {
    skip_without_gtk!();
    let window = window_with(&["!a:example.org", "!b:example.org"]);
    window.split_active(Side::Right);
    for parts in window.all_panes() {
        let page = parts.view.selected_page().expect("its tab");
        parts.view.close_page(&page);
    }
    crate::test_support::pump();

    assert!(
        window.showing_home() || window.pane_count() == 0,
        "remaining pane blank"
    );
}

#[test]
fn tab_move_closes_old_pane() {
    skip_without_gtk!();
    let window = window_with(&["!a:example.org", "!b:example.org"]);
    window.split_active(Side::Right);
    let right = window.active_pane().expect("a pane");
    let page = right.view.selected_page().expect("a tab");

    assert!(
        !window.move_page_to(right.id, &page, Side::Right),
        "the edge"
    );
    assert!(window.move_page_to(right.id, &page, Side::Left));
    crate::test_support::pump();
    assert_eq!(window.pane_count(), 1);
    assert_eq!(
        tabs(&window),
        vec![ids(&["!a:example.org", "!b:example.org"])]
    );
}

#[test]
fn moved_tab_clears_pane_home() {
    skip_without_gtk!();
    let window = window_with(&["!a:example.org", "!b:example.org", "!c:example.org"]);
    window.split_active(Side::Right);
    let left = window.all_panes()[0].clone();
    let right = window.active_pane().expect("a pane");
    window.focus_pane(left.id);
    window.select_home();
    assert!(left.is_showing_home());

    let page = right.view.selected_page().expect("a tab");
    assert!(window.move_page_to(right.id, &page, Side::Left));
    assert!(!left.is_showing_home(), "tab not behind Home");
    assert_eq!(window.selected_room_id().as_deref(), Some("!c:example.org"));
}

#[test]
fn home_follows_focus_closed_pane() {
    skip_without_gtk!();
    let window = window_with(&["!a:example.org", "!b:example.org"]);
    window.split_active(Side::Right);
    window.select_home();
    let right = window.active_pane().expect("a pane");
    assert!(right.is_showing_home());
    assert!(window.showing_home());
    assert_eq!(window.selected_room_id(), None);

    window.close_pane(right.id);
    let left = window.active_pane().expect("the pane that stays");
    assert!(
        left.stack.child_by_name("home").is_some(),
        "Home in remaining pane"
    );
}

#[test]
fn layout_of_widgets_is_record() {
    skip_without_gtk!();
    let window = window_with(&["!a:example.org", "!b:example.org"]);
    assert_eq!(
        window
            .pane_layout()
            .and_then(|layout| layout.split_record()),
        None,
        "one pane, no layout"
    );
    window.split_active(Side::Right);
    let layout = window.pane_layout().expect("panes");
    let text = layout.split_record().expect("a split");
    let back = restore(&ids(&["!a:example.org", "!b:example.org"]), Some(&text));
    let panes: Vec<Vec<String>> = back.panes().iter().map(|pane| pane.tabs.clone()).collect();
    assert_eq!(
        panes,
        vec![ids(&["!a:example.org"]), ids(&["!b:example.org"])]
    );
    assert_eq!(back.active(), layout.active());
}

#[test]
fn restore_opens_recorded_panes() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = MatrixClientWindow::new(&app);
    let mut recorded = Layout::single(ids(&[
        "!a:example.org",
        "!b:example.org",
        "!gone:example.org",
    ]));
    let first = recorded.active();
    let second = recorded
        .split(first, super::Direction::Column)
        .expect("split");
    recorded.move_tab("!b:example.org", second);
    let third = recorded
        .split(second, super::Direction::Row)
        .expect("split");
    recorded.move_tab("!gone:example.org", third);
    recorded.focus(second);
    let plan = restore(
        &ids(&["!a:example.org", "!b:example.org", "!gone:example.org"]),
        Some(&recorded.to_record()),
    );

    window.plan_panes(plan);
    window.open_room_embedded(&room("!a:example.org"), Raise::Later);
    window.open_room_embedded(&room("!b:example.org"), Raise::Later);
    // "!gone:example.org" is a room the client doesn't know: it never opens.
    window.finish_pane_plan();
    crate::test_support::pump();

    assert_eq!(
        tabs(&window),
        vec![ids(&["!a:example.org"]), ids(&["!b:example.org"])]
    );
    assert_eq!(window.selected_room_id().as_deref(), Some("!b:example.org"));
}

#[test]
fn old_flat_record_restores_pane() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = MatrixClientWindow::new(&app);
    window.plan_panes(restore(&ids(&["!a:example.org", "!b:example.org"]), None));
    window.open_room_embedded(&room("!a:example.org"), Raise::Later);
    window.open_room_embedded(&room("!b:example.org"), Raise::Later);
    window.finish_pane_plan();
    assert_eq!(
        tabs(&window),
        vec![ids(&["!a:example.org", "!b:example.org"])]
    );
}

#[test]
fn ctrl_w_closes_pane_tab() {
    skip_without_gtk!();
    let window = window_with(&["!a:example.org", "!b:example.org", "!c:example.org"]);
    window.split_active(Side::Right);
    let left = window.all_panes()[0].clone();
    window.focus_pane(left.id);
    window.close_active_tab();
    crate::test_support::pump();
    assert_eq!(
        tabs(&window),
        vec![ids(&["!a:example.org"]), ids(&["!c:example.org"])]
    );
}

#[test]
fn divider_position_from_bounded_ratio() {
    assert_eq!(super::divider_position(1000, 0.3), 300);
    assert_eq!(
        super::divider_position(1000, 2.0),
        900,
        "a ratio is bounded"
    );
    assert_eq!(super::divider_position(1000, f64::NAN), 500);
    assert_eq!(super::divider_position(0, 0.5), 0);
}

#[test]
fn home_hides_selected_room_tab() {
    skip_without_gtk!();
    let window = window_with(&["!a:example.org"]);
    let main: &gtk::Window = window.upcast_ref();
    assert!(crate::chat_window::selected_room_tab(main).is_some());
    window.select_home();
    assert!(crate::chat_window::selected_room_tab(main).is_none());
    window.show_tabs();
    assert!(crate::chat_window::selected_room_tab(main).is_some());
}
