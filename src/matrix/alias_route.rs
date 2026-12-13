//! Routes a room alias link. The directory decides. A joined room claiming the alias counts only
//! when the directory can't answer (offline). An alias unknown to the directory means no room.

use std::time::Duration;

use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::ruma::{OwnedRoomId, RoomAliasId};
use matrix_sdk::{Client, RoomState};

const DIRECTORY_WAIT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AliasOpens {
    Room(OwnedRoomId),
    Join,
}

pub(crate) async fn alias_opens(client: &Client, alias: &RoomAliasId) -> AliasOpens {
    let resolved = tokio::time::timeout(DIRECTORY_WAIT, client.resolve_room_alias(alias)).await;
    match resolved {
        Ok(Ok(found)) => client
            .get_room(&found.room_id)
            // An invite opens its own prompt (see `domain::join_route`).
            .filter(|room| matches!(room.state(), RoomState::Joined | RoomState::Invited))
            .map_or(AliasOpens::Join, |room| {
                AliasOpens::Room(room.room_id().to_owned())
            }),
        Ok(Err(error)) if matches!(error.client_api_error_kind(), Some(ErrorKind::NotFound)) => {
            AliasOpens::Join
        }
        _ => claimant(client, alias).map_or(AliasOpens::Join, AliasOpens::Room),
    }
}

fn claimant(client: &Client, alias: &RoomAliasId) -> Option<OwnedRoomId> {
    client
        .joined_rooms()
        .into_iter()
        .find(|room| {
            room.canonical_alias().as_deref() == Some(alias)
                || room.alt_aliases().iter().any(|held| held == alias)
        })
        .map(|room| room.room_id().to_owned())
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::{room_alias_id, room_id, user_id, RoomVersionId};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::{async_test, JoinedRoomBuilder};

    use super::*;

    async fn client_with_a_claimant(server: &MatrixMockServer) -> Client {
        let fake = room_id!("!fake:localhost");
        let ana = user_id!("@alice:localhost");
        let client = server.client_builder().build().await;
        let f = EventFactory::new().room(fake);
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(fake)
                    .add_state_event(f.create(ana, RoomVersionId::V11))
                    .add_state_event(
                        f.canonical_alias(
                            Some(room_alias_id!("#room:localhost").to_owned()),
                            Vec::new(),
                        )
                        .sender(ana),
                    ),
            )
            .await;
        client
    }

    #[async_test]
    async fn test_false_claim_does_not_open() {
        let server = MatrixMockServer::new().await;
        let client = client_with_a_claimant(&server).await;
        server
            .mock_room_directory_resolve_alias()
            .ok("!real:localhost", Vec::new())
            .mount()
            .await;
        let opens = alias_opens(&client, room_alias_id!("#room:localhost")).await;
        assert_eq!(opens, AliasOpens::Join);
    }

    #[async_test]
    async fn test_invited_alias_opens_invite() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let invited = room_id!("!invited:localhost");
        server
            .sync_room(&client, matrix_sdk_test::InvitedRoomBuilder::new(invited))
            .await;
        server
            .mock_room_directory_resolve_alias()
            .ok("!invited:localhost", Vec::new())
            .mount()
            .await;
        let opens = alias_opens(&client, room_alias_id!("#invited:localhost")).await;
        assert_eq!(opens, AliasOpens::Room(invited.to_owned()));
    }

    #[async_test]
    async fn test_directory_naming_claimant_opens_it() {
        let server = MatrixMockServer::new().await;
        let client = client_with_a_claimant(&server).await;
        server
            .mock_room_directory_resolve_alias()
            .ok("!fake:localhost", Vec::new())
            .mount()
            .await;
        let opens = alias_opens(&client, room_alias_id!("#room:localhost")).await;
        assert_eq!(
            opens,
            AliasOpens::Room(room_id!("!fake:localhost").to_owned())
        );
    }

    #[async_test]
    async fn test_no_directory_answer_uses_claimant() {
        let server = MatrixMockServer::new().await;
        let client = client_with_a_claimant(&server).await;
        let opens = alias_opens(&client, room_alias_id!("#room:localhost")).await;
        assert_eq!(
            opens,
            AliasOpens::Room(room_id!("!fake:localhost").to_owned())
        );
    }

    #[async_test]
    async fn test_unknown_alias_opens_no_claimant() {
        let server = MatrixMockServer::new().await;
        let client = client_with_a_claimant(&server).await;
        server
            .mock_room_directory_resolve_alias()
            .not_found()
            .mount()
            .await;
        let opens = alias_opens(&client, room_alias_id!("#room:localhost")).await;
        assert_eq!(opens, AliasOpens::Join);
    }

    #[async_test]
    async fn test_no_claimant_offers_join() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let opens = alias_opens(&client, room_alias_id!("#nobody:localhost")).await;
        assert_eq!(opens, AliasOpens::Join);
    }
}
