use crate::support::test_users::{ALICE, BOB};
use matrix_sdk::ruma::event_id;
use matrix_sdk_test::async_test;
use matrix_sdk_test::event_factory::EventFactory;

use super::TimelineItemObject;

#[async_test]
async fn test_new_sender_drops_old_avatar() {
    let factory = EventFactory::new();
    let items = Box::pin(super::sdk::timeline_items_in(false, |b| {
        b.add_timeline_event(
            factory
                .text_msg("from alice")
                .sender(*ALICE)
                .event_id(event_id!("$a")),
        )
        .add_timeline_event(
            factory
                .text_msg("from bob")
                .sender(*BOB)
                .event_id(event_id!("$b")),
        )
    }))
    .await;
    let of = |id: &str| {
        items
            .iter()
            .find(|item| {
                item.as_event()
                    .and_then(|event| event.event_id())
                    .is_some_and(|event_id| event_id.as_str() == id)
            })
            .expect("the item")
            .clone()
    };
    let row = TimelineItemObject::new(&of("$a"));
    row.set_avatar(Some(gtk::gdk::Paintable::new_empty(1, 1)));
    row.update(&of("$b"));
    assert_eq!(row.sender_id(), BOB.as_str());
    assert!(row.avatar().is_none(), "old avatar cleared");

    let again = TimelineItemObject::new(&of("$b"));
    again.set_avatar(Some(gtk::gdk::Paintable::new_empty(1, 1)));
    again.update(&of("$b"));
    assert!(again.avatar().is_some());
}

#[test]
fn avatar_fetch_one_at_time() {
    use gtk::subclass::prelude::ObjectSubclassIsExt;
    // Use the application's runtime for both. The avatar fetch runs there and keeps running.
    let (_server, room) = crate::test_support::mock_room_on_worker();
    let items = crate::support::runtime::block_on_worker(async {
        let factory = EventFactory::new();
        super::sdk::timeline_items_with_event_in(false, move |b| {
            b.add_timeline_event(
                factory
                    .text_msg("from alice")
                    .sender(*ALICE)
                    .event_id(event_id!("$a")),
            )
        })
        .await
    });
    let item = items
        .iter()
        .find(|item| item.as_event().is_some())
        .expect("the message")
        .clone();
    let row = TimelineItemObject::new(&item);
    row.fetch_avatar(room.clone());
    assert!(row.imp().avatar_in_flight.get(), "a fetch runs");
    let attempts = row.imp().avatar_attempts.get();
    row.fetch_avatar(room);
    assert_eq!(row.imp().avatar_attempts.get(), attempts, "no second fetch");
    assert!(
        crate::test_support::pump_until(|| !row.imp().avatar_in_flight.get()),
        "the fetch ends"
    );
}
