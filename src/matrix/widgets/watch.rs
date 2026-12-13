//! A sync batch with a widget or layout event for a room drops that room's memo and ticks. Open
//! views then reload the state.

use matrix_sdk::event_handler::EventHandlerDropGuard;
use matrix_sdk::ruma::events::AnySyncStateEvent;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::Room;

use super::state::{LAYOUT_TYPE, LEGACY_TYPE, MODERN_TYPE};
use tokio::sync::mpsc;

pub(super) fn is_widget_state(event_type: &str) -> bool {
    [LEGACY_TYPE, MODERN_TYPE, LAYOUT_TYPE].contains(&event_type)
}

/// Ticks per widget or layout event after dropping the room's state memo. The handler goes with
/// the guard.
pub(crate) fn watch_widget_state(
    room: &Room,
) -> (EventHandlerDropGuard, mpsc::UnboundedReceiver<()>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let client = room.client();
    let handle = client.add_room_event_handler(
        room.room_id(),
        move |event: Raw<AnySyncStateEvent>, room: Room| {
            let changed = event
                .get_field::<String>("type")
                .ok()
                .flatten()
                .is_some_and(|event_type| is_widget_state(&event_type));
            if changed {
                super::cache::forget(room.room_id());
                let _ = tx.send(());
            }
            async {}
        },
    );
    (client.event_handler_drop_guard(handle), rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widget_types_and_layout_count() {
        for event_type in [
            "im.vector.modular.widgets",
            "m.widget",
            "io.element.widgets.layout",
        ] {
            assert!(is_widget_state(event_type), "{event_type}");
        }
        for event_type in ["m.room.member", "m.widgets", "m.room.name", ""] {
            assert!(!is_widget_state(event_type), "{event_type}");
        }
    }

    #[matrix_sdk_test::async_test]
    async fn test_synced_widget_reaches_watcher() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use matrix_sdk_test::JoinedRoomBuilder;
        use serde_json::json;

        let room_id = matrix_sdk::ruma::room_id!("!widgets:localhost");
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room = server.sync_joined_room(&client, room_id).await;
        let (guard, mut changes) = watch_widget_state(&room);
        super::super::cache::put_if_fresh(room_id, &[], super::super::cache::generation());
        assert!(super::super::cache::get(room_id).is_some());

        let member = json!({
            "type": "m.room.name", "state_key": "", "sender": "@alice:localhost",
            "event_id": "$name", "origin_server_ts": 1, "content": { "name": "N" },
        });
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(room_id).add_timeline_event(
                    serde_json::from_value::<matrix_sdk::ruma::serde::Raw<_>>(member).unwrap(),
                ),
            )
            .await;
        assert!(changes.try_recv().is_err(), "name change ignored");

        let widget = json!({
            "type": "im.vector.modular.widgets", "state_key": "w1", "sender": "@alice:localhost",
            "event_id": "$w1", "origin_server_ts": 2,
            "content": { "type": "m.custom", "url": "https://w.example/", "name": "W" },
        });
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(room_id).add_timeline_event(
                    serde_json::from_value::<matrix_sdk::ruma::serde::Raw<_>>(widget).unwrap(),
                ),
            )
            .await;
        assert!(changes.try_recv().is_ok(), "widget reaches watcher");
        assert!(
            super::super::cache::get(room_id).is_none(),
            "the memo is gone"
        );
        drop(guard);
    }
}
