use crate::support::test_users::ALICE;
use gtk::prelude::*;
use matrix_sdk::ruma::event_id;
use matrix_sdk_test::async_test;
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_ui::eyeball_im::VectorDiff;

use super::{TimelineItemObject, TimelineLog};

#[async_test]
async fn test_reset_reuses_surviving_row_objects() {
    let factory = EventFactory::new().sender(*ALICE);
    let items = Box::pin(super::sdk::timeline_items_in(false, |b| {
        b.add_timeline_event(factory.text_msg("one").event_id(event_id!("$one")))
            .add_timeline_event(factory.text_msg("two").event_id(event_id!("$two")))
    }))
    .await;
    let log = TimelineLog::new();
    log.apply(vec![VectorDiff::Reset {
        values: items.clone().into(),
    }]);
    let objects = |log: &TimelineLog| -> Vec<TimelineItemObject> {
        (0..log.len())
            .filter_map(|i| log.model().item(i).and_downcast::<TimelineItemObject>())
            .collect()
    };
    let before = objects(&log);
    assert!(!before.is_empty());

    log.apply(vec![VectorDiff::Reset {
        values: items.into(),
    }]);
    assert_eq!(objects(&log), before, "objects kept");
}
