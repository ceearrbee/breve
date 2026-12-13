//! Finds the event nearest a time with `timestamp_to_event` (stable in Matrix 1.6) for jump to
//! date. The SDK has no wrapper, so the typed ruma endpoint goes through `client.send`.

use matrix_sdk::ruma::api::client::room::get_event_by_timestamp;
use matrix_sdk::ruma::api::Direction;
use matrix_sdk::ruma::{MilliSecondsSinceUnixEpoch, UInt};
use matrix_sdk::Room;

use super::support::{self, Endpoint, Verdict};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum JumpResult {
    Event(String),
    /// The endpoint exists but the room has no matching event, such as a date after the last
    /// message.
    NoEvent,
    Unsupported,
    /// Other failures (rate limit, server error), so the next jump asks again.
    Failed,
}

/// Searches forward so a jump lands on the first message of the day. See [`super::support`].
pub(crate) async fn event_at(room: &Room, ts_ms: u64) -> JumpResult {
    let Ok(ms) = UInt::try_from(ts_ms) else {
        return JumpResult::NoEvent;
    };
    let homeserver = room.client().homeserver().to_string();
    if support::not_served(&homeserver, Endpoint::TimestampToEvent) {
        return JumpResult::Unsupported;
    }
    let request = get_event_by_timestamp::v1::Request::new(
        room.room_id().to_owned(),
        MilliSecondsSinceUnixEpoch(ms),
        Direction::Forward,
    );
    match room.client().send(request).await {
        Ok(response) => {
            support::record(&homeserver, Endpoint::TimestampToEvent, Verdict::Served);
            JumpResult::Event(response.event_id.to_string())
        }
        Err(error) => {
            if support::is_unrecognized(&error) {
                support::record(&homeserver, Endpoint::TimestampToEvent, Verdict::NotServed);
            }
            classify(&error)
        }
    }
}

// `M_NOT_FOUND` means no matching event, `M_UNRECOGNIZED` no such endpoint, and any other error
// fails only this request.
fn classify(error: &matrix_sdk::HttpError) -> JumpResult {
    use matrix_sdk::ruma::api::error::ErrorKind;
    match error.client_api_error_kind() {
        Some(ErrorKind::NotFound) => JumpResult::NoEvent,
        Some(ErrorKind::Unrecognized) => JumpResult::Unsupported,
        _ => {
            tracing::warn!(%error, "jump-to-date request failed");
            JumpResult::Failed
        }
    }
}

#[cfg(test)]
mod sdk_tests {
    use matrix_sdk::ruma::{event_id, room_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::{event_at, JumpResult};

    const WHEN_MS: u64 = 1_772_582_400_000;

    #[async_test]
    async fn test_date_resolves_to_first_event() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room = server
            .sync_joined_room(&client, room_id!("!room:localhost"))
            .await;

        Mock::given(method("GET"))
            .and(path_regex(
                r"^/_matrix/client/v1/rooms/.*/timestamp_to_event$",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "event_id": "$found:localhost",
                "origin_server_ts": WHEN_MS,
            })))
            .mount(server.server())
            .await;

        assert_eq!(
            event_at(&room, WHEN_MS).await,
            JumpResult::Event(event_id!("$found:localhost").to_string())
        );
    }

    #[async_test]
    async fn test_empty_date_not_unsupported() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room = server
            .sync_joined_room(&client, room_id!("!room:localhost"))
            .await;

        Mock::given(method("GET"))
            .and(path_regex(
                r"^/_matrix/client/v1/rooms/.*/timestamp_to_event$",
            ))
            .respond_with(ResponseTemplate::new(404).set_body_json(serde_json::json!({
                "errcode": "M_NOT_FOUND",
                "error": "Unable to find event from that timestamp",
            })))
            .mount(server.server())
            .await;

        assert_eq!(event_at(&room, WHEN_MS).await, JumpResult::NoEvent);
    }

    #[async_test]
    async fn test_homeserver_without_endpoint_says_so() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room = server
            .sync_joined_room(&client, room_id!("!room:localhost"))
            .await;

        Mock::given(method("GET"))
            .and(path_regex(r"^/_matrix/client/.*/timestamp_to_event$"))
            .respond_with(ResponseTemplate::new(404).set_body_json(serde_json::json!({
                "errcode": "M_UNRECOGNIZED",
                "error": "Unrecognized request",
            })))
            .mount(server.server())
            .await;

        assert_eq!(event_at(&room, WHEN_MS).await, JumpResult::Unsupported);
    }

    #[async_test]
    async fn test_no_endpoint_asked_once() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room = server
            .sync_joined_room(&client, room_id!("!room:localhost"))
            .await;

        Mock::given(method("GET"))
            .and(path_regex(r"^/_matrix/client/.*/timestamp_to_event$"))
            .respond_with(ResponseTemplate::new(404).set_body_json(serde_json::json!({
                "errcode": "M_UNRECOGNIZED",
                "error": "Unrecognized request",
            })))
            .expect(1)
            .mount(server.server())
            .await;

        assert_eq!(event_at(&room, WHEN_MS).await, JumpResult::Unsupported);
        assert_eq!(event_at(&room, WHEN_MS).await, JumpResult::Unsupported);
    }

    #[async_test]
    async fn test_failed_request_not_unsupported() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room = server
            .sync_joined_room(&client, room_id!("!room:localhost"))
            .await;

        Mock::given(method("GET"))
            .and(path_regex(r"^/_matrix/client/.*/timestamp_to_event$"))
            .respond_with(ResponseTemplate::new(500).set_body_json(serde_json::json!({
                "errcode": "M_UNKNOWN",
                "error": "Internal server error",
            })))
            .expect(2)
            .mount(server.server())
            .await;

        assert_eq!(event_at(&room, WHEN_MS).await, JumpResult::Failed);
        assert_eq!(event_at(&room, WHEN_MS).await, JumpResult::Failed);
    }

    #[async_test]
    async fn test_empty_day_allows_jump() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room = server
            .sync_joined_room(&client, room_id!("!room:localhost"))
            .await;

        Mock::given(method("GET"))
            .and(path_regex(r"^/_matrix/client/.*/timestamp_to_event$"))
            .respond_with(ResponseTemplate::new(404).set_body_json(serde_json::json!({
                "errcode": "M_NOT_FOUND",
                "error": "Unable to find event from that timestamp",
            })))
            .expect(2)
            .mount(server.server())
            .await;

        assert_eq!(event_at(&room, WHEN_MS).await, JumpResult::NoEvent);
        assert_eq!(event_at(&room, WHEN_MS).await, JumpResult::NoEvent);
    }
}
