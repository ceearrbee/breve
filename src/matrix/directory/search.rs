use matrix_sdk::ruma::api::client::directory::get_public_rooms_filtered::v3::Request;
use matrix_sdk::ruma::directory::{Filter, PublicRoomsChunk, RoomTypeFilter};
use matrix_sdk::ruma::room::{JoinRuleKind, RoomType};
use matrix_sdk::ruma::UInt;
use matrix_sdk::Client;

use super::{DirectoryError, Kind, PublicRoom, PublicRoomsPage, Query};

const SEARCH_LIMIT: u32 = 50;

pub(crate) async fn search(
    client: &Client,
    query: &Query,
) -> Result<PublicRoomsPage, DirectoryError> {
    let response = client.public_rooms_filtered(request(query)).await?;
    Ok(PublicRoomsPage {
        rooms: response.chunk.into_iter().map(public_room).collect(),
        next_batch: response.next_batch.filter(|token| !token.is_empty()),
        total_estimate: response.total_room_count_estimate.map(u64::from),
    })
}

fn request(query: &Query) -> Request {
    let mut filter = Filter::new();
    let term = query.term.trim();
    if !term.is_empty() {
        filter.generic_search_term = Some(term.to_owned());
    }
    filter.room_types = match query.kind {
        Kind::All => Vec::new(),
        Kind::Rooms => vec![RoomTypeFilter::Default],
        Kind::Spaces => vec![RoomTypeFilter::Space],
    };
    let mut request = Request::new();
    request.filter = filter;
    request.limit = Some(UInt::from(SEARCH_LIMIT));
    request.since.clone_from(&query.since);
    request.server.clone_from(&query.server);
    if let Some(instance) = &query.network {
        request.room_network =
            matrix_sdk::ruma::directory::RoomNetwork::ThirdParty(instance.clone());
    }
    request
}

pub(super) fn public_room(chunk: PublicRoomsChunk) -> PublicRoom {
    let display_name = crate::matrix::shown_name(chunk.name.as_deref())
        .or_else(|| chunk.canonical_alias.as_ref().map(ToString::to_string))
        .unwrap_or_else(|| chunk.room_id.to_string());
    PublicRoom {
        display_name,
        topic: crate::matrix::clean_topic(chunk.topic.as_deref().unwrap_or_default()),
        members: chunk.num_joined_members.into(),
        avatar_url: chunk.avatar_url,
        world_readable: chunk.world_readable,
        guest_can_join: chunk.guest_can_join,
        join_rule: join_rule_of(&chunk.join_rule),
        is_space: chunk.room_type == Some(RoomType::Space),
        room_id: chunk.room_id,
        alias: chunk.canonical_alias,
    }
}

fn join_rule_of(kind: &JoinRuleKind) -> crate::domain::directory::JoinRule {
    crate::domain::directory::JoinRule::from_kind(kind.as_str())
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::directory::{PublicRoomsChunk, PublicRoomsChunkInit, RoomTypeFilter};
    use matrix_sdk::ruma::room::{JoinRuleKind, RoomType};
    use matrix_sdk::ruma::{
        owned_mxc_uri, owned_room_alias_id, owned_room_id, owned_server_name, UInt,
    };

    use super::super::{Kind, Query};
    use super::{public_room, request};
    use crate::domain::directory::JoinRule;

    fn chunk() -> PublicRoomsChunk {
        PublicRoomsChunkInit {
            num_joined_members: UInt::from(42u8),
            room_id: owned_room_id!("!a:example.org"),
            world_readable: true,
            guest_can_join: false,
        }
        .into()
    }

    #[test]
    fn chunk_maps_avatar_rule_flags() {
        let mut chunk = chunk();
        chunk.name = Some("Rust".to_owned());
        chunk.avatar_url = Some(owned_mxc_uri!("mxc://example.org/pic"));
        chunk.join_rule = JoinRuleKind::Knock;
        chunk.room_type = Some(RoomType::Space);
        chunk.canonical_alias = Some(owned_room_alias_id!("#rust:example.org"));
        let room = public_room(chunk);
        assert_eq!(room.display_name, "Rust");
        assert_eq!(room.members, 42);
        assert!(room.world_readable && !room.guest_can_join && room.is_space);
        assert_eq!(room.join_rule, JoinRule::Knock);
        assert_eq!(
            room.avatar_url
                .as_deref()
                .map(matrix_sdk::ruma::MxcUri::as_str),
            Some("mxc://example.org/pic")
        );
        assert_eq!(room.id_server(), Some("example.org"));
    }

    #[test]
    fn chunk_without_rule_is_public() {
        let room = public_room(chunk());
        assert_eq!(room.join_rule, JoinRule::Public, "the spec default");
        assert_eq!(room.display_name, "!a:example.org");
        assert!(!room.is_space);
    }

    #[test]
    fn kind_becomes_room_types_filter() {
        let all = request(&Query::default());
        assert!(all.filter.room_types.is_empty());
        assert!(all.filter.generic_search_term.is_none());
        let rooms = request(&Query {
            kind: Kind::Rooms,
            term: "  rust ".to_owned(),
            ..Query::default()
        });
        assert_eq!(rooms.filter.room_types, [RoomTypeFilter::Default]);
        assert_eq!(rooms.filter.generic_search_term.as_deref(), Some("rust"));
        let spaces = request(&Query {
            kind: Kind::Spaces,
            since: Some("t1".to_owned()),
            server: Some(owned_server_name!("other.org")),
            ..Query::default()
        });
        assert_eq!(spaces.filter.room_types, [RoomTypeFilter::Space]);
        assert_eq!(spaces.since.as_deref(), Some("t1"));
        assert_eq!(
            spaces
                .server
                .as_deref()
                .map(matrix_sdk::ruma::ServerName::as_str),
            Some("other.org")
        );
    }

    #[test]
    fn network_goes_into_request() {
        use matrix_sdk::ruma::directory::RoomNetwork;
        assert_eq!(request(&Query::default()).room_network, RoomNetwork::Matrix);
        let bridged = request(&Query {
            network: Some("irc-libera".to_owned()),
            ..Query::default()
        });
        assert_eq!(
            bridged.room_network,
            RoomNetwork::ThirdParty("irc-libera".to_owned())
        );
    }
}

#[cfg(test)]
mod sdk_tests {
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;
    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    use super::super::Query;
    use super::search;

    async fn answer(
        template: ResponseTemplate,
    ) -> Result<super::PublicRoomsPage, super::DirectoryError> {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/publicRooms"))
            .respond_with(template)
            .mount(server.server())
            .await;
        search(&client, &Query::default()).await
    }

    #[async_test]
    async fn test_page_parses_rooms_and_estimate() {
        let page = answer(ResponseTemplate::new(200).set_body_json(json!({
            "chunk": [{
                "room_id": "!a:example.org", "num_joined_members": 3, "world_readable": false,
                "guest_can_join": true, "join_rule": "knock_restricted", "room_type": "m.space"
            }],
            "next_batch": "n1",
            "total_room_count_estimate": 1234
        })))
        .await
        .expect("a page");
        assert_eq!(page.rooms.len(), 1);
        assert!(page.rooms[0].is_space && page.rooms[0].guest_can_join);
        assert_eq!(page.next_batch.as_deref(), Some("n1"));
        assert_eq!(page.total_estimate, Some(1234));
    }

    #[async_test]
    async fn test_empty_token_is_last_page() {
        let page = answer(ResponseTemplate::new(200).set_body_json(json!({
            "chunk": [], "next_batch": ""
        })))
        .await
        .expect("a page");
        assert!(page.next_batch.is_none());
        assert!(page.total_estimate.is_none());
    }

    #[async_test]
    async fn test_refusal_limit_bad_json_errors() {
        for template in [
            ResponseTemplate::new(403)
                .set_body_json(json!({"errcode": "M_FORBIDDEN", "error": "no"})),
            ResponseTemplate::new(429)
                .set_body_json(json!({"errcode": "M_LIMIT_EXCEEDED", "error": "slow"})),
            ResponseTemplate::new(200).set_body_string("{not json"),
            ResponseTemplate::new(200).set_body_json(json!({"chunk": "x"})),
        ] {
            assert!(answer(template).await.is_err());
        }
    }
}
