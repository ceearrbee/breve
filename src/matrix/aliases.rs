//! Alternative aliases in `m.room.canonical_alias`. Adding a local alias publishes it to the
//! directory first and removing one clears both. Other homeservers own their directories.

use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::OwnedRoomAliasId;
use matrix_sdk::Room;

use super::RoomSettingsError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RoomAliases {
    pub main: Option<String>,
    pub others: Vec<String>,
    pub can_edit: bool,
}

pub(crate) async fn room_aliases(room: &Room) -> RoomAliases {
    let power = room.power_levels_or_default().await;
    RoomAliases {
        main: room.canonical_alias().map(|alias| alias.to_string()),
        others: room.alt_aliases().iter().map(ToString::to_string).collect(),
        can_edit: power.user_can_send_state(room.own_user_id(), StateEventType::RoomCanonicalAlias),
    }
}

/// Accepts `#name:server` or a bare name on the homeserver `own` and rejects whitespace.
pub(crate) fn parse_alias(input: &str, own: &str) -> Option<OwnedRoomAliasId> {
    let input = input.trim();
    if input.is_empty() || input.contains(char::is_whitespace) {
        return None;
    }
    let full = match (input.starts_with('#'), input.contains(':')) {
        (true, true) => input.to_owned(),
        // `#team` is a name on the user's homeserver, like `team`.
        (true, false) => format!("{input}:{own}"),
        (false, true) => format!("#{input}"),
        (false, false) => format!("#{input}:{own}"),
    };
    OwnedRoomAliasId::try_from(full).ok()
}

// `None` when `alias` is already listed or is the main address.
fn with_added(
    others: &[OwnedRoomAliasId],
    main: Option<&OwnedRoomAliasId>,
    alias: &OwnedRoomAliasId,
) -> Option<Vec<OwnedRoomAliasId>> {
    if main == Some(alias) || others.contains(alias) {
        return None;
    }
    let mut list = others.to_vec();
    list.push(alias.clone());
    Some(list)
}

/// Main and alternative aliases from the homeserver. The local store lags behind recent changes,
/// and a list built from it would undo them.
pub(crate) async fn fetch_aliases(
    room: &Room,
) -> Result<(Option<OwnedRoomAliasId>, Vec<OwnedRoomAliasId>), RoomSettingsError> {
    use matrix_sdk::ruma::events::room::canonical_alias::RoomCanonicalAliasEventContent;
    match super::state_fetch::fetch::<RoomCanonicalAliasEventContent>(room).await {
        super::state_fetch::Fetched::Present(content) => Ok((content.alias, content.alt_aliases)),
        super::state_fetch::Fetched::Absent => Ok((None, Vec::new())),
        super::state_fetch::Fetched::Unknown => Err(RoomSettingsError::NotRead),
    }
}

pub(crate) async fn add_alias(room: &Room, input: &str) -> Result<(), RoomSettingsError> {
    let own = room.own_user_id().server_name();
    let alias = parse_alias(input, own.as_str()).ok_or(RoomSettingsError::Alias)?;
    let (main, others) = fetch_aliases(room).await?;
    if with_added(&others, main.as_ref(), &alias).is_none() {
        return Err(RoomSettingsError::AlreadyListed);
    }
    let privacy = room.privacy_settings();
    // `published` is false when the alias already leads somewhere.
    let published =
        alias.server_name() == own && privacy.publish_room_alias_in_room_directory(&alias).await?;
    if !published && room.client().resolve_room_alias(&alias).await?.room_id != room.room_id() {
        return Err(RoomSettingsError::AliasTaken);
    }
    // This reads the list again before the write. Another admin may have changed it meanwhile.
    let written = match fetch_aliases(room).await {
        Ok((main, others)) => {
            let list = with_added(&others, main.as_ref(), &alias).unwrap_or(others);
            privacy
                .update_canonical_alias(main, list)
                .await
                .map_err(RoomSettingsError::from)
        }
        Err(error) => Err(error),
    };
    if let Err(error) = written {
        // Roll back the directory entry this call made, or it would hold an alias no room lists.
        if published {
            if let Err(error) = room.client().remove_room_alias(&alias).await {
                // The error text can include the request path, which names the alias.
                let status = error.as_client_api_error().map(|api| api.status_code);
                tracing::warn!(?status, "new address remains in directory");
            }
        }
        return Err(error);
    }
    Ok(())
}

pub(crate) async fn remove_alias(room: &Room, alias: &str) -> Result<(), RoomSettingsError> {
    let alias = OwnedRoomAliasId::try_from(alias).map_err(|_| RoomSettingsError::Alias)?;
    let (main, others) = fetch_aliases(room).await?;
    let list: Vec<OwnedRoomAliasId> = others.into_iter().filter(|other| *other != alias).collect();
    // If the alias is also the main one, only its copy in the list goes and the directory
    // entry stays.
    let leads_here = main.as_ref() != Some(&alias) && directory_leads_here(room, &alias).await?;
    let privacy = room.privacy_settings();
    privacy.update_canonical_alias(main, list).await?;
    remove_from_directory(room, &alias, leads_here).await
}

/// Makes a listed alias the main one. The old main moves to the alternatives. No directory entry
/// changes.
pub(crate) async fn make_main(room: &Room, alias: &str) -> Result<(), RoomSettingsError> {
    let alias = OwnedRoomAliasId::try_from(alias).map_err(|_| RoomSettingsError::Alias)?;
    let (main, others) = fetch_aliases(room).await?;
    if main.as_ref() == Some(&alias) {
        return Ok(());
    }
    let list = main_swapped(others, main, &alias);
    room.privacy_settings()
        .update_canonical_alias(Some(alias), list)
        .await?;
    Ok(())
}

fn main_swapped(
    others: Vec<OwnedRoomAliasId>,
    old_main: Option<OwnedRoomAliasId>,
    alias: &OwnedRoomAliasId,
) -> Vec<OwnedRoomAliasId> {
    old_main
        .into_iter()
        .chain(others)
        .filter(|other| other != alias)
        .fold(Vec::new(), |mut list, other| {
            if !list.contains(&other) {
                list.push(other);
            }
            list
        })
}

/// Whether `alias` is in our homeserver's directory and leads to `room`. Other homeservers own
/// their directories, and an alias that leads elsewhere isn't ours. Runs before any write.
pub(crate) async fn directory_leads_here(
    room: &Room,
    alias: &matrix_sdk::ruma::RoomAliasId,
) -> Result<bool, RoomSettingsError> {
    if alias.server_name() != room.own_user_id().server_name() {
        return Ok(false);
    }
    match room.client().resolve_room_alias(alias).await {
        Ok(found) => Ok(found.room_id == room.room_id()),
        Err(error) if matches!(error.client_api_error_kind(), Some(ErrorKind::NotFound)) => {
            Ok(false)
        }
        Err(error) => Err(error.into()),
    }
}

pub(crate) async fn remove_from_directory(
    room: &Room,
    alias: &matrix_sdk::ruma::RoomAliasId,
    leads_here: bool,
) -> Result<(), RoomSettingsError> {
    if leads_here {
        room.privacy_settings()
            .remove_room_alias_from_room_directory(alias)
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::{owned_room_alias_id, OwnedRoomAliasId};

    use super::{main_swapped, parse_alias, with_added};

    #[test]
    fn old_main_moves_to_others() {
        let old = owned_room_alias_id!("#old:example.org");
        let new = owned_room_alias_id!("#new:example.org");
        let other = owned_room_alias_id!("#other:example.org");
        assert_eq!(
            main_swapped(vec![new.clone(), other.clone()], Some(old.clone()), &new),
            vec![old.clone(), other.clone()]
        );
        assert_eq!(
            main_swapped(vec![new.clone()], None, &new),
            Vec::<OwnedRoomAliasId>::new()
        );
        assert_eq!(
            main_swapped(vec![old.clone(), new.clone()], Some(old.clone()), &new),
            vec![old],
            "no address shows twice"
        );
    }

    #[test]
    fn bare_name_takes_own_server() {
        assert_eq!(
            parse_alias(" team ", "example.org"),
            Some(owned_room_alias_id!("#team:example.org"))
        );
        assert_eq!(
            parse_alias("#team:matrix.org", "example.org"),
            Some(owned_room_alias_id!("#team:matrix.org"))
        );
        assert_eq!(
            parse_alias("#team", "example.org"),
            Some(owned_room_alias_id!("#team:example.org"))
        );
        assert_eq!(
            parse_alias("team:matrix.org", "example.org"),
            Some(owned_room_alias_id!("#team:matrix.org"))
        );
        assert_eq!(parse_alias("", "example.org"), None);
        assert_eq!(parse_alias("#no server", "example.org"), None);
        assert_eq!(parse_alias("two words", "example.org"), None);
        assert_eq!(parse_alias("#two words:example.org", "example.org"), None);
    }

    #[test]
    fn address_is_listed_once() {
        let main = owned_room_alias_id!("#main:example.org");
        let other = owned_room_alias_id!("#other:example.org");
        let others: Vec<OwnedRoomAliasId> = vec![other.clone()];
        assert_eq!(with_added(&others, Some(&main), &main), None);
        assert_eq!(with_added(&others, Some(&main), &other), None);
        let new = owned_room_alias_id!("#new:example.org");
        assert_eq!(
            with_added(&others, Some(&main), &new),
            Some(vec![other, new])
        );
    }
}

#[cfg(test)]
mod directory_tests {
    use matrix_sdk::ruma::{room_alias_id, room_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;

    use super::{add_alias, directory_leads_here, remove_alias, remove_from_directory};

    async fn mock_alt_aliases(server: &MatrixMockServer, alt: &[&str]) {
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path_regex(
                r"/rooms/.*/state/m\.room\.canonical_alias",
            ))
            .respond_with(
                wiremock::ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({ "alt_aliases": alt })),
            )
            .mount(server.server())
            .await;
    }

    #[async_test]
    async fn test_change_uses_server_list() {
        let server = MatrixMockServer::new().await;
        let room =
            crate::test_support::mock_joined_room(&server, room_id!("!here:localhost")).await;
        mock_alt_aliases(&server, &["#first:localhost"]).await;
        server
            .mock_room_directory_resolve_alias()
            .not_found()
            .mount()
            .await;
        server
            .mock_room_directory_create_room_alias()
            .ok()
            .mount()
            .await;
        server
            .mock_room_send_state()
            .for_type(matrix_sdk::ruma::events::StateEventType::RoomCanonicalAlias)
            .body_matches_partial_json(serde_json::json!({
                "alt_aliases": ["#first:localhost", "#second:localhost"]
            }))
            .ok(matrix_sdk::ruma::owned_event_id!("$add"))
            .expect(1)
            .mount()
            .await;
        add_alias(&room, "second")
            .await
            .expect("the address is added");
    }

    #[async_test]
    async fn test_refused_write_rolls_back() {
        let server = MatrixMockServer::new().await;
        let room =
            crate::test_support::mock_joined_room(&server, room_id!("!here:localhost")).await;
        mock_alt_aliases(&server, &[]).await;
        server
            .mock_room_directory_resolve_alias()
            .not_found()
            .mount()
            .await;
        server
            .mock_room_directory_create_room_alias()
            .ok()
            .expect(1)
            .mount()
            .await;
        server
            .mock_room_send_state()
            .for_type(matrix_sdk::ruma::events::StateEventType::RoomCanonicalAlias)
            .respond_with(
                wiremock::ResponseTemplate::new(403)
                    .set_body_json(serde_json::json!({"errcode": "M_FORBIDDEN", "error": "no"})),
            )
            .mount()
            .await;
        server
            .mock_room_directory_remove_room_alias()
            .ok()
            .expect(1)
            .mount()
            .await;
        assert!(add_alias(&room, "team").await.is_err());
    }

    #[async_test]
    async fn test_listed_address_says_so() {
        let server = MatrixMockServer::new().await;
        let room =
            crate::test_support::mock_joined_room(&server, room_id!("!here:localhost")).await;
        mock_alt_aliases(&server, &["#team:localhost"]).await;
        server
            .mock_room_directory_create_room_alias()
            .ok()
            .never()
            .mount()
            .await;
        let added = add_alias(&room, "#team").await;
        assert!(
            matches!(added, Err(super::RoomSettingsError::AlreadyListed)),
            "{added:?}"
        );
    }

    #[async_test]
    async fn test_alias_copy_removal_skips_directory() {
        let server = MatrixMockServer::new().await;
        let room =
            crate::test_support::mock_joined_room(&server, room_id!("!here:localhost")).await;
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path_regex(
                r"/rooms/.*/state/m\.room\.canonical_alias",
            ))
            .respond_with(
                wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "alias": "#main:localhost", "alt_aliases": ["#main:localhost"]
                })),
            )
            .mount(server.server())
            .await;
        server
            .mock_room_send_state()
            .for_type(matrix_sdk::ruma::events::StateEventType::RoomCanonicalAlias)
            .ok(matrix_sdk::ruma::owned_event_id!("$remove"))
            .expect(1)
            .mount()
            .await;
        server
            .mock_room_directory_remove_room_alias()
            .ok()
            .never()
            .mount()
            .await;
        remove_alias(&room, "#main:localhost")
            .await
            .expect("the copy is removed");
    }

    #[async_test]
    async fn test_stale_alias_removal_spares_main() {
        let server = MatrixMockServer::new().await;
        let room =
            crate::test_support::mock_joined_room(&server, room_id!("!here:localhost")).await;
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path_regex(
                r"/rooms/.*/state/m\.room\.canonical_alias",
            ))
            .respond_with(
                wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "alias": "#new:localhost", "alt_aliases": ["#old:localhost"]
                })),
            )
            .mount(server.server())
            .await;
        server
            .mock_room_send_state()
            .for_type(matrix_sdk::ruma::events::StateEventType::RoomCanonicalAlias)
            .ok(matrix_sdk::ruma::owned_event_id!("$clear"))
            .never()
            .mount()
            .await;
        server
            .mock_room_directory_remove_room_alias()
            .ok()
            .never()
            .mount()
            .await;
        let cleared =
            crate::matrix::clear_room_alias(&room, room_alias_id!("#old:localhost")).await;
        assert!(
            matches!(cleared, Err(super::RoomSettingsError::Changed)),
            "{cleared:?}"
        );
    }

    #[async_test]
    async fn test_alias_for_other_room_refused() {
        let server = MatrixMockServer::new().await;
        let room =
            crate::test_support::mock_joined_room(&server, room_id!("!here:localhost")).await;
        mock_alt_aliases(&server, &[]).await;
        server
            .mock_room_directory_resolve_alias()
            .ok("!other:localhost", vec![])
            .mount()
            .await;
        server
            .mock_room_send_state()
            .for_type(matrix_sdk::ruma::events::StateEventType::RoomCanonicalAlias)
            .ok(matrix_sdk::ruma::owned_event_id!("$add"))
            .never()
            .mount()
            .await;
        let added = add_alias(&room, "team").await;
        assert!(
            matches!(added, Err(super::RoomSettingsError::AliasTaken)),
            "{added:?}"
        );
    }

    #[async_test]
    async fn test_alias_already_here_is_added() {
        let server = MatrixMockServer::new().await;
        let room =
            crate::test_support::mock_joined_room(&server, room_id!("!here:localhost")).await;
        mock_alt_aliases(&server, &[]).await;
        server
            .mock_room_directory_resolve_alias()
            .ok("!here:localhost", vec![])
            .mount()
            .await;
        server
            .mock_room_send_state()
            .for_type(matrix_sdk::ruma::events::StateEventType::RoomCanonicalAlias)
            .body_matches_partial_json(serde_json::json!({ "alt_aliases": ["#team:localhost"] }))
            .ok(matrix_sdk::ruma::owned_event_id!("$add"))
            .expect(1)
            .mount()
            .await;
        add_alias(&room, "team")
            .await
            .expect("the address is added");
    }

    #[async_test]
    async fn test_removal_leaves_local_aliases() {
        let server = MatrixMockServer::new().await;
        let room =
            crate::test_support::mock_joined_room(&server, room_id!("!here:localhost")).await;
        mock_alt_aliases(&server, &["#first:localhost", "#gone:matrix.org"]).await;
        server
            .mock_room_send_state()
            .for_type(matrix_sdk::ruma::events::StateEventType::RoomCanonicalAlias)
            .body_matches_partial_json(serde_json::json!({
                "alt_aliases": ["#first:localhost"]
            }))
            .ok(matrix_sdk::ruma::owned_event_id!("$remove"))
            .expect(1)
            .mount()
            .await;
        remove_alias(&room, "#gone:matrix.org")
            .await
            .expect("the address is removed");
    }

    #[async_test]
    async fn test_only_own_alias_leaves_directory() {
        let server = MatrixMockServer::new().await;
        let room =
            crate::test_support::mock_joined_room(&server, room_id!("!here:localhost")).await;
        server
            .mock_room_directory_resolve_alias()
            .for_alias("#elsewhere:localhost")
            .ok("!other:localhost", vec![])
            .mount()
            .await;
        server
            .mock_room_directory_resolve_alias()
            .for_alias("#mine:localhost")
            .ok("!here:localhost", vec![])
            .mount()
            .await;
        server
            .mock_room_directory_remove_room_alias()
            .ok()
            .expect(1)
            .mount()
            .await;
        for (alias, leads_here) in [
            (room_alias_id!("#elsewhere:localhost"), false),
            (room_alias_id!("#far:matrix.org"), false),
            (room_alias_id!("#mine:localhost"), true),
        ] {
            let found = directory_leads_here(&room, alias).await.expect("a lookup");
            assert_eq!(found, leads_here, "{alias}");
            remove_from_directory(&room, alias, found)
                .await
                .expect("no error");
        }
    }
}
