//! Reports rooms (Matrix 1.13) and users (Matrix 1.14) to the homeserver's moderators.
//! Message reports are a timeline command.

use matrix_sdk::ruma::api::client::reporting::report_user;
use matrix_sdk::ruma::api::client::room::report_room as report_room_api;
use matrix_sdk::ruma::{OwnedRoomId, OwnedUserId};
use matrix_sdk::{Client, Room};

use super::support::{self, Endpoint, Verdict};

pub(crate) async fn report_room(room: &Room, reason: String) -> Result<(), matrix_sdk::Error> {
    room.report_room(reason).await?;
    Ok(())
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum ReportError {
    #[error("the homeserver doesn't accept room reports")]
    NotServed,
    #[error("the room report failed: {}", crate::support::net::describe_http(.0))]
    Http(#[from] matrix_sdk::HttpError),
}

/// For a room the user hasn't joined (MSC4151).
pub(crate) async fn report_room_by_id(
    client: &Client,
    room_id: OwnedRoomId,
    reason: String,
) -> Result<(), ReportError> {
    let homeserver = client.homeserver().to_string();
    if support::not_served(&homeserver, Endpoint::ReportRoom) {
        return Err(ReportError::NotServed);
    }
    match client
        .send(report_room_api::v3::Request::new(room_id, reason))
        .await
    {
        Ok(_) => {
            support::record(&homeserver, Endpoint::ReportRoom, Verdict::Served);
            Ok(())
        }
        Err(error) if support::is_unrecognized(&error) => {
            support::record(&homeserver, Endpoint::ReportRoom, Verdict::NotServed);
            Err(ReportError::NotServed)
        }
        Err(error) => Err(error.into()),
    }
}

pub(crate) async fn report_user(
    client: &Client,
    user_id: OwnedUserId,
    reason: String,
) -> Result<(), matrix_sdk::HttpError> {
    client
        .send(report_user::v3::Request::new(user_id, reason))
        .await?;
    Ok(())
}

#[cfg(test)]
mod sdk_tests {
    use matrix_sdk::ruma::owned_room_id;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;
    use serde_json::json;
    use wiremock::matchers::{body_partial_json, method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::{report_room_by_id, ReportError};

    #[async_test]
    async fn test_report_goes_with_its_reason() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("POST"))
            .and(path_regex(r"/rooms/.*/report$"))
            .and(body_partial_json(json!({"reason": "spam"})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(server.server())
            .await;
        report_room_by_id(&client, owned_room_id!("!r:example.org"), "spam".to_owned())
            .await
            .expect("the report goes");
    }

    #[async_test]
    async fn test_missing_report_route_asked_once() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("POST"))
            .and(path_regex(r"/report$"))
            .respond_with(
                ResponseTemplate::new(404)
                    .set_body_json(json!({"errcode": "M_UNRECOGNIZED", "error": "no"})),
            )
            .expect(1)
            .mount(server.server())
            .await;
        for _ in 0..2 {
            let answer =
                report_room_by_id(&client, owned_room_id!("!r:example.org"), String::new()).await;
            assert!(matches!(answer, Err(ReportError::NotServed)));
        }
    }

    #[async_test]
    async fn test_refusal_is_error_not_kept() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("POST"))
            .and(path_regex(r"/report$"))
            .respond_with(
                ResponseTemplate::new(403)
                    .set_body_json(json!({"errcode": "M_FORBIDDEN", "error": "no"})),
            )
            .expect(2)
            .mount(server.server())
            .await;
        for _ in 0..2 {
            let answer =
                report_room_by_id(&client, owned_room_id!("!r:example.org"), String::new()).await;
            assert!(matches!(answer, Err(ReportError::Http(_))));
        }
    }
}
