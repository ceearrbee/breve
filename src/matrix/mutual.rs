//! Rooms in common with another user (MSC2666, stable in Matrix 1.19), via the typed `v1` endpoint.
//! ruma sends it only to a homeserver that states v1.19 or the stable flag.

use matrix_sdk::ruma::api::client::membership::get_mutual_rooms::v1 as endpoint;
use matrix_sdk::ruma::api::error::{ErrorBody, IntoHttpError};
use matrix_sdk::ruma::{OwnedRoomId, UserId};
use matrix_sdk::{Client, HttpError};

use super::support::{self, Endpoint, Verdict};

// Page request cap so a misbehaving server can't loop us forever.
const MAX_PAGES: usize = 20;

#[derive(Debug, Clone)]
pub(crate) struct MutualRoom {
    pub room_id: OwnedRoomId,
    pub name: String,
    pub joined: bool,
}

/// `Unsupported` and `Unknown` are shown as states, not errors.
#[derive(Debug)]
pub(crate) enum MutualRooms {
    Unsupported,
    /// The request failed for a reason other than "not served", so the answer is unknown.
    Unknown,
    Rooms(Vec<MutualRoom>),
}

pub(crate) async fn mutual_rooms(client: &Client, user_id: &UserId) -> MutualRooms {
    let homeserver = client.homeserver().to_string();
    if support::not_served(&homeserver, Endpoint::MutualRooms) {
        return MutualRooms::Unsupported;
    }
    let mut ids = Vec::new();
    let mut from: Option<String> = None;
    let mut seen = std::collections::HashSet::new();
    for page_number in 1..=MAX_PAGES {
        let request = match from.clone() {
            Some(token) => endpoint::Request::with_batch_token(user_id.to_owned(), token),
            None => endpoint::Request::new(user_id.to_owned()),
        };
        match client.send(request).await {
            Ok(page) => {
                merge_page(&mut ids, page.joined);
                // A token seen before would ask for a page already read.
                match page.next_batch {
                    Some(_) if page_number == MAX_PAGES => {
                        tracing::warn!(MAX_PAGES, "rooms in common reached page cap");
                    }
                    Some(next) if seen.insert(next.clone()) => from = Some(next),
                    _ => break,
                }
            }
            Err(HttpError::IntoHttp(IntoHttpError::NoUnstablePath)) => {
                // Not kept: the cached version list can be a day old.
                return MutualRooms::Unsupported;
            }
            Err(error) if not_served(&error) => {
                support::record(&homeserver, Endpoint::MutualRooms, Verdict::NotServed);
                return MutualRooms::Unsupported;
            }
            Err(error) => {
                tracing::warn!(
                    error = crate::support::net::describe_http(&error),
                    "mutual rooms request failed"
                );
                return MutualRooms::Unknown;
            }
        }
    }
    support::record(&homeserver, Endpoint::MutualRooms, Verdict::Served);
    MutualRooms::Rooms(resolve_names(client, ids))
}

// `M_UNRECOGNIZED`, or a non-JSON 404 (a proxy's answer for an unknown path). A JSON 404 comes
// from the homeserver even when ruma can't parse it as a standard error.
fn not_served(error: &HttpError) -> bool {
    support::is_unrecognized(error)
        || error.as_client_api_error().is_some_and(|api| {
            api.status_code.as_u16() == 404 && matches!(api.body, ErrorBody::NotJson { .. })
        })
}

fn shown_room_name(name: Option<&str>, room_id: &matrix_sdk::ruma::RoomId) -> String {
    super::names::shown_name(name).unwrap_or_else(|| room_id.to_string())
}

fn resolve_names(client: &Client, ids: Vec<OwnedRoomId>) -> Vec<MutualRoom> {
    ids.into_iter()
        .map(|room_id| {
            let room = client.get_room(&room_id);
            let joined = room
                .as_ref()
                .is_some_and(|r| r.state() == matrix_sdk::RoomState::Joined);
            let held = room.and_then(|r| {
                r.cached_display_name()
                    .map(|n| n.to_string())
                    .or_else(|| r.name())
            });
            let name = shown_room_name(held.as_deref(), &room_id);
            MutualRoom {
                room_id,
                name,
                joined,
            }
        })
        .collect()
}

fn merge_page(acc: &mut Vec<OwnedRoomId>, page: Vec<OwnedRoomId>) {
    for id in page {
        if !acc.contains(&id) {
            acc.push(id);
        }
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn room_name_cleaned_or_id() {
        let id = matrix_sdk::ruma::room_id!("!r:localhost");
        assert_eq!(
            super::shown_room_name(Some("Te\u{200B}am\u{202E}"), id),
            "Team"
        );
        assert_eq!(super::shown_room_name(Some("\u{200B}"), id), "!r:localhost");
        assert_eq!(super::shown_room_name(None, id), "!r:localhost");
    }
    use matrix_sdk::ruma::owned_room_id;

    use super::*;

    #[test]
    fn merge_page_dedups_across_pages() {
        let a = owned_room_id!("!a:localhost");
        let b = owned_room_id!("!b:localhost");
        let c = owned_room_id!("!c:localhost");
        let mut acc = Vec::new();
        merge_page(&mut acc, vec![a.clone(), b.clone()]);
        merge_page(&mut acc, vec![b.clone(), c.clone()]);
        assert_eq!(acc, vec![a, b, c]);
    }
}

#[cfg(test)]
mod sdk_tests {
    use matrix_sdk::ruma::api::MatrixVersion;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk::Client;
    use matrix_sdk_test::async_test;
    use wiremock::matchers::{method, path, query_param, query_param_is_missing};
    use wiremock::{Mock, ResponseTemplate};

    use super::{mutual_rooms, MutualRooms};
    use crate::matrix::support::{self, Endpoint};

    const STABLE: &str = "/_matrix/client/v1/mutual_rooms";

    async fn client_on_1_19(server: &MatrixMockServer) -> Client {
        server
            .client_builder()
            .server_versions(vec![MatrixVersion::V1_19])
            .build()
            .await
    }

    fn error(status: u16, errcode: &str) -> ResponseTemplate {
        ResponseTemplate::new(status).set_body_json(serde_json::json!({
            "errcode": errcode,
            "error": "refused",
        }))
    }

    // Spec v1.19: `from` asks for the next page, `next_batch` names it.
    #[async_test]
    async fn test_stable_endpoint_reads_every_page() {
        let server = MatrixMockServer::new().await;
        let client = client_on_1_19(&server).await;
        Mock::given(method("GET"))
            .and(path(STABLE))
            .and(query_param("user_id", "@alice:localhost"))
            .and(query_param_is_missing("from"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "joined": ["!a:localhost", "!b:localhost"],
                "count": 3,
                "next_batch": "page2",
            })))
            .expect(1)
            .mount(server.server())
            .await;
        Mock::given(method("GET"))
            .and(path(STABLE))
            .and(query_param("from", "page2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "joined": ["!b:localhost", "!c:localhost"],
                "count": 3,
            })))
            .expect(1)
            .mount(server.server())
            .await;

        let ana = matrix_sdk::ruma::user_id!("@alice:localhost");
        let MutualRooms::Rooms(rooms) = mutual_rooms(&client, ana).await else {
            panic!("the stable endpoint answers");
        };
        let ids: Vec<_> = rooms.iter().map(|r| r.room_id.as_str()).collect();
        assert_eq!(ids, ["!a:localhost", "!b:localhost", "!c:localhost"]);
    }

    // A homeserver that states neither v1.19 nor the stable flag isn't asked. Nothing is
    // remembered, as the cached version list can be a day old.
    #[async_test]
    async fn test_old_homeserver_not_asked() {
        let server = MatrixMockServer::new().await;
        let client = server
            .client_builder()
            .server_versions(vec![MatrixVersion::V1_12])
            .build()
            .await;
        Mock::given(method("GET"))
            .and(path(STABLE))
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(server.server())
            .await;

        let ana = matrix_sdk::ruma::user_id!("@alice:localhost");
        assert!(matches!(
            mutual_rooms(&client, ana).await,
            MutualRooms::Unsupported
        ));
        let homeserver = client.homeserver().to_string();
        assert_eq!(support::verdict(&homeserver, Endpoint::MutualRooms), None);
    }

    #[async_test]
    async fn test_html_404_remembered_as_unsupported() {
        let server = MatrixMockServer::new().await;
        let client = client_on_1_19(&server).await;
        Mock::given(method("GET"))
            .and(path(STABLE))
            .respond_with(ResponseTemplate::new(404).set_body_string("<html>Not Found</html>"))
            .expect(1)
            .mount(server.server())
            .await;

        let ana = matrix_sdk::ruma::user_id!("@alice:localhost");
        for _ in 0..2 {
            assert!(matches!(
                mutual_rooms(&client, ana).await,
                MutualRooms::Unsupported
            ));
        }
    }

    async fn assert_kept_as_not_served(answer: ResponseTemplate) {
        let server = MatrixMockServer::new().await;
        let client = client_on_1_19(&server).await;
        Mock::given(method("GET"))
            .and(path(STABLE))
            .respond_with(answer)
            .expect(1)
            .mount(server.server())
            .await;

        let ana = matrix_sdk::ruma::user_id!("@alice:localhost");
        for _ in 0..2 {
            assert!(matches!(
                mutual_rooms(&client, ana).await,
                MutualRooms::Unsupported
            ));
        }
    }

    // The spec requires only `errcode`, and ruma reads a body without `error` as plain JSON.
    #[async_test]
    async fn test_errcode_only_404_remembered() {
        let body = serde_json::json!({ "errcode": "M_UNRECOGNIZED" });
        assert_kept_as_not_served(ResponseTemplate::new(404).set_body_json(body)).await;
    }

    #[async_test]
    async fn test_empty_404_stays_unsupported() {
        assert_kept_as_not_served(ResponseTemplate::new(404)).await;
    }

    #[async_test]
    async fn test_unrecognized_not_asked_again() {
        let server = MatrixMockServer::new().await;
        let client = client_on_1_19(&server).await;
        Mock::given(method("GET"))
            .and(path(STABLE))
            .respond_with(error(404, "M_UNRECOGNIZED"))
            .expect(1)
            .mount(server.server())
            .await;

        let ana = matrix_sdk::ruma::user_id!("@alice:localhost");
        for _ in 0..2 {
            assert!(matches!(
                mutual_rooms(&client, ana).await,
                MutualRooms::Unsupported
            ));
        }
    }

    #[async_test]
    async fn test_other_refusal_is_asked_again() {
        for (status, errcode) in [(404, "M_NOT_FOUND"), (400, "M_INVALID_PARAM")] {
            let server = MatrixMockServer::new().await;
            let client = client_on_1_19(&server).await;
            Mock::given(method("GET"))
                .and(path(STABLE))
                .respond_with(error(status, errcode))
                .expect(2)
                .mount(server.server())
                .await;

            let ana = matrix_sdk::ruma::user_id!("@alice:localhost");
            for _ in 0..2 {
                assert!(
                    matches!(mutual_rooms(&client, ana).await, MutualRooms::Unknown),
                    "{errcode}"
                );
            }
        }
    }

    #[async_test]
    async fn test_json_404_without_words_unknown() {
        let server = MatrixMockServer::new().await;
        let client = client_on_1_19(&server).await;
        Mock::given(method("GET"))
            .and(path(STABLE))
            .respond_with(
                ResponseTemplate::new(404)
                    .set_body_json(serde_json::json!({ "errcode": "M_NOT_FOUND" })),
            )
            .expect(2)
            .mount(server.server())
            .await;

        let ana = matrix_sdk::ruma::user_id!("@alice:localhost");
        for _ in 0..2 {
            assert!(matches!(
                mutual_rooms(&client, ana).await,
                MutualRooms::Unknown
            ));
        }
    }

    #[async_test]
    async fn test_token_cycle_stops_pages() {
        let server = MatrixMockServer::new().await;
        let client = client_on_1_19(&server).await;
        let page = |next: &str| {
            ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "joined": ["!a:localhost"],
                "count": 1,
                "next_batch": next,
            }))
        };
        Mock::given(method("GET"))
            .and(path(STABLE))
            .and(query_param_is_missing("from"))
            .respond_with(page("A"))
            .expect(1)
            .mount(server.server())
            .await;
        Mock::given(method("GET"))
            .and(path(STABLE))
            .and(query_param("from", "A"))
            .respond_with(page("B"))
            .expect(1)
            .mount(server.server())
            .await;
        Mock::given(method("GET"))
            .and(path(STABLE))
            .and(query_param("from", "B"))
            .respond_with(page("A"))
            .expect(1)
            .mount(server.server())
            .await;

        let ana = matrix_sdk::ruma::user_id!("@alice:localhost");
        assert!(matches!(
            mutual_rooms(&client, ana).await,
            MutualRooms::Rooms(_)
        ));
    }

    #[async_test]
    async fn test_repeated_page_token_stops_pages() {
        let server = MatrixMockServer::new().await;
        let client = client_on_1_19(&server).await;
        Mock::given(method("GET"))
            .and(path(STABLE))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "joined": ["!a:localhost"],
                "count": 1,
                "next_batch": "again",
            })))
            .expect(2)
            .mount(server.server())
            .await;

        let ana = matrix_sdk::ruma::user_id!("@alice:localhost");
        let MutualRooms::Rooms(rooms) = mutual_rooms(&client, ana).await else {
            panic!("the pages read so far are kept");
        };
        assert_eq!(rooms.len(), 1);
    }
}
