//! A row updates on each power-level read and ignores an answer for another message.

use std::rc::Rc;

use adw::subclass::prelude::*;
use gtk::prelude::*;

use crate::chat::row::actions::power::Snapshot;
use crate::chat::row::ChatRow;
use crate::models::{ItemKind, TimelineItemObject};

#[test]
fn new_power_read_reverses_grants() {
    skip_without_gtk!();
    let row = ChatRow::default();
    let item = super::item_of(ItemKind::Message);
    item.set_event_id("$a:example.org");
    row.imp().bound_item.replace(Some(item.clone()));
    row.adopt_power(Rc::new(Snapshot::for_test(true, true, true)), &item);
    assert!(row.imp().power.can_redact_others() && row.imp().power.can_ban());
    row.adopt_power(Rc::new(Snapshot::for_test(false, false, false)), &item);
    assert!(
        !row.imp().power.can_redact_others(),
        "no Delete when demoted"
    );
    assert!(!row.imp().power.can_ban(), "demoted: no Send Bot Ban");
}

fn offers(row: &ChatRow, name: &str) -> bool {
    row.imp()
        .row_actions
        .get()
        .expect("the row actions")
        .is_action_enabled(name)
}

#[test]
fn unpin_answer_spares_recycled_row() {
    skip_without_gtk!();
    let row = ChatRow::default();
    let first: TimelineItemObject = glib::Object::new();
    row.imp().bound_item.replace(Some(first.clone()));
    let bound = row.bound_weak();
    row.imp()
        .bound_item
        .replace(Some(glib::Object::new::<TimelineItemObject>()));
    row.set_row_action("pin", false);
    row.set_row_action("unpin", true);
    row.finish_unpin(&bound, Ok(()));
    assert!(offers(&row, "unpin") && !offers(&row, "pin"));
    drop(first);
}

#[test]
fn unpin_answer_offers_pin() {
    skip_without_gtk!();
    let row = ChatRow::default();
    let item: TimelineItemObject = glib::Object::new();
    row.imp().bound_item.replace(Some(item.clone()));
    row.set_row_action("pin", false);
    row.set_row_action("unpin", true);
    row.finish_unpin(&row.bound_weak(), Ok(()));
    assert!(offers(&row, "pin") && !offers(&row, "unpin"));
}
