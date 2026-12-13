//! Reads of the `m.space.child` graph: children, descendants, ancestors and bulk-action targets.

use std::collections::{HashMap, HashSet};

use matrix_sdk::deserialized_responses::SyncOrStrippedState;
use matrix_sdk::ruma::events::space::child::SpaceChildEventContent;
use matrix_sdk::ruma::events::SyncStateEvent;
use matrix_sdk::{Room, RoomState};

/// An entry with no `via` is a removed child. Empty on error.
pub(crate) async fn child_ids(space: &Room) -> HashSet<String> {
    child_links(space).await.into_keys().collect()
}

/// Children with their `order` key if valid (ruma drops one the spec forbids). Empty on error.
pub(super) async fn child_links(space: &Room) -> HashMap<String, Option<String>> {
    read_child_links(space).await.unwrap_or_default()
}

pub(super) async fn read_child_links(
    space: &Room,
) -> Result<HashMap<String, Option<String>>, String> {
    let events = space
        .get_state_events_static::<SpaceChildEventContent>()
        .await
        .map_err(|error| {
            tracing::warn!(%error, "failed to read space children");
            error.to_string()
        })?;

    Ok(events
        .into_iter()
        .filter_map(|raw| match raw.deserialize() {
            Ok(SyncOrStrippedState::Sync(SyncStateEvent::Original(event)))
                if !event.content.via.is_empty() =>
            {
                let order = event.content.order.map(|order| order.to_string());
                Some((event.state_key.to_string(), order))
            }
            Ok(SyncOrStrippedState::Stripped(event)) => {
                let order = event.content.order.map(|order| order.to_string());
                Some((event.state_key.to_string(), order))
            }
            _ => None,
        })
        .collect())
}

/// A cycle of spaces ends at the first space seen twice. Direct messages stay in, and callers that
/// change rooms filter them out.
pub(crate) async fn descendant_ids(space: &Room) -> HashSet<String> {
    let client = space.client();
    let mut seen = HashSet::from([space.room_id().to_string()]);
    let mut out = HashSet::new();
    let mut queue = vec![space.clone()];
    while let Some(next) = queue.pop() {
        for id in child_ids(&next).await {
            if !seen.insert(id.clone()) {
                continue;
            }
            out.insert(id.clone());
            let joined_space = crate::matrix::room_by_id(&client, &id)
                .filter(|room| room.is_space() && room.state() == RoomState::Joined);
            if let Some(room) = joined_space {
                queue.push(room);
            }
        }
    }
    out
}

/// Targets of Mute Space and Mark Space Read: [`descendant_ids`] without direct messages, which
/// any space admin can list in a space.
pub(crate) async fn bulk_room_ids(space: &Room) -> HashSet<String> {
    let client = space.client();
    let mut out = HashSet::new();
    for id in descendant_ids(space).await {
        let room = crate::matrix::room_by_id(&client, &id);
        match room {
            Some(room) if counts_as_direct(&room).await => {}
            _ => {
                out.insert(id);
            }
        }
    }
    out
}

// An unreadable direct flag counts as direct, so a bulk action leaves the room alone.
async fn counts_as_direct(room: &Room) -> bool {
    room.is_direct().await.unwrap_or(true)
}

/// Joined children with the names of the other joined spaces that hold them, for Leave Space.
/// Sub-spaces and direct messages are left out.
pub(crate) async fn joined_children_elsewhere(space: &Room) -> Vec<(Room, Vec<String>)> {
    let client = space.client();
    let mut others = Vec::new();
    for other in client.joined_rooms() {
        if other.is_space() && other.room_id() != space.room_id() {
            let ids = child_ids(&other).await;
            others.push((crate::matrix::room_label(&other), ids));
        }
    }
    let mut out = Vec::new();
    for id in child_ids(space).await {
        let Some(room) = crate::matrix::room_by_id(&client, &id) else {
            continue;
        };
        if room.state() != RoomState::Joined || room.is_space() || counts_as_direct(&room).await {
            continue;
        }
        let names = others
            .iter()
            .filter(|(_, ids)| ids.contains(&id))
            .map(|(name, _)| name.clone())
            .collect();
        out.push((room, names));
    }
    out.sort_by_cached_key(|(room, _)| {
        let label = crate::support::casefold::key(&crate::matrix::room_label(room));
        (label, room.room_id().to_owned())
    });
    out
}

/// Joined spaces above `space`, where adding one of them to `space` makes a cycle.
pub(crate) async fn ancestor_ids(space: &Room) -> HashSet<String> {
    let own = space.room_id().to_string();
    let mut out = HashSet::new();
    for other in space.client().joined_space_rooms() {
        if other.room_id() != space.room_id() && descendant_ids(&other).await.contains(&own) {
            out.insert(other.room_id().to_string());
        }
    }
    out
}
