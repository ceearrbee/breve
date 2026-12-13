//! Joined rooms that can go into a space, and adding several at once.

use matrix_sdk::{Client, Room};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SpaceCandidate {
    pub id: String,
    pub name: String,
    pub is_space: bool,
    pub is_direct: bool,
}

pub(crate) async fn space_candidates(client: &Client) -> Vec<SpaceCandidate> {
    let mut out = Vec::new();
    for room in client.joined_rooms() {
        out.push(SpaceCandidate {
            id: room.room_id().to_string(),
            name: crate::matrix::room_label(&room),
            is_space: room.is_space(),
            is_direct: room.is_direct().await.unwrap_or(false),
        });
    }
    out
}

/// Adds rooms one at a time, paced like Join All (a rate limit waits and retries). Returns the
/// IDs the homeserver refused.
pub(crate) async fn add_rooms_to_space(space: &Room, ids: &[String]) -> Vec<String> {
    let client = space.client();
    let space_id = space.room_id().to_owned();
    let outcomes = super::super::bulk::paced_outcomes(
        ids.to_vec(),
        super::super::bulk::PACING,
        |id: String| {
            let (client, space_id) = (client.clone(), space_id.clone());
            async move {
                let room_id = matrix_sdk::ruma::RoomId::parse(&id)
                    .map_err(|_| super::super::bulk::Retry::Never)?;
                super::add_room_to_space(&client, &space_id, &room_id)
                    .await
                    .map_err(|error| {
                        tracing::warn!(%error, "failed to add room to space");
                        super::super::bulk::Retry::of(&error)
                    })
            }
        },
    )
    .await;
    ids.iter()
        .zip(outcomes)
        .filter(|(_, went)| !went)
        .map(|(id, _)| id.clone())
        .collect()
}
