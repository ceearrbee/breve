//! Names the room, space, sender and avatar of a notification the way the roster does.
//! A contact nickname wins, then the cleaned name, then the user ID.

use matrix_sdk::media::{MediaFormat, MediaRequestParameters};
use matrix_sdk::ruma::events::room::MediaSource;
use matrix_sdk::ruma::events::GlobalAccountDataEventType;
use matrix_sdk::{Client, Room};

// Account data type of `crate::contacts`, read as JSON so this layer needs no UI module, and a
// test keeps the two equal.
const CONTACTS_EVENT: &str = "io.github.ceearrbee.contacts";

/// Contact nicknames by user ID, from the local store. Empty when none loaded.
pub(super) async fn nicknames(client: &Client) -> serde_json::Value {
    client
        .account()
        .account_data_raw(GlobalAccountDataEventType::from(CONTACTS_EVENT))
        .await
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(raw.json().get()).ok())
        .unwrap_or_default()
}

/// Trimmed, or `None` when unset.
pub(super) fn nickname_in(cards: &serde_json::Value, user_id: &str) -> Option<String> {
    cards
        .get("cards")?
        .get(user_id)?
        .get("nickname")?
        .as_str()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(super::super::clean_name)
        .filter(|name| !name.trim().is_empty())
}

/// Nickname, else name (with the user ID if ambiguous), else the user ID.
pub(super) fn user_name_in(
    cards: &serde_json::Value,
    user: &matrix_sdk::ruma::UserId,
    member: Option<&matrix_sdk::room::RoomMember>,
) -> String {
    user_name_for(
        cards,
        user,
        member.and_then(|member| member.display_name()),
        member.is_some_and(|member| member.name_ambiguous()),
    )
}

fn user_name_for(
    cards: &serde_json::Value,
    user: &matrix_sdk::ruma::UserId,
    display_name: Option<&str>,
    ambiguous: bool,
) -> String {
    nickname_in(cards, user.as_str())
        .unwrap_or_else(|| super::super::name_or_id_marked(display_name, ambiguous, user.as_str()))
}

/// A DM takes the nickname of the other user.
pub(super) fn room_name(room: &Room, cards: &serde_json::Value) -> String {
    let server = super::super::room_label(room);
    if !room.is_dm() {
        return server;
    }
    super::super::dm_partner(room)
        .and_then(|partner| nickname_in(cards, partner.as_str()))
        .unwrap_or(server)
}

/// The space follows its switch. `layout` must already be [`super::layout::about_the_room`].
pub(super) async fn room_heading(
    room: &Room,
    cards: &serde_json::Value,
    layout: super::layout::Layout,
) -> (String, String) {
    let name = room_name(room, cards);
    let is_dm = room.is_dm();
    let space = if layout.space && !is_dm {
        space_name(room).await
    } else {
        None
    };
    let title = super::layout::title(&name, space.as_deref(), &name, is_dm, layout);
    (title, name)
}

/// A DM with no room avatar takes the other user's, like the roster. The room summary names the
/// newest.
pub(super) async fn room_or_partner_avatar(
    room: &Room,
    format: MediaFormat,
) -> matrix_sdk::Result<Option<Vec<u8>>> {
    if room.avatar_url().is_some() {
        return room.avatar(format).await;
    }
    let Some(partner) = room
        .is_dm()
        .then(|| super::super::dm_partner(room))
        .flatten()
    else {
        return Ok(None);
    };
    let hero = room
        .clone_info()
        .heroes()
        .iter()
        .find(|hero| hero.user_id == partner)
        .and_then(|hero| hero.avatar_url.clone());
    let url = match hero {
        Some(url) => url,
        None => match room.get_member_no_sync(&partner).await? {
            Some(member) => match member.avatar_url() {
                Some(url) => url.to_owned(),
                None => return Ok(None),
            },
            None => return Ok(None),
        },
    };
    let request = MediaRequestParameters {
        source: MediaSource::Plain(url),
        format,
    };
    room.client()
        .media()
        .get_media_content(&request, true)
        .await
        .map(Some)
}

/// A joined space that lists the room as a child: the main space first, then other declared
/// parents, then any by name. A parent link alone does not count: any room can name any space as
/// its parent.
pub(super) async fn space_name(room: &Room) -> Option<String> {
    let client = room.client();
    let mut declared = Vec::new();
    for (id, main) in super::super::spaces::declared_parent_ids(room).await {
        let Some(space) = crate::matrix::room_by_id(&client, &id) else {
            continue;
        };
        if let Some(name) = holder_name(&space, room).await {
            declared.push((!main, crate::support::casefold::key(&name), name));
        }
    }
    if declared.is_empty() {
        // No declared parent holds the room, so read the child lists of every joined space.
        for space in client.joined_rooms() {
            if let Some(name) = holder_name(&space, room).await {
                declared.push((true, crate::support::casefold::key(&name), name));
            }
        }
    }
    declared.into_iter().min().map(|(_, _, name)| name)
}

// Only an explicit name counts. A computed one ("Empty Room", hero names, the ID) says nothing
// about the space.
async fn holder_name(space: &Room, room: &Room) -> Option<String> {
    if !space.is_space() || space.state() != matrix_sdk::RoomState::Joined {
        return None;
    }
    let name = super::super::shown_name(space.name().as_deref())?;
    super::super::spaces::child_ids(space)
        .await
        .contains(room.room_id().as_str())
        .then_some(name)
}

#[cfg(test)]
mod tests {
    use super::{nickname_in, user_name_for, user_name_in};
    use serde_json::json;

    #[test]
    fn contacts_type_matches_writer() {
        use matrix_sdk::ruma::events::StaticEventContent;
        assert_eq!(
            crate::contacts::ContactsEventContent::TYPE,
            super::CONTACTS_EVENT
        );
    }

    #[test]
    fn nickname_read_trimmed_cleaned() {
        let cards = json!({"cards": {
            "@alice:example.org": {"nickname": "  Alice B  "},
            "@bob:example.org": {"nickname": "   "},
            "@carol:example.org": {"note": "no name"},
            "@dave:example.org": {"nickname": "\u{202E}Di"},
        }});
        assert_eq!(
            nickname_in(&cards, "@alice:example.org").as_deref(),
            Some("Alice B")
        );
        assert_eq!(nickname_in(&cards, "@bob:example.org"), None);
        assert_eq!(nickname_in(&cards, "@carol:example.org"), None);
        assert_eq!(
            nickname_in(&cards, "@dave:example.org").as_deref(),
            Some("Di")
        );
        assert_eq!(nickname_in(&cards, "@none:example.org"), None);
        assert_eq!(
            nickname_in(&serde_json::Value::Null, "@alice:example.org"),
            None
        );
    }

    // A member with no name shows the full user ID. A bare localpart would make "alice" on any
    // server look like one user.
    #[test]
    fn person_name_nickname_then_id() {
        use matrix_sdk::ruma::user_id;
        let cards = json!({"cards": {"@alice:example.org": {"nickname": "Mum"}}});
        assert_eq!(
            user_name_in(&cards, user_id!("@alice:example.org"), None),
            "Mum"
        );
        assert_eq!(
            user_name_in(&cards, user_id!("@bob:example.org"), None),
            "@bob:example.org"
        );
    }

    #[test]
    fn shared_name_carries_id() {
        use matrix_sdk::ruma::user_id;
        let none = serde_json::Value::Null;
        let alice = user_id!("@alice:evil.org");
        assert_eq!(
            user_name_for(&none, alice, Some("Alice"), true),
            "Alice (@alice:evil.org)"
        );
        assert_eq!(user_name_for(&none, alice, Some("Alice"), false), "Alice");
    }
}
