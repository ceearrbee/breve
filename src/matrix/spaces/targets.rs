//! The conversations that can get a forwarded message.

use matrix_sdk::Client;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ForwardRoom {
    pub id: String,
    pub name: String,
    /// Main alias, the other user's ID for a direct message, else the room ID.
    pub main_handle: String,
    pub aliases: Vec<String>,
}

/// Sorted by name, and spaces and rooms replaced by an upgrade are left out. The handle is the main
/// alias. A direct message has none, so it uses the other user's ID, the same for every direct
/// message with that user, or else the room ID. The dialog tells repeats apart by room ID.
pub(crate) async fn forward_targets(client: &Client) -> Vec<ForwardRoom> {
    let mut rooms = Vec::new();
    for room in client.joined_rooms() {
        if room.is_space() || room.successor_room().is_some() {
            continue;
        }
        // A server notice room takes no message from the user.
        if crate::matrix::is_server_notice_room(&room).await == Some(true) {
            continue;
        }
        let id = room.room_id().to_string();
        let main_handle = room
            .canonical_alias()
            .map(|alias| alias.to_string())
            .or_else(|| crate::matrix::dm_partner(&room).map(|user| user.to_string()))
            .unwrap_or_else(|| id.clone());
        rooms.push(ForwardRoom {
            name: crate::matrix::room_label(&room),
            aliases: room.alt_aliases().iter().map(ToString::to_string).collect(),
            main_handle,
            id,
        });
    }
    rooms.sort_by_cached_key(|room| (crate::support::casefold::key(&room.name), room.id.clone()));
    rooms
}

#[cfg(test)]
mod tests {
    use crate::support::test_users::ALICE;
    use matrix_sdk::ruma::{room_alias_id, room_id, user_id, RoomVersionId};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::{async_test, JoinedRoomBuilder};

    use super::forward_targets;

    #[async_test]
    async fn test_forward_skips_spaces_tombstoned() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let (plain, space, old) = (
            room_id!("!plain:localhost"),
            room_id!("!space:localhost"),
            room_id!("!old:localhost"),
        );
        server.sync_joined_room(&client, plain).await;
        let f = || EventFactory::new().sender(*ALICE);
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(space).add_state_event(
                    f().room(space)
                        .create(*ALICE, RoomVersionId::V11)
                        .with_space_type(),
                ),
            )
            .await;
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(old)
                    .add_state_event(f().room(old).room_tombstone("moved", plain)),
            )
            .await;

        let ids: Vec<String> = forward_targets(&client)
            .await
            .into_iter()
            .map(|room| room.id)
            .collect();

        assert_eq!(ids, [plain.to_string()]);
    }

    #[async_test]
    async fn test_server_notice_room_no_forward() {
        use matrix_sdk::ruma::events::tag::TagName;
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let (plain, notices) = (room_id!("!plain:localhost"), room_id!("!notices:localhost"));
        server.sync_joined_room(&client, plain).await;
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(notices).add_account_data(
                    EventFactory::new().tag_from_names(vec![TagName::ServerNotice]),
                ),
            )
            .await;

        let ids: Vec<String> = forward_targets(&client)
            .await
            .into_iter()
            .map(|room| room.id)
            .collect();

        assert_eq!(ids, [plain.to_string()]);
    }

    #[async_test]
    async fn test_address_alias_else_room_id() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let (named, bare) = (room_id!("!a:localhost"), room_id!("!b:localhost"));
        let f = || EventFactory::new().sender(*ALICE);
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(named).add_state_event(
                    f().room(named)
                        .canonical_alias(Some(room_alias_id!("#one:localhost").to_owned()), vec![]),
                ),
            )
            .await;
        server.sync_joined_room(&client, bare).await;

        let mut addresses: Vec<(String, String)> = forward_targets(&client)
            .await
            .into_iter()
            .map(|room| (room.id, room.main_handle))
            .collect();
        addresses.sort();

        assert_eq!(
            addresses,
            [
                (named.to_string(), "#one:localhost".to_owned()),
                (bare.to_string(), bare.to_string()),
            ]
        );
    }

    #[async_test]
    async fn test_room_gives_its_other_addresses() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room = room_id!("!a:localhost");
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(room).add_state_event(
                    EventFactory::new()
                        .sender(*ALICE)
                        .room(room)
                        .canonical_alias(
                            Some(room_alias_id!("#one:localhost").to_owned()),
                            vec![room_alias_id!("#two:localhost").to_owned()],
                        ),
                ),
            )
            .await;

        let rooms = forward_targets(&client).await;

        assert_eq!(rooms.len(), 1);
        assert_eq!(rooms[0].main_handle, "#one:localhost");
        assert_eq!(rooms[0].aliases, ["#two:localhost"]);
    }

    #[async_test]
    async fn test_dm_target_is_other_user() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let (dm, aliased, group) = (
            room_id!("!dm:localhost"),
            room_id!("!aliased:localhost"),
            room_id!("!group:localhost"),
        );
        let f = || EventFactory::new().sender(*ALICE);
        server.sync_joined_room(&client, dm).await;
        server.sync_joined_room(&client, group).await;
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(aliased).add_state_event(
                    f().room(aliased).canonical_alias(
                        Some(room_alias_id!("#talk:localhost").to_owned()),
                        vec![],
                    ),
                ),
            )
            .await;
        server
            .mock_sync()
            .ok_and_run(&client, |builder| {
                builder.add_global_account_data(
                    f().direct()
                        .add_user(user_id!("@bob:localhost"), dm)
                        .add_user(user_id!("@alice:localhost"), aliased),
                );
            })
            .await;

        let mut addresses: Vec<(String, String)> = forward_targets(&client)
            .await
            .into_iter()
            .map(|room| (room.id, room.main_handle))
            .collect();
        addresses.sort();

        assert_eq!(
            addresses,
            [
                (aliased.to_string(), "#talk:localhost".to_owned()),
                (dm.to_string(), "@bob:localhost".to_owned()),
                (group.to_string(), group.to_string()),
            ]
        );
    }

    #[async_test]
    async fn test_one_user_dms_share_target() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let (first, second) = (room_id!("!one:localhost"), room_id!("!two:localhost"));
        server.sync_joined_room(&client, first).await;
        server.sync_joined_room(&client, second).await;
        server
            .mock_sync()
            .ok_and_run(&client, |builder| {
                builder.add_global_account_data(
                    EventFactory::new()
                        .sender(*ALICE)
                        .direct()
                        .add_user(user_id!("@bob:localhost"), first)
                        .add_user(user_id!("@bob:localhost"), second),
                );
            })
            .await;

        let mut addresses: Vec<(String, String)> = forward_targets(&client)
            .await
            .into_iter()
            .map(|room| (room.id, room.main_handle))
            .collect();
        addresses.sort();

        assert_eq!(
            addresses,
            [
                (first.to_string(), "@bob:localhost".to_owned()),
                (second.to_string(), "@bob:localhost".to_owned()),
            ]
        );
    }
}
