use crate::support::test_users::ALICE;
use matrix_sdk_test::async_test;
use matrix_sdk_test::event_factory::EventFactory;

use super::sdk::one_event;

#[async_test]
async fn test_pin_names_what_it_pinned() {
    use matrix_sdk::ruma::owned_event_id;
    let items = one_event(
        EventFactory::new()
            .room_pinned_events(vec![
                owned_event_id!("$a:example.org"),
                owned_event_id!("$b:example.org"),
            ])
            .prev_content(
                matrix_sdk::ruma::events::room::pinned_events::RoomPinnedEventsEventContent::new(
                    vec![owned_event_id!("$a:example.org")],
                ),
            )
            .sender(*ALICE),
    )
    .await;
    let line = items
        .iter()
        .filter_map(|item| item.as_event())
        .find_map(|event| super::super::state_line::state_line(event.content(), "Alice"))
        .expect("a state line");
    assert_eq!(line.text, "Alice pinned a message");
    assert_eq!(line.target.as_deref(), Some("$b:example.org"));
}
