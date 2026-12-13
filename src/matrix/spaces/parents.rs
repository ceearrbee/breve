//! Finds a room's spaces from its `m.space.parent` links and from `m.space.child` of joined spaces.
//! The main space is the parent marked `canonical`.

use std::collections::HashMap;

use matrix_sdk::deserialized_responses::SyncOrStrippedState;
use matrix_sdk::ruma::events::space::parent::SpaceParentEventContent;
use matrix_sdk::ruma::events::{StateEventType, SyncStateEvent};
use matrix_sdk::Room;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RoomSpace {
    pub id: String,
    pub name: String,
    pub main: bool,
    pub can_remove: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RoomSpaces {
    pub spaces: Vec<RoomSpace>,
    /// Needs power to send `m.space.parent` in the room.
    pub can_set_main: bool,
}

/// One entry per space, merging declared parents and holders. Main space first, then by name;
/// spaces the user isn't in last.
pub(crate) fn merge(
    declared: &[(String, bool)],
    holders: &[(String, String, bool)],
) -> Vec<RoomSpace> {
    let mut out: Vec<RoomSpace> = holders
        .iter()
        .map(|(id, name, can_remove)| RoomSpace {
            id: id.clone(),
            name: name.clone(),
            main: declared.iter().any(|(d, main)| d == id && *main),
            can_remove: *can_remove,
        })
        .collect();
    for (id, main) in declared {
        if !out.iter().any(|space| &space.id == id) {
            out.push(RoomSpace {
                id: id.clone(),
                name: id.clone(),
                main: *main,
                can_remove: false,
            });
        }
    }
    // A space shown by its ID, which the user is not in, goes after the named ones.
    out.sort_by_cached_key(|space| {
        (
            !space.main,
            space.name == space.id,
            crate::support::casefold::key(&space.name),
        )
    });
    out
}

/// An event with no `via` is a removed link.
pub(super) async fn declared_parents(room: &Room) -> HashMap<String, SpaceParentEventContent> {
    let Ok(events) = room
        .get_state_events_static::<SpaceParentEventContent>()
        .await
    else {
        return HashMap::new();
    };
    events
        .into_iter()
        .filter_map(|raw| match raw.deserialize() {
            Ok(SyncOrStrippedState::Sync(SyncStateEvent::Original(event)))
                if !event.content.via.is_empty() =>
            {
                Some((event.state_key.to_string(), event.content))
            }
            _ => None,
        })
        .collect()
}

pub(crate) async fn declared_parent_ids(room: &Room) -> Vec<(String, bool)> {
    declared_parents(room)
        .await
        .into_iter()
        .map(|(id, content)| (id, content.canonical))
        .collect()
}

pub(crate) async fn room_spaces(room: &Room) -> RoomSpaces {
    let declared = declared_parent_ids(room).await;
    let mut holders = Vec::new();
    for space in room.client().joined_rooms() {
        if !space.is_space() {
            continue;
        }
        if super::child_ids(&space)
            .await
            .contains(room.room_id().as_str())
        {
            holders.push((
                space.room_id().to_string(),
                crate::matrix::room_label(&space),
                super::can_manage_space(&space).await,
            ));
        }
    }
    let can_set_main = room
        .power_levels_or_default()
        .await
        .user_can_send_state(room.own_user_id(), StateEventType::SpaceParent);
    RoomSpaces {
        spaces: merge(&declared, &holders),
        can_set_main,
    }
}

/// Makes `space_id` the only main space. A space the room doesn't declare yet gets a new
/// `m.space.parent` with the space's servers.
pub(crate) async fn set_main_space(room: &Room, space_id: &str) -> Result<(), String> {
    let client = room.client();
    let updates = room.subscribe_to_updates();
    let mut declared = declared_parents(room).await;
    if !declared.contains_key(space_id) {
        let parsed = matrix_sdk::ruma::RoomId::parse(space_id).map_err(|e| e.to_string())?;
        let space = client
            .get_room(&parsed)
            .ok_or_else(|| "the space is not on this device".to_owned())?;
        declared.insert(
            space_id.to_owned(),
            SpaceParentEventContent::new(super::link_servers(&space).await),
        );
    }
    // New main space first, so a failure after it leaves two main spaces, never none.
    let mut order: Vec<(String, SpaceParentEventContent)> = declared.into_iter().collect();
    order.sort_by_key(|(id, _)| id != space_id);
    for (id, mut content) in order {
        let main = id == space_id;
        if content.canonical == main && id != space_id {
            continue;
        }
        content.canonical = main;
        let key = matrix_sdk::ruma::OwnedRoomId::try_from(id.as_str())
            .map_err(|error| error.to_string())?;
        room.send_state_event_for_key(&key, content)
            .await
            .map_err(|error| error.to_string())?;
    }
    super::until_echo(updates, super::ECHO_WAIT, || async {
        !only_main(&declared_parents(room).await, space_id)
    })
    .await;
    Ok(())
}

fn only_main(parents: &HashMap<String, SpaceParentEventContent>, space_id: &str) -> bool {
    parents
        .iter()
        .all(|(id, content)| content.canonical == (id == space_id))
        && parents.contains_key(space_id)
}

const NEW_ROOM_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// After an upgrade, each joined space that lists `old` and that the user can change lists `new`
/// instead. A refusing space keeps the old room and the log says so.
pub(crate) async fn carry_into_spaces(
    client: &matrix_sdk::Client,
    old: &matrix_sdk::ruma::RoomId,
    new: &matrix_sdk::ruma::RoomId,
) {
    if tokio::time::timeout(NEW_ROOM_WAIT, client.await_room_remote_echo(new))
        .await
        .is_err()
    {
        tracing::warn!("upgraded room did not arrive; no space lists it");
        return;
    }
    for space in client.joined_rooms() {
        move_child(client, &space, old, new).await;
    }
}

pub(super) async fn move_child(
    client: &matrix_sdk::Client,
    space: &Room,
    old: &matrix_sdk::ruma::RoomId,
    new: &matrix_sdk::ruma::RoomId,
) {
    if !space.is_space() || !super::can_manage_space(space).await {
        return;
    }
    if !super::child_ids(space).await.contains(old.as_str()) {
        return;
    }
    if let Err(error) = super::add_room_like(client, space.room_id(), new, old).await {
        tracing::warn!(%error, "space did not accept upgraded room");
        return;
    }
    if let Err(error) = super::remove_room_from_space(client, space.room_id(), old).await {
        tracing::warn!(%error, "space still lists old room next to upgraded one");
    }
}

#[cfg(test)]
mod tests {
    use super::merge;

    // The new main space's echo can come before the old main space's.
    #[test]
    fn only_main_space_is_detected() {
        use matrix_sdk::ruma::events::space::parent::SpaceParentEventContent;
        let link = |main: bool| {
            let mut content =
                SpaceParentEventContent::new(vec![matrix_sdk::ruma::server_name!("x").to_owned()]);
            content.canonical = main;
            content
        };
        let parents = |a: bool, b: bool| {
            std::collections::HashMap::from([
                ("!a:example.org".to_owned(), link(a)),
                ("!b:example.org".to_owned(), link(b)),
            ])
        };
        assert!(super::only_main(&parents(false, true), "!b:example.org"));
        assert!(!super::only_main(&parents(true, true), "!b:example.org"));
        assert!(!super::only_main(&parents(true, false), "!b:example.org"));
    }

    #[test]
    fn main_space_first_without_duplicates() {
        let declared = vec![("!w".to_owned(), true), ("!gone".to_owned(), false)];
        let holders = vec![
            ("!g".to_owned(), "Games".to_owned(), true),
            ("!w".to_owned(), "Weekly".to_owned(), false),
        ];
        let spaces = merge(&declared, &holders);
        let ids: Vec<&str> = spaces.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["!w", "!g", "!gone"]);
        assert!(spaces[0].main && !spaces[1].main);
        assert!(spaces[1].can_remove && !spaces[0].can_remove);
        assert_eq!(spaces[2].name, "!gone", "unjoined space shows ID");
        assert!(!spaces[2].can_remove);
    }

    #[test]
    fn no_space_has_none() {
        assert!(merge(&[], &[]).is_empty());
    }
}
