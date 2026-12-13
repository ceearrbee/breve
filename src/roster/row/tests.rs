use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::{badge_label, badge_text, RoomRow};
use crate::models::RoomObject;
use crate::support::time::{ARRIVAL_MS, FRESH_AGE_MS};

fn now_ms() -> u64 {
    u64::try_from(glib::real_time() / 1000).unwrap_or(0)
}

// A full row. A change of `last-ts` doesn't wake it.
fn full_room(last_ts: u64) -> RoomObject {
    let room: RoomObject = glib::Object::new();
    room.set_has_unread(true);
    room.set_last_ts(last_ts);
    room
}

#[test]
fn unbind_closes_open_menu() {
    skip_without_gtk!();
    let room = full_room(1);
    let row = RoomRow::default();
    row.bind(&room);
    let window = gtk::Window::new();
    window.set_child(Some(&row));
    window.present();
    crate::test_support::pump();
    row.show_context_menu();
    let menu = row.imp().context_menu.upgrade().expect("the menu opened");
    assert!(menu.is_visible());
    row.unbind();
    assert!(!menu.is_visible());
    window.destroy();
}

#[test]
fn fresh_row_pulses_and_arms_timer() {
    skip_without_gtk!();
    let room = full_room(now_ms());
    let row = RoomRow::default();
    row.bind(&room);
    assert!(row.has_css_class("recency-fresh"));
    assert!(row.has_css_class("recency-arrive"));
    assert!(row.imp().recency_timer.borrow().is_some());
}

#[test]
fn row_bound_late_skips_pulses() {
    skip_without_gtk!();
    let room = full_room(now_ms() - ARRIVAL_MS - 1_000);
    let row = RoomRow::default();
    row.bind(&room);
    assert!(row.has_css_class("recency-fresh"));
    assert!(!row.has_css_class("recency-arrive"));
}

#[test]
fn new_message_reaches_full_row() {
    skip_without_gtk!();
    let room = full_room(1);
    let row = RoomRow::default();
    row.bind(&room);
    assert!(!row.has_css_class("recency-fresh"));
    room.set_last_ts(now_ms());
    assert!(row.has_css_class("recency-fresh"));
    assert!(row.has_css_class("recency-arrive"));
}

#[test]
fn pulses_and_fresh_mark_expire() {
    skip_without_gtk!();
    let room = full_room(now_ms() - ARRIVAL_MS + 100);
    let row = RoomRow::default();
    row.bind(&room);
    assert!(row.has_css_class("recency-arrive"));
    assert!(crate::test_support::pump_until(
        || !row.has_css_class("recency-arrive")
    ));
    assert!(row.has_css_class("recency-fresh"));

    room.set_last_ts(now_ms() - FRESH_AGE_MS + 100);
    assert!(row.has_css_class("recency-fresh"));
    assert!(crate::test_support::pump_until(
        || !row.has_css_class("recency-fresh")
    ));
    assert!(!row.has_css_class("activity-step-0"));
    assert!(row.has_css_class("activity-step-1"));
    assert!(row.imp().recency_timer.borrow().is_some());
}

#[test]
fn offscreen_row_takes_stage() {
    use super::super::liveliness::{set_row_stage, RowStage};

    skip_without_gtk!();
    set_row_stage(RowStage::Rows);
    let row = RoomRow::default();
    row.bind(&full_room(now_ms()));
    assert!(row.imp().name_label.get_visible());
    set_row_stage(RowStage::Icons);
    let window = gtk::Window::builder().child(&row).build();
    window.present();
    assert!(crate::test_support::pump_until(|| row.is_mapped()));
    assert!(
        !row.imp().name_label.get_visible(),
        "icons stage hides name"
    );
    window.destroy();
    set_row_stage(RowStage::Rows);
}

#[test]
fn old_room_timer_stops_date() {
    skip_without_gtk!();
    let room = full_room(now_ms() - crate::support::time::WARM_AGE_MS);
    let row = RoomRow::default();
    row.bind(&room);
    assert!(row.imp().recency_timer.borrow().is_some());
    let room = full_room(now_ms() - crate::support::time::ROW_DATE_AGE_MS);
    row.bind(&room);
    assert!(row.imp().recency_timer.borrow().is_none());
}

#[test]
fn unbind_cancels_recency_timer() {
    skip_without_gtk!();
    let row = RoomRow::default();
    row.bind(&full_room(now_ms()));
    row.unbind();
    assert!(row.imp().recency_timer.borrow().is_none());
    // A rebind to a quiet room cancels the previous room's timer.
    row.bind(&full_room(now_ms()));
    row.bind(&full_room(1));
    assert!(row.imp().recency_timer.borrow().is_none());
    assert!(!row.has_css_class("recency-fresh"));
}

#[test]
fn mention_badge_leads_with_at() {
    assert_eq!(badge_label(3, false), "3");
    assert_eq!(badge_label(3, true), "@\u{2009}3");
    assert_eq!(badge_label(0, false), badge_text(0));
}

#[test]
fn faces_stage_hides_thread_arrow() {
    use super::super::liveliness::RowStage;
    assert!(super::is_thread_toggle_visible(true, RowStage::Names));
    assert!(!super::is_thread_toggle_visible(true, RowStage::Icons));
    assert!(!super::is_thread_toggle_visible(false, RowStage::Names));
}
