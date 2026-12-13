use crate::support::test_users::ALICE;
use matrix_sdk_test::async_test;
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_ui::eyeball_im::VectorDiff;

#[async_test]
async fn test_utd_rows_give_session_ids() {
    let f = EventFactory::new();
    let items = Box::pin(super::sdk::timeline_items_in(true, |b| {
        b.add_timeline_event(f.encrypted("one", "key", "DEVICE", "S1").sender(*ALICE))
            .add_timeline_event(f.encrypted("two", "key", "DEVICE", "S2").sender(*ALICE))
            .add_timeline_event(f.text_msg("plain").sender(*ALICE))
            .add_timeline_event(f.encrypted("three", "key", "DEVICE", "S1").sender(*ALICE))
    }))
    .await;
    let log = super::TimelineLog::new();
    log.apply(vec![VectorDiff::Reset {
        values: items.into(),
    }]);

    assert_eq!(log.utd_session_ids(), ["S1", "S2"]);
}
