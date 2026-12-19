//! Send Later works through MSC4140 delayed events. The homeserver holds the content as written, so
//! only unencrypted rooms qualify. An `M_UNRECOGNIZED` answer is noted once (see `super::support`).

use std::time::Duration;

use matrix_sdk::ruma::api::client::delayed_events::{
    delayed_message_event, get_all_delayed_events, update_delayed_event, DelayParameters,
};
use matrix_sdk::ruma::{OwnedRoomId, TransactionId};
use matrix_sdk::{Client, Room};

use super::support::{self, Endpoint, Verdict};
use crate::domain::error_text::Failure;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Scheduled {
    pub delay_id: String,
    pub room_id: OwnedRoomId,
    pub due_ms: u64,
    pub text: String,
}

/// `None` if Send Later is available in `room`.
pub(crate) fn refusal(room: &Room) -> Option<Refusal> {
    let homeserver = room.client().homeserver().to_string();
    if support::not_served(&homeserver, Endpoint::DelayedEvents) {
        return Some(Refusal::NotServed);
    }
    match room.encryption_state() {
        matrix_sdk::EncryptionState::NotEncrypted => None,
        matrix_sdk::EncryptionState::Unknown => Some(Refusal::NotKnown),
        matrix_sdk::EncryptionState::Encrypted => Some(Refusal::Encrypted),
    }
}

/// Without this flag a homeserver may ignore the delay and send at once.
pub(super) const FEATURE: &str = "org.matrix.msc4140";

// Reads `/versions` (cached by the SDK); `None` if it did not answer.
async fn advertised(client: &Client) -> Option<bool> {
    let versions = client.supported_versions().await.ok()?;
    Some(
        versions
            .features
            .iter()
            .any(|flag| flag.as_str() == FEATURE),
    )
}

// Only an explicit "no flag" marks the homeserver. An unanswered `/versions` doesn't.
async fn advertised_or_noted(client: &Client) -> bool {
    let flag = advertised(client).await;
    if flag == Some(false) {
        support::record(
            client.homeserver().as_str(),
            Endpoint::DelayedEvents,
            Verdict::NotServed,
        );
    }
    flag == Some(true)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// Delayed content is stored unencrypted.
    Encrypted,
    NotKnown,
    NotServed,
}

fn note(client: &Client, result: &Result<impl Sized, matrix_sdk::HttpError>) {
    let homeserver = client.homeserver().to_string();
    match result {
        Ok(_) => {
            support::record(&homeserver, Endpoint::DelayedEvents, Verdict::Served);
        }
        Err(error) if support::is_unrecognized(error) => {
            support::record(&homeserver, Endpoint::DelayedEvents, Verdict::NotServed);
        }
        Err(_) => {}
    }
}

pub(crate) async fn send_later(room: &Room, body: String, delay: Duration) -> Result<(), Failure> {
    if refusal(room).is_some() {
        return Err(Failure::text(
            "a scheduled message in a room that is not plain",
        ));
    }
    if !advertised_or_noted(&room.client()).await {
        return Err(Failure::text(
            "the homeserver does not advertise delayed events",
        ));
    }
    send_held(room, body, delay).await
}

async fn send_held(room: &Room, body: String, delay: Duration) -> Result<(), Failure> {
    let client = room.client();
    let content = super::timeline::markdown_with_mentions(body);
    let request = delayed_message_event::msc4140::Request::new(
        room.room_id().to_owned(),
        TransactionId::new(),
        DelayParameters::Timeout { timeout: delay },
        &content,
    )
    .map_err(|error| Failure::text(error.to_string()))?;
    let result = client.send(request).await;
    note(&client, &result);
    result.map(drop).map_err(Failure::from)
}

/// Delayed messages held for `room`, soonest first.
pub(crate) async fn list(room: &Room) -> Result<Vec<Scheduled>, Failure> {
    let client = room.client();
    let homeserver = client.homeserver().to_string();
    if support::not_served(&homeserver, Endpoint::DelayedEvents)
        || !advertised_or_noted(&client).await
    {
        return Ok(Vec::new());
    }
    let result = client
        .send(get_all_delayed_events::msc4140::Request::new())
        .await;
    note(&client, &result);
    let mut found: Vec<Scheduled> = result
        .map_err(Failure::from)?
        .delayed_events
        .into_iter()
        .filter(|event| event.room_id == room.room_id() && event.state_key.is_none())
        .filter(|event| event.event_type.to_string() == "m.room.message")
        .filter(|event| event.error.is_none())
        .map(|event| Scheduled {
            due_ms: due_ms(u64::from(event.running_since.0), event.delay),
            text: body_of(&event.content),
            delay_id: event.delay_id,
            room_id: event.room_id,
        })
        .collect();
    found.sort_by_key(|scheduled| scheduled.due_ms);
    Ok(found)
}

/// Sends a held message now if `send_now`, else cancels it.
pub(crate) async fn act(client: &Client, delay_id: String, send_now: bool) -> Result<(), Failure> {
    use update_delayed_event::UpdateAction;
    let action = if send_now {
        UpdateAction::Send
    } else {
        UpdateAction::Cancel
    };
    let request = update_delayed_event::msc4140_v1::Request::new(delay_id, action);
    client.send(request).await.map(drop).map_err(Failure::from)
}

fn due_ms(running_since_ms: u64, delay: Duration) -> u64 {
    running_since_ms.saturating_add(u64::try_from(delay.as_millis()).unwrap_or(u64::MAX))
}

fn body_of<T>(content: &matrix_sdk::ruma::serde::Raw<T>) -> String {
    content
        .get_field::<String>("body")
        .ok()
        .flatten()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn due_time_adds_wait_saturating() {
        assert_eq!(due_ms(1_000, Duration::from_secs(60)), 61_000);
        assert_eq!(due_ms(u64::MAX, Duration::from_secs(1)), u64::MAX);
    }

    #[test]
    fn held_content_text_is_body() {
        let raw: matrix_sdk::ruma::serde::Raw<serde_json::Value> =
            matrix_sdk::ruma::serde::Raw::new(
                &serde_json::json!({"msgtype": "m.text", "body": "hi"}),
            )
            .expect("raw");
        assert_eq!(body_of(&raw), "hi");
        let empty: matrix_sdk::ruma::serde::Raw<serde_json::Value> =
            matrix_sdk::ruma::serde::Raw::new(&serde_json::json!({})).expect("raw");
        assert_eq!(body_of(&empty), "");
    }

    // Uses the unstable path, with the delay in milliseconds.
    #[matrix_sdk_test::async_test]
    async fn test_scheduled_send_carries_delay_param() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use wiremock::matchers::{method, path_regex, query_param};
        use wiremock::{Mock, ResponseTemplate};
        let server = MatrixMockServer::new().await;
        Mock::given(method("GET"))
            .and(wiremock::matchers::path("/_matrix/client/versions"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "versions": ["v1.11"],
                "unstable_features": {"org.matrix.msc4140": true},
            })))
            .mount(server.server())
            .await;
        let client = server.client_builder().no_server_versions().build().await;
        let room = server
            .sync_joined_room(&client, matrix_sdk::ruma::room_id!("!plain:localhost"))
            .await;
        assert_eq!(
            super::advertised(&client).await,
            Some(true),
            "the flag of /versions"
        );
        Mock::given(method("PUT"))
            .and(path_regex(r"/rooms/.*/send/m\.room\.message/"))
            .and(query_param("org.matrix.msc4140.delay", "3600000"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"delay_id": "d1"})),
            )
            .expect(1)
            .mount(server.server())
            .await;
        send_held(&room, "later".to_owned(), Duration::from_hours(1))
            .await
            .expect("held");
        assert_eq!(
            refusal(&room),
            Some(Refusal::NotKnown),
            "unknown encryption refused"
        );
        assert!(send_later(&room, "x".to_owned(), Duration::from_hours(1))
            .await
            .is_err());
    }

    #[matrix_sdk_test::async_test]
    async fn test_unrecognized_delay_marks_not_served() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use wiremock::matchers::{method, path_regex};
        use wiremock::{Mock, ResponseTemplate};
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_plain_room(
            &server,
            matrix_sdk::ruma::room_id!("!old:localhost"),
        )
        .await;
        Mock::given(method("PUT"))
            .and(path_regex(r"/rooms/.*/send/m\.room\.message/"))
            .respond_with(ResponseTemplate::new(404).set_body_json(serde_json::json!({
                "errcode": "M_UNRECOGNIZED",
                "error": "Unrecognized request",
            })))
            .mount(server.server())
            .await;
        assert!(
            send_held(&room, "later".to_owned(), Duration::from_hours(1))
                .await
                .is_err()
        );
        assert_eq!(refusal(&room), Some(Refusal::NotServed));
    }

    #[matrix_sdk_test::async_test]
    async fn test_list_without_flag_marks_not_served() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_plain_room(
            &server,
            matrix_sdk::ruma::room_id!("!plain:localhost"),
        )
        .await;
        assert_eq!(super::advertised(&room.client()).await, Some(false));
        assert!(list(&room).await.expect("a list").is_empty());
        assert_eq!(refusal(&room), Some(Refusal::NotServed));
    }
}
