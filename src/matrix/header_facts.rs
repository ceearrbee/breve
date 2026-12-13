//! Room header facts, re-emitted when the topic, membership, encryption or power levels change.

use matrix_sdk::Room;
use tokio::sync::mpsc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HeaderFacts {
    pub(crate) topic: Option<String>,
    pub(crate) members: u64,
    pub(crate) encrypted: Option<bool>,
    pub(crate) can_invite: bool,
}

pub(crate) async fn header_facts(room: &Room) -> HeaderFacts {
    HeaderFacts {
        topic: room.topic(),
        members: room.active_members_count(),
        encrypted: super::encryption_of(room).await,
        can_invite: super::invite_power(room).await.can,
    }
}

pub(crate) fn watch_header(room: Room) -> mpsc::UnboundedReceiver<HeaderFacts> {
    watch(room, |room| async move { header_facts(&room).await })
}

/// What the user's power level permits in room settings.
// One flag per gated control.
#[expect(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PowerGates {
    pub(crate) name: bool,
    pub(crate) topic: bool,
    pub(crate) avatar: bool,
    pub(crate) invite: bool,
}

pub(crate) async fn power_gates(room: &Room) -> PowerGates {
    use matrix_sdk::ruma::events::StateEventType;
    let levels = room.power_levels_or_default().await;
    let own = room.own_user_id();
    let can = |kind: StateEventType| levels.user_can_send_state(own, kind);
    PowerGates {
        name: can(StateEventType::RoomName),
        topic: can(StateEventType::RoomTopic),
        avatar: can(StateEventType::RoomAvatar),
        invite: levels.user_can_invite(own),
    }
}

pub(crate) fn watch_power_gates(room: Room) -> mpsc::UnboundedReceiver<PowerGates> {
    watch(room, |room| async move { power_gates(&room).await })
}

// Stored power levels as text, where equal texts mean equal levels. `None` if the store has none.
async fn power_levels_text(room: &Room) -> Option<String> {
    use matrix_sdk::deserialized_responses::RawSyncOrStrippedState;
    use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevelsEventContent;
    let raw = room
        .get_state_event_static::<RoomPowerLevelsEventContent>()
        .await
        .ok()??;
    Some(match raw {
        RawSyncOrStrippedState::Sync(raw) => raw.json().get().to_owned(),
        RawSyncOrStrippedState::Stripped(raw) => raw.json().get().to_owned(),
    })
}

/// For views that read more levels than [`PowerGates`] holds.
pub(crate) fn watch_power_levels(room: Room) -> mpsc::UnboundedReceiver<Option<String>> {
    watch(room, |room| async move { power_levels_text(&room).await })
}

// Emits `read` now and on each room-info change, at most once a second, and ends when the receiver
// drops.
fn watch<T, F, Fut>(room: Room, read: F) -> mpsc::UnboundedReceiver<T>
where
    T: Clone + PartialEq + Send + 'static,
    F: Fn(Room) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = T> + Send,
{
    let (tx, rx) = mpsc::unbounded_channel();
    crate::support::runtime::spawn_detached(async move {
        let mut last = read(room.clone()).await;
        if tx.send(last.clone()).is_err() {
            return;
        }
        let mut stream = room.subscribe_info();
        while let Some(Some(_)) = crate::support::runtime::unless_closed(&tx, stream.next()).await {
            let now = read(room.clone()).await;
            if now != last {
                last.clone_from(&now);
                if tx.send(now).is_err() {
                    break;
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
    });
    rx
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::room_id;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::{async_test, JoinedRoomBuilder};

    #[async_test]
    async fn test_new_topic_reaches_header() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let id = room_id!("!head:localhost");
        let f = EventFactory::new().sender(client.user_id().expect("signed in"));
        let room = server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(id).add_state_event(f.room_topic("first")),
            )
            .await;
        let mut facts = super::watch_header(room);
        let first = facts.recv().await.expect("the first facts");
        assert_eq!(first.topic.as_deref(), Some("first"));

        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(id).add_state_event(f.room_topic("second")),
            )
            .await;
        let next = tokio::time::timeout(std::time::Duration::from_secs(5), facts.recv())
            .await
            .expect("in time")
            .expect("the new facts");
        assert_eq!(next.topic.as_deref(), Some("second"));
    }

    #[async_test]
    async fn test_power_change_reaches_gates() {
        use matrix_sdk::ruma::{int, user_id, RoomVersionId};
        use std::collections::BTreeMap;

        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let own = client.user_id().expect("signed in").to_owned();
        let alice = user_id!("@alice:localhost");
        let id = room_id!("!gates:localhost");
        let f = EventFactory::new().room(id);
        let mut levels = BTreeMap::from([(alice.to_owned(), int!(100))]);
        let room = server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(id)
                    .add_state_event(f.create(alice, RoomVersionId::V11))
                    .add_state_event(
                        f.power_levels()
                            .set_users(std::mem::take(&mut levels))
                            .sender(alice),
                    ),
            )
            .await;
        let mut gates = super::watch_power_gates(room);
        let first = gates.recv().await.expect("the first gates");
        assert!(!first.avatar && !first.name);

        levels.insert(own, int!(100));
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(id).add_state_event(
                    f.power_levels()
                        .set_users(std::mem::take(&mut levels))
                        .sender(alice),
                ),
            )
            .await;
        let next = tokio::time::timeout(std::time::Duration::from_secs(5), gates.recv())
            .await
            .expect("in time")
            .expect("the new gates");
        assert!(next.avatar && next.name && next.invite);
    }

    #[async_test]
    async fn test_any_level_change_reaches_watch() {
        use matrix_sdk::ruma::{int, user_id, RoomVersionId};
        use std::collections::BTreeMap;

        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let alice = user_id!("@alice:localhost");
        let id = room_id!("!levels:localhost");
        let f = EventFactory::new().room(id);
        let mut levels = BTreeMap::from([(alice.to_owned(), int!(100))]);
        let room = server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(id)
                    .add_state_event(f.create(alice, RoomVersionId::V11))
                    .add_state_event(
                        f.power_levels()
                            .set_users(std::mem::take(&mut levels))
                            .sender(alice),
                    ),
            )
            .await;
        let mut watch = super::watch_power_levels(room);
        let first = watch.recv().await.expect("the first levels");
        assert!(first.is_some());

        levels.insert(user_id!("@bob:localhost").to_owned(), int!(50));
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(id).add_state_event(
                    f.power_levels()
                        .set_users(std::mem::take(&mut levels))
                        .sender(alice),
                ),
            )
            .await;
        let next = tokio::time::timeout(std::time::Duration::from_secs(5), watch.recv())
            .await
            .expect("in time")
            .expect("the new levels");
        assert_ne!(next, first);
    }
}
