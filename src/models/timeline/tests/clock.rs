use crate::support::test_users::ALICE;
use matrix_sdk_test::async_test;
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_ui::eyeball_im::VectorDiff;

use crate::models::TimelineItemObject;

// The revision bump makes the warm style's gutter show the new clock.
#[async_test]
async fn test_new_clock_rewrites_time_revision() {
    let f = EventFactory::new();
    let items = Box::pin(super::sdk::timeline_items_with_event_in(false, |b| {
        b.add_timeline_event(
            f.text_msg("hi")
                .sender(*ALICE)
                .server_ts(1_780_000_000_000_u64),
        )
    }))
    .await;
    let log = super::TimelineLog::new();
    log.apply(vec![VectorDiff::Reset {
        values: items.into(),
    }]);
    let row = crate::support::list_model::items::<TimelineItemObject>(&log.model())
        .find(|row| row.timestamp_ms() > 0)
        .expect("a message");
    let (before, revision) = (row.timestamp(), row.revision());

    crate::support::time::set_clock(crate::support::time::Clock::Twelve);
    log.reclock();
    assert_ne!(row.timestamp(), before, "the 12-hour clock");
    assert_ne!(row.revision(), revision);

    let revision = row.revision();
    log.reclock();
    assert_eq!(row.revision(), revision, "clock unchanged");
    crate::support::time::set_clock(crate::support::time::Clock::TwentyFour);
}
