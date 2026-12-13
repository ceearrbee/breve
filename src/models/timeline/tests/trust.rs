use crate::support::test_users::ALICE;
use matrix_sdk_test::async_test;
use matrix_sdk_test::event_factory::EventFactory;

use super::sdk::{first_message, one_event, timeline_items_in};
use crate::models::Trust;

#[async_test]
async fn test_plain_room_message_no_trust() {
    let items = one_event(EventFactory::new().text_msg("hello there").sender(*ALICE)).await;
    assert_eq!(first_message(&items).trust(), Trust::None);
}

#[async_test]
async fn test_plaintext_in_encrypted_room_warns() {
    let event = EventFactory::new().text_msg("hello there").sender(*ALICE);
    let items = Box::pin(timeline_items_in(true, |b| b.add_timeline_event(event))).await;
    let trust = first_message(&items).trust();
    assert_eq!(trust, Trust::NotEncrypted);
    assert!(trust.is_warning());
}
