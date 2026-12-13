//! Local aliases of a room (`GET /rooms/{id}/aliases`), alias availability checks and alias
//! deletion. A homeserver answers only for its own aliases.

use matrix_sdk::ruma::api::client::room::aliases;
use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::ruma::exports::http::StatusCode;
use matrix_sdk::ruma::RoomAliasId;
use matrix_sdk::{Client, Room};

use super::support::{self, Endpoint, Verdict};
use super::RoomSettingsError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LocalAliasList {
    Listed(Vec<String>),
    /// 403 (list shown only to members, or anyone for a world-readable room), or `M_UNRECOGNIZED`
    /// from a homeserver without the route.
    NotReadable,
    /// No answer, or an answer a new read could change.
    Failed,
}

/// A homeserver without the route counts as hiding the list, and isn't asked again.
pub(crate) async fn list_local_aliases(room: &Room) -> LocalAliasList {
    let homeserver = room.client().homeserver().to_string();
    if support::not_served(&homeserver, Endpoint::LocalAliases) {
        return LocalAliasList::NotReadable;
    }
    let request = aliases::v3::Request::new(room.room_id().to_owned());
    match room.client().send(request).await {
        Err(error) if support::is_unrecognized(&error) => {
            support::record(&homeserver, Endpoint::LocalAliases, Verdict::NotServed);
            LocalAliasList::NotReadable
        }
        Ok(response) => {
            support::record(&homeserver, Endpoint::LocalAliases, Verdict::Served);
            let mut names: Vec<String> = response.aliases.iter().map(ToString::to_string).collect();
            names.sort();
            LocalAliasList::Listed(names)
        }
        Err(error) => {
            let status = error.as_client_api_error().map(|api| api.status_code);
            tracing::info!(?status, "failed to load room local addresses");
            if status == Some(StatusCode::FORBIDDEN) {
                LocalAliasList::NotReadable
            } else {
                LocalAliasList::Failed
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NameCheck {
    Free,
    Taken,
    /// The check failed, but adding the alias can still be tried.
    Unknown,
}

/// A free result is advisory: the homeserver can still refuse a name reserved by a bridge or its
/// own rules.
pub(crate) async fn check_alias(client: &Client, alias: &RoomAliasId) -> NameCheck {
    match client.is_room_alias_available(alias).await {
        Ok(true) => NameCheck::Free,
        Ok(false) => NameCheck::Taken,
        Err(_) => NameCheck::Unknown,
    }
}

/// An alias on another server can change without notice. Each server answers only for its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lead {
    Here,
    Elsewhere,
    Nowhere,
    Unknown,
}

pub(crate) async fn alias_lead(room: &Room, alias: &RoomAliasId) -> Lead {
    match room.client().resolve_room_alias(alias).await {
        Ok(found) if found.room_id == room.room_id() => Lead::Here,
        Ok(_) => Lead::Elsewhere,
        Err(error) if matches!(error.client_api_error_kind(), Some(ErrorKind::NotFound)) => {
            Lead::Nowhere
        }
        Err(_) => Lead::Unknown,
    }
}

/// The room stops listing the alias first. No listed alias leads nowhere.
pub(crate) async fn delete_local_alias(room: &Room, alias: &str) -> Result<(), RoomSettingsError> {
    let alias = matrix_sdk::ruma::OwnedRoomAliasId::try_from(alias)
        .map_err(|_| RoomSettingsError::Alias)?;
    let (main, others) = super::aliases::fetch_aliases(room).await?;
    let listed = main.as_ref() == Some(&alias) || others.contains(&alias);
    if listed {
        let main = main.filter(|main| *main != alias);
        let others = others.into_iter().filter(|other| *other != alias).collect();
        room.privacy_settings()
            .update_canonical_alias(main, others)
            .await?;
    }
    match room.client().remove_room_alias(&alias).await {
        Ok(()) => Ok(()),
        // Already gone.
        Err(error) if matches!(error.client_api_error_kind(), Some(ErrorKind::NotFound)) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::{room_alias_id, room_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::{
        alias_lead, check_alias, delete_local_alias, list_local_aliases, Lead, LocalAliasList,
        NameCheck,
    };

    #[async_test]
    async fn test_alias_lead_here_elsewhere_nowhere() {
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id!("!r:localhost")).await;
        let alias = room_alias_id!("#team:localhost");
        for (answer, lead) in [
            (Some("!r:localhost"), Lead::Here),
            (Some("!other:localhost"), Lead::Elsewhere),
            (None, Lead::Nowhere),
        ] {
            server.server().reset().await;
            let mock = server.mock_room_directory_resolve_alias();
            match answer {
                Some(id) => mock.ok(id, vec![]).mount().await,
                None => mock.not_found().mount().await,
            }
            assert_eq!(alias_lead(&room, alias).await, lead, "{answer:?}");
        }
        server.server().reset().await;
        Mock::given(method("GET"))
            .and(path_regex(r"/directory/room/"))
            .respond_with(ResponseTemplate::new(502))
            .mount(server.server())
            .await;
        assert_eq!(alias_lead(&room, alias).await, Lead::Unknown);
    }

    async fn aliases_answer(server: &MatrixMockServer, answer: ResponseTemplate) {
        Mock::given(method("GET"))
            .and(path_regex(r"/rooms/[^/]+/aliases$"))
            .respond_with(answer)
            .mount(server.server())
            .await;
    }

    #[async_test]
    async fn test_local_names_come_sorted() {
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id!("!r:localhost")).await;
        aliases_answer(
            &server,
            ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "aliases": ["#b:localhost", "#a:localhost"]
            })),
        )
        .await;
        assert_eq!(
            list_local_aliases(&room).await,
            LocalAliasList::Listed(vec!["#a:localhost".to_owned(), "#b:localhost".to_owned()])
        );
    }

    #[async_test]
    async fn test_403_not_readable_404_failed() {
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id!("!r:localhost")).await;
        aliases_answer(
            &server,
            ResponseTemplate::new(403)
                .set_body_json(serde_json::json!({"errcode": "M_FORBIDDEN", "error": "no"})),
        )
        .await;
        assert_eq!(list_local_aliases(&room).await, LocalAliasList::NotReadable);

        server.server().reset().await;
        aliases_answer(
            &server,
            ResponseTemplate::new(404)
                .set_body_json(serde_json::json!({"errcode": "M_NOT_FOUND", "error": "no"})),
        )
        .await;
        assert_eq!(list_local_aliases(&room).await, LocalAliasList::Failed);
    }

    #[async_test]
    async fn test_failed_check_unknown_not_taken() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let alias = room_alias_id!("#team:localhost");
        server
            .mock_room_directory_resolve_alias()
            .not_found()
            .mount()
            .await;
        assert_eq!(check_alias(&client, alias).await, NameCheck::Free);

        server.server().reset().await;
        server
            .mock_room_directory_resolve_alias()
            .ok("!r:localhost", vec![])
            .mount()
            .await;
        assert_eq!(check_alias(&client, alias).await, NameCheck::Taken);

        server.server().reset().await;
        Mock::given(method("GET"))
            .and(path_regex(r"/directory/room/"))
            .respond_with(
                ResponseTemplate::new(403)
                    .set_body_json(serde_json::json!({"errcode": "M_FORBIDDEN", "error": "no"})),
            )
            .mount(server.server())
            .await;
        assert_eq!(check_alias(&client, alias).await, NameCheck::Unknown);
    }

    #[async_test]
    async fn test_listed_alias_removed_first() {
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id!("!r:localhost")).await;
        Mock::given(method("GET"))
            .and(path_regex(r"/rooms/.*/state/m\.room\.canonical_alias"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "alias": "#main:localhost", "alt_aliases": ["#old:localhost"]
            })))
            .mount(server.server())
            .await;
        server
            .mock_room_send_state()
            .for_type(matrix_sdk::ruma::events::StateEventType::RoomCanonicalAlias)
            .respond_with(|request: &wiremock::Request| {
                // The SDK leaves out an empty list.
                let body: serde_json::Value = serde_json::from_slice(&request.body).expect("json");
                assert_eq!(body["alias"], "#main:localhost");
                assert!(body
                    .get("alt_aliases")
                    .is_none_or(|list| list == &serde_json::json!([])));
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"event_id": "$e"}))
            })
            .expect(1)
            .mount()
            .await;
        server
            .mock_room_directory_remove_room_alias()
            .ok()
            .expect(1)
            .mount()
            .await;
        delete_local_alias(&room, "#old:localhost")
            .await
            .expect("deleted");
    }

    #[async_test]
    async fn test_unlisted_alias_deleted_without_state() {
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id!("!r:localhost")).await;
        Mock::given(method("GET"))
            .and(path_regex(r"/rooms/.*/state/m\.room\.canonical_alias"))
            .respond_with(
                ResponseTemplate::new(404)
                    .set_body_json(serde_json::json!({"errcode": "M_NOT_FOUND", "error": "no"})),
            )
            .mount(server.server())
            .await;
        server
            .mock_room_send_state()
            .ok(matrix_sdk::ruma::owned_event_id!("$e"))
            .never()
            .mount()
            .await;
        server
            .mock_room_directory_remove_room_alias()
            .ok()
            .expect(1)
            .mount()
            .await;
        delete_local_alias(&room, "#hidden:localhost")
            .await
            .expect("deleted");
    }

    #[async_test]
    async fn test_unrecognized_list_is_asked_once() {
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id!("!r:localhost")).await;
        Mock::given(method("GET"))
            .and(path_regex(r"/rooms/[^/]+/aliases$"))
            .respond_with(
                ResponseTemplate::new(404)
                    .set_body_json(serde_json::json!({"errcode": "M_UNRECOGNIZED", "error": "no"})),
            )
            .expect(1)
            .mount(server.server())
            .await;
        assert_eq!(list_local_aliases(&room).await, LocalAliasList::NotReadable);
        assert_eq!(list_local_aliases(&room).await, LocalAliasList::NotReadable);
    }
}
