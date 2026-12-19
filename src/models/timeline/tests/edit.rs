use crate::support::test_users::ALICE;
use futures_util::StreamExt;
use matrix_sdk::ruma::events::room::message::MessageType;
use matrix_sdk::ruma::{event_id, room_id};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_test::{async_test, JoinedRoomBuilder};
use matrix_sdk_ui::timeline::RoomExt;

use super::sdk::{first_message, one_event, variant};
use super::TimelineLog;

#[async_test]
async fn test_formatted_edit_text_survives_render() {
    let event = EventFactory::new()
        .text_html(
            "bold and slanted",
            "<strong>bold</strong> and <em>slanted</em>",
        )
        .sender(*ALICE);
    let message = first_message(&one_event(event).await);
    assert_eq!(message.body(), "bold and slanted");
    assert_eq!(message.edit_text(), "**bold** and *slanted*");
    // The row renders the markup first, which consumes the object's HTML.
    let _ = message.rendered_markup();
    assert_eq!(message.edit_text(), "**bold** and *slanted*");
}

#[async_test]
async fn test_plain_edit_starts_from_body() {
    let event = EventFactory::new().text_msg("2 * 3 = 6").sender(*ALICE);
    let message = first_message(&one_event(event).await);
    assert_eq!(message.edit_text(), "2 * 3 = 6");
}

// An edit must not remove the item (`Remove`, `Clear` or `Truncate`), which rebuilds the row
// under the pointer and breaks the GTK grab. The row reads the new text in place.
#[async_test]
async fn test_edit_emits_nondestructive_diff() {
    let room_id = room_id!("!t:localhost");
    let original = event_id!("$orig:localhost");
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server.mock_room_state_encryption().plain().mount().await;
    let room = server.sync_joined_room(&client, room_id).await;
    let timeline = room.timeline_builder().build().await.unwrap();

    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id).add_timeline_event(
                EventFactory::new()
                    .text_msg("first")
                    .sender(*ALICE)
                    .event_id(original),
            ),
        )
        .await;

    let (initial, stream) = timeline.subscribe().await;
    futures_util::pin_mut!(stream);
    let log = TimelineLog::new();
    log.apply(vec![matrix_sdk_ui::eyeball_im::VectorDiff::Reset {
        values: initial,
    }]);

    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id).add_timeline_event(
                EventFactory::new()
                    .text_msg("*edited")
                    .edit(original, MessageType::text_plain("edited").into())
                    .sender(*ALICE),
            ),
        )
        .await;

    let first = tokio::time::timeout(std::time::Duration::from_secs(5), stream.next())
        .await
        .expect("a diff arrives for the edit")
        .expect("the stream is open");
    let mut variants: Vec<&str> = first.iter().map(variant).collect();
    log.apply(first);
    while let Ok(Some(batch)) =
        tokio::time::timeout(std::time::Duration::from_millis(500), stream.next()).await
    {
        variants.extend(batch.iter().map(variant));
        log.apply(batch);
    }

    assert!(
        !variants
            .iter()
            .any(|v| matches!(*v, "Remove" | "Clear" | "Truncate")),
        "edit keeps item: {variants:?}"
    );
    let (_, row) = log.row_of(original.as_str()).expect("the row stays");
    assert_eq!(row.body(), "edited");
    assert!(row.edited());
}

#[async_test]
async fn test_own_text_offers_edit() {
    let own = <&matrix_sdk::ruma::UserId>::try_from(super::echo_dup::OWN).expect("a user ID");
    let event = EventFactory::new().text_msg("typo").sender(own);
    assert!(first_message(&one_event(event).await).can_edit());
}

#[async_test]
async fn test_own_picture_offers_no_edit() {
    let own = <&matrix_sdk::ruma::UserId>::try_from(super::echo_dup::OWN).expect("a user ID");
    let event = EventFactory::new()
        .image(
            "cat.png".to_owned(),
            matrix_sdk::ruma::mxc_uri!("mxc://localhost/cat").to_owned(),
        )
        .sender(own);
    assert!(!first_message(&one_event(event).await).can_edit());
}
