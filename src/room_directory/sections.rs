//! An empty field shows rooms of joined spaces that the user hasn't joined, and rooms the user
//! looked at, in two sections. Each loads once per dialog, with a limit on requests.

use adw::subclass::prelude::*;
use futures_util::StreamExt;
use matrix_sdk::ruma::{OwnedRoomOrAliasId, OwnedServerName, RoomOrAliasId};
use matrix_sdk::Client;

use super::RoomDirectoryDialog;
use crate::domain::directory::PublicRoom;

// Maximum number of joined spaces whose rooms the section reads, and of rooms it shows.
const SPACES_READ: usize = 3;
const RUNG_ROOMS: usize = 8;
// How many requests a section runs at once.
const AT_ONCE: usize = 3;

impl RoomDirectoryDialog {
    fn keep_section(&self, rooms: Vec<Routed>, spaces: bool) {
        {
            let mut state = self.imp().state.borrow_mut();
            for (room, via) in &rooms {
                if !via.is_empty() {
                    state.routes.insert(room.room_id.to_string(), via.clone());
                }
            }
            let rooms: Vec<PublicRoom> = rooms.into_iter().map(|(room, _)| room).collect();
            if spaces {
                state.spaces = rooms;
            } else {
                state.looked = rooms;
            }
        }
        self.refill();
    }

    /// Both sections, once.
    pub(super) fn load_sections(&self) {
        if self.imp().sections_asked.replace(true) {
            return;
        }
        let Some(client) = self.client() else {
            return;
        };
        let looked = crate::settings::directory_looked_at();
        let for_spaces = client.clone();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { space_rooms(&for_spaces).await },
            |dialog, rooms| {
                dialog.keep_section(rooms, true);
            },
        );
        crate::support::widgets::on_tokio_ok(
            self,
            async move { looked_at(&client, looked).await },
            |dialog, rooms| {
                dialog.keep_section(rooms, false);
            },
        );
    }
}

// A room with the servers a join of it goes through.
type Routed = (PublicRoom, Vec<OwnedServerName>);

// Each takes the route of its space, which the joined space's store knows.
async fn space_rooms(client: &Client) -> Vec<Routed> {
    let spaces: Vec<matrix_sdk::Room> = client
        .joined_rooms()
        .into_iter()
        .filter(|room| room.is_space())
        .take(SPACES_READ)
        .collect();
    let pages: Vec<Vec<Routed>> = futures_util::stream::iter(spaces)
        .map(|space| {
            let client = client.clone();
            async move {
                let via = space.route().await.unwrap_or_default();
                crate::matrix::public_hierarchy(&client, space.room_id().to_owned(), None)
                    .await
                    .map(|page| {
                        page.rooms
                            .into_iter()
                            .map(|(room, _)| {
                                let mut routes = page
                                    .routes
                                    .get(room.room_id.as_str())
                                    .cloned()
                                    .unwrap_or_default();
                                for server in &via {
                                    if !routes.contains(server) {
                                        routes.push(server.clone());
                                    }
                                }
                                (room, routes)
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            }
        })
        .buffered(AT_ONCE)
        .collect()
        .await;
    let mut out: Vec<Routed> = Vec::new();
    for (room, via) in pages.into_iter().flatten() {
        let joined = client
            .get_room(&room.room_id)
            .is_some_and(|known| known.state() == matrix_sdk::RoomState::Joined);
        if !joined && !out.iter().any(|(seen, _)| seen.room_id == room.room_id) {
            out.push((room, via));
        }
        if out.len() >= RUNG_ROOMS {
            break;
        }
    }
    out
}

// In the kept order. Each goes through its alias and the routes its entry keeps. A room that
// doesn't answer is dropped.
async fn looked_at(client: &Client, kept: Vec<String>) -> Vec<Routed> {
    let entries = crate::domain::directory::looked_at::entries(&kept);
    let rooms: Vec<Option<Routed>> =
        futures_util::stream::iter(entries.into_iter().take(RUNG_ROOMS))
            .map(|entry| {
                let client = client.clone();
                async move {
                    // The ID first. An alias can move to another room or disappear.
                    let target = OwnedRoomOrAliasId::try_from(entry.room_id.as_str()).ok()?;
                    let mut via: Vec<OwnedServerName> = entry
                        .via
                        .iter()
                        .filter_map(|server| OwnedServerName::try_from(server.as_str()).ok())
                        .collect();
                    if let Some(server) = matrix_sdk::ruma::RoomId::parse(&entry.room_id)
                        .ok()
                        .and_then(|id| id.server_name().map(ToOwned::to_owned))
                    {
                        if !via.contains(&server) {
                            via.push(server);
                        }
                    }
                    let mut room = room_at(&client, &target, via.clone()).await?;
                    // A room that no summary described keeps the alias it had.
                    if room.display_name == entry.room_id {
                        if let Some(alias) = entry.alias.as_deref().and_then(|alias| {
                            matrix_sdk::ruma::OwnedRoomAliasId::try_from(alias).ok()
                        }) {
                            room.display_name = alias.to_string();
                            room.alias = Some(alias);
                        }
                    }
                    Some((room, via))
                }
            })
            .buffered(AT_ONCE)
            .collect()
            .await;
    rooms.into_iter().flatten().collect()
}

/// Its room summary. An alias resolves to its room ID. An ID gives a row with only the ID.
pub(super) async fn room_at(
    client: &Client,
    target: &RoomOrAliasId,
    via: Vec<OwnedServerName>,
) -> Option<PublicRoom> {
    if let crate::matrix::SummaryResult::Summary(summary) =
        crate::matrix::room_summary(client, target, via).await
    {
        if let Some(room) = summary.to_public_room() {
            return Some(room);
        }
    }
    if let Ok(room_id) = matrix_sdk::ruma::RoomId::parse(target.as_str()) {
        return Some(PublicRoom::bare(room_id));
    }
    let alias = matrix_sdk::ruma::RoomAliasId::parse(target.as_str()).ok()?;
    let resolved = client.resolve_room_alias(&alias).await.ok()?;
    let mut room = PublicRoom::bare(resolved.room_id);
    room.display_name = alias.to_string();
    room.alias = Some(alias);
    Some(room)
}
