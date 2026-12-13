//! Clicking a reply's quote opens the timeline at the message it replies to.

use std::cell::RefCell;
use std::rc::Rc;

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::*;
use crate::chat::RowAction;
use crate::models::ItemKind;

fn quote_click(row: &crate::chat::row::ChatRow) -> gtk::GestureClick {
    row.imp()
        .reply_quote_label
        .observe_controllers()
        .into_iter()
        .filter_map(Result::ok)
        .find_map(|controller| controller.downcast::<gtk::GestureClick>().ok())
        .expect("the quote takes a click")
}

fn reply_row(reply_to: &str) -> (crate::chat::row::ChatRow, Rc<RefCell<Vec<RowAction>>>) {
    let item = item_of(ItemKind::Message);
    item.set_event_id("$reply:example.org");
    item.set_body("hello");
    item.set_reply_quote("↩ dirk: image.jpg");
    item.set_reply_to_id(reply_to);
    let row = row_for(&item);
    let actions = Rc::new(RefCell::new(Vec::new()));
    let sink = actions.clone();
    row.set_action_handler(move |action| sink.borrow_mut().push(action));
    (row, actions)
}

#[test]
fn quote_click_asks_replied_message() {
    skip_without_gtk!();
    let (row, actions) = reply_row("$target:example.org");
    quote_click(&row).emit_by_name::<()>("released", &[&1i32, &0f64, &0f64]);
    let actions = actions.borrow();
    assert!(
        matches!(actions.as_slice(), [RowAction::JumpToEvent(id)] if id == "$target:example.org"),
        "{actions:?}"
    );
}

#[test]
fn quote_without_target_asks_nothing() {
    skip_without_gtk!();
    let (row, actions) = reply_row("");
    quote_click(&row).emit_by_name::<()>("released", &[&1i32, &0f64, &0f64]);
    assert!(actions.borrow().is_empty());
}

fn view_with_messages(count: usize) -> crate::chat::ChatView {
    let view = crate::chat::ChatView::default();
    let store = view.imp().log.get().expect("the log is built").model();
    for at in 0..count {
        let item = item_of(ItemKind::Message);
        item.set_event_id(format!("${at}"));
        item.set_sender("Someone");
        item.set_body(format!("message {at}"));
        store.append(&item);
    }
    view
}

// Quote, pin and search jumps mark the target and keep a way back. Without the mark, a jump to a
// message already on screen shows nothing.
#[test]
fn quote_jump_marks_message() {
    skip_without_gtk!();
    let view = view_with_messages(3);
    crate::test_support::pump();
    view.handle_row_action(RowAction::JumpToEvent("$0".into()));
    let now = std::time::Instant::now();
    assert!(
        view.imp()
            .scroll
            .landing
            .borrow()
            .marks(|id| id == "$0", now),
        "jumped message marked"
    );
}

// Pump until `widget`'s window draws `frames` more frames, as scrolls and ticks need a layout.
fn pump_frames(widget: &impl IsA<gtk::Widget>, frames: i64) {
    let clock = widget.frame_clock().expect("a mapped widget has a clock");
    let until = clock.frame_counter() + frames;
    assert!(
        crate::test_support::pump_until(|| clock.frame_counter() >= until),
        "window draws frames"
    );
}

fn view_at_the_end() -> (crate::chat::ChatView, gtk::Window) {
    let view = view_with_messages(300);
    view.imp().stack.set_visible_child_name("chat");
    let window = gtk::Window::builder()
        .default_width(800)
        .default_height(480)
        .child(&view)
        .build();
    window.present();
    assert!(crate::test_support::pump_until(|| view.height() > 0));
    view.scroll_to_bottom();
    pump_frames(&view, 4);
    assert!(
        crate::test_support::pump_until(|| view.at_bottom()),
        "starts at bottom"
    );
    (view, window)
}

// Follow mode doesn't pull the timeline back, so the jump stays and Go to Newest appears.
#[test]
fn quote_jump_in_window_leaves_end() {
    skip_without_gtk!();
    let (view, window) = view_at_the_end();
    view.handle_row_action(RowAction::JumpToEvent("$5".into()));
    pump_frames(&view, 4);
    assert!(!view.at_bottom(), "jump leaves end");
    assert!(!view.is_pinned(), "jump unpins");
    assert!(
        view.imp().return_newest.is_visible(),
        "newest button visible"
    );
    window.destroy();
}

// A jump to an on-screen message moves nothing. It ends after layout, so a later scroll doesn't
// show the pill from an old jump, and the next jump keeps its start position.
#[test]
fn jump_without_move_ends_trip() {
    skip_without_gtk!();
    let (view, window) = view_at_the_end();
    view.handle_row_action(RowAction::JumpToEvent("$298".into()));
    pump_frames(&view, 4);
    assert!(view.at_bottom(), "message on screen");
    assert!(
        !view.imp().scroll.return_trip.borrow().is_open(),
        "trip closed"
    );
    window.destroy();
}
