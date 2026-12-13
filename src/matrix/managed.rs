//! Joined rooms whose aliases or join rule the user can change, for Manage Rooms. Values are owned
//! and read from the store with no request, but the directory state costs one request per room.

use matrix_sdk::ruma::api::client::room::Visibility;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::{Client, Room};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ManagedRoom {
    pub room_id: String,
    pub name: String,
    pub main_alias: Option<String>,
    pub join: crate::domain::join_rule::JoinKind,
    pub is_space: bool,
    pub is_direct: bool,
    /// The user can send `m.room.canonical_alias`, which the directory switch also asks for.
    pub can_addresses: bool,
}

/// Sorted by name, ignoring case.
pub(crate) async fn managed_rooms(client: &Client) -> Vec<ManagedRoom> {
    let mut out = Vec::new();
    for room in client.joined_rooms() {
        if room.is_tombstoned() {
            continue;
        }
        if let Some(managed) = managed(&room).await {
            out.push(managed);
        }
    }
    out.sort_by_cached_key(|room| crate::support::casefold::key(&room.name));
    out
}

async fn managed(room: &Room) -> Option<ManagedRoom> {
    let power = room.power_levels_or_default().await;
    let me = room.own_user_id();
    let can_addresses = power.user_can_send_state(me, StateEventType::RoomCanonicalAlias);
    let can_join = power.user_can_send_state(me, StateEventType::RoomJoinRules);
    if !(can_addresses || can_join) {
        return None;
    }
    Some(ManagedRoom {
        room_id: room.room_id().to_string(),
        name: room
            .cached_display_name()
            .and_then(|name| super::shown_name(Some(&name.to_string())))
            .unwrap_or_else(|| room.room_id().to_string()),
        main_alias: room.canonical_alias().map(|alias| alias.to_string()),
        join: super::join_kind_of_room(room),
        is_space: room.is_space(),
        is_direct: room.is_direct().await.unwrap_or(false),
        can_addresses,
    })
}

/// `None` when the homeserver did not answer.
pub(crate) async fn in_directory(room: &Room) -> Option<bool> {
    room.privacy_settings()
        .get_room_visibility()
        .await
        .ok()
        .map(|visibility| visibility == Visibility::Public)
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::{int, room_id, user_id, RoomVersionId};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::{async_test, JoinedRoomBuilder};
    use std::collections::BTreeMap;

    #[async_test]
    async fn test_only_powered_rooms_listed() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let me = client.user_id().expect("signed in").to_owned();
        let other = user_id!("@boss:localhost");
        let mine = room_id!("!mine:localhost");
        let theirs = room_id!("!theirs:localhost");
        let mut mine_levels = BTreeMap::from([(me.clone(), int!(100))]);
        let mut their_levels = BTreeMap::from([(other.to_owned(), int!(100))]);
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(mine)
                    .add_state_event(
                        EventFactory::new()
                            .room(mine)
                            .create(&me, RoomVersionId::V11),
                    )
                    .add_state_event(
                        EventFactory::new()
                            .room(mine)
                            .power_levels()
                            .set_users(std::mem::take(&mut mine_levels))
                            .sender(&me),
                    ),
            )
            .await;
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(theirs)
                    .add_state_event(
                        EventFactory::new()
                            .room(theirs)
                            .create(other, RoomVersionId::V11),
                    )
                    .add_state_event(
                        EventFactory::new()
                            .room(theirs)
                            .power_levels()
                            .set_users(std::mem::take(&mut their_levels))
                            .sender(other),
                    ),
            )
            .await;
        let rooms = super::managed_rooms(&client).await;
        assert_eq!(rooms.len(), 1, "{rooms:?}");
        assert_eq!(rooms[0].room_id, mine.as_str());
        assert!(rooms[0].can_addresses);
    }
}
