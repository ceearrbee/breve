//! Sliding-sync subscriptions for the rooms that tabs hold.
//! A burst of changes shares one sweep: each change restarts the long poll.

use std::collections::HashSet;

use adw::subclass::prelude::*;
use gtk::prelude::*;
use matrix_sdk::ruma::{OwnedRoomId, RoomId};

use super::MatrixClientApplication;

const SWEEP_AFTER_MS: u64 = 5_000;

impl MatrixClientApplication {
    pub(super) fn subscribe_room(&self, room_id: &RoomId) {
        {
            let mut subscribed = self.imp().subscribed_rooms.borrow_mut();
            if !subscribed.insert(room_id.to_owned()) {
                return; // already subscribed
            }
        }
        self.flush_room_subscriptions();
    }

    /// Saved conversations open before sync starts. This runs again once sync starts. Without
    /// that second run, those rooms get no older messages.
    pub(super) fn flush_room_subscriptions(&self) {
        if self.imp().subscribed_rooms.borrow().is_empty() {
            return;
        }
        self.send_room_subscriptions();
    }

    // Sends the held set as the newest one, and an empty set clears the subscriptions.
    fn send_room_subscriptions(&self) {
        let Some(room_list) = self.room_list() else {
            return;
        };
        let room_ids: Vec<OwnedRoomId> = self
            .imp()
            .subscribed_rooms
            .borrow()
            .iter()
            .cloned()
            .collect();
        let ticket = crate::matrix::subscription_ticket();
        glib::spawn_future_local(async move {
            crate::support::runtime::spawn_tokio(crate::matrix::subscribe_to_rooms(
                room_list, room_ids, ticket,
            ))
            .await
            .unwrap_or_default();
        });
    }

    pub(super) fn sweep_subscriptions_later(&self) {
        let sweep = self.imp().subscription_sweep.get_or_init(|| {
            let app = self.downgrade();
            Box::new(crate::support::debounce::settle(
                SWEEP_AFTER_MS,
                move || {
                    if let Some(app) = app.upgrade() {
                        app.drop_unheld_subscriptions();
                    }
                },
            ))
        });
        sweep();
    }

    fn drop_unheld_subscriptions(&self) {
        let held = held_rooms(&self.open_rooms_ordered());
        let gone = subscriptions_to_drop(&self.imp().subscribed_rooms.borrow(), &held);
        if gone.is_empty() {
            return;
        }
        self.imp()
            .subscribed_rooms
            .borrow_mut()
            .retain(|room| !gone.contains(room));
        tracing::debug!(
            rooms = gone.len(),
            "dropping subscriptions for closed rooms"
        );
        // A queued set may still hold the closed rooms, so a new set replaces it.
        if crate::matrix::subscription_pending() {
            self.send_room_subscriptions();
            return;
        }
        if let Some(room_list) = self.room_list() {
            let refs: Vec<&RoomId> = gone.iter().map(AsRef::as_ref).collect();
            room_list.remove_room_subscriptions(&refs);
        }
    }

    fn room_list(&self) -> Option<std::sync::Arc<matrix_sdk_ui::RoomListService>> {
        self.imp()
            .sync_service
            .borrow()
            .as_ref()
            .map(|service| service.room_list_service())
    }
}

fn held_rooms(entries: &[String]) -> HashSet<OwnedRoomId> {
    entries
        .iter()
        .filter_map(|entry| OwnedRoomId::try_from(super::decode_entry(entry).room_id).ok())
        .collect()
}

fn subscriptions_to_drop(
    subscribed: &HashSet<OwnedRoomId>,
    held: &HashSet<OwnedRoomId>,
) -> Vec<OwnedRoomId> {
    let mut gone: Vec<OwnedRoomId> = subscribed.difference(held).cloned().collect();
    gone.sort();
    gone
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rooms(ids: &[&str]) -> HashSet<OwnedRoomId> {
        ids.iter()
            .map(|id| OwnedRoomId::try_from(*id).expect("a room id"))
            .collect()
    }

    #[test]
    fn thread_tab_holds_its_room() {
        let entries = [
            "!a:example.org".to_owned(),
            "!b:example.org|$root".to_owned(),
            "not a room".to_owned(),
        ];
        assert_eq!(
            held_rooms(&entries),
            rooms(&["!a:example.org", "!b:example.org"])
        );
        assert!(held_rooms(&[]).is_empty());
    }

    #[test]
    fn only_tabless_rooms_dropped() {
        let subscribed = rooms(&["!a:example.org", "!b:example.org", "!c:example.org"]);
        let held = rooms(&["!b:example.org", "!d:example.org"]);
        assert_eq!(
            subscriptions_to_drop(&subscribed, &held),
            vec![
                OwnedRoomId::try_from("!a:example.org").expect("a room id"),
                OwnedRoomId::try_from("!c:example.org").expect("a room id"),
            ]
        );
        assert!(subscriptions_to_drop(&subscribed, &subscribed).is_empty());
        assert!(subscriptions_to_drop(&HashSet::new(), &held).is_empty());
    }
}
