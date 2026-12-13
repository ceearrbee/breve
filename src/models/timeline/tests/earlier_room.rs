use crate::support::test_users::ALICE;
use gtk::prelude::*;
use matrix_sdk::ruma::event_id;
use matrix_sdk_test::async_test;
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_ui::eyeball_im::VectorDiff;

use super::{ItemKind, TimelineItemObject, TimelineLog};

fn rows(log: &TimelineLog) -> Vec<TimelineItemObject> {
    (0..log.len())
        .filter_map(|i| log.model().item(i).and_downcast::<TimelineItemObject>())
        .collect()
}

#[async_test]
async fn test_earlier_log_rows_marked() {
    let factory = EventFactory::new().sender(*ALICE);
    let items = Box::pin(super::sdk::timeline_items_in(false, |b| {
        b.add_timeline_event(factory.text_msg("before").event_id(event_id!("$before")))
    }))
    .await;
    let earlier = TimelineLog::new_earlier();
    earlier.apply(vec![VectorDiff::Reset {
        values: items.clone().into(),
    }]);
    let marked = rows(&earlier);
    assert!(!marked.is_empty());
    assert!(marked.iter().all(TimelineItemObject::earlier));

    let own = TimelineLog::new();
    own.apply(vec![VectorDiff::Reset {
        values: items.into(),
    }]);
    assert!(!rows(&own).iter().any(TimelineItemObject::earlier));
}

fn start_row(log: &TimelineLog) -> TimelineItemObject {
    let start: TimelineItemObject = glib::Object::new();
    start.set_kind(ItemKind::TimelineStart);
    start.set_timestamp("Beginning of the conversation");
    log.model().append(&start);
    start
}

#[test]
fn start_row_divider_and_back() {
    let log = TimelineLog::new();
    let start = start_row(&log);
    let revision = start.revision();
    log.set_divider(true);
    assert!(start.upgrade_divider());
    assert_eq!(start.timestamp(), "The room was upgraded here");
    assert_ne!(start.revision(), revision, "the bound row refreshes");

    log.set_divider(false);
    assert!(!start.upgrade_divider());
    assert_eq!(start.timestamp(), "Beginning of the conversation");
}

// A reset delivers the start row after the join.
#[test]
fn late_start_row_becomes_divider() {
    let log = TimelineLog::new();
    log.set_divider(true);
    let start = start_row(&log);
    log.apply(Vec::new());
    assert!(start.upgrade_divider());
}

#[test]
fn clear_ends_divider() {
    let log = TimelineLog::new();
    log.set_divider(true);
    log.clear();
    let start = start_row(&log);
    log.apply(Vec::new());
    assert!(!start.upgrade_divider());
}
