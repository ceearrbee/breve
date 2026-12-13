//! Room state read from the homeserver, which sliding sync's `required_state` omits (server ACL,
//! guest access, `im.ponies`). A default built from the store could overwrite the server's.

use std::time::Duration;

use matrix_sdk::config::RequestConfig;
use matrix_sdk::ruma::api::client::state::{get_state_event_for_key, get_state_events};
use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::ruma::events::{AnyStateEvent, StateEventType, StaticEventContent};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::Room;
use serde::de::DeserializeOwned;

// A large room answers with every member event.
const ROOM_STATE_TIMEOUT: Duration = Duration::from_secs(90);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Fetched<C> {
    Present(C),
    Absent,
    /// Read failed or the event doesn't parse, so nothing may be written from it.
    Unknown,
}

pub(crate) async fn fetch<C>(room: &Room) -> Fetched<C>
where
    C: StaticEventContent + DeserializeOwned,
{
    fetch_key(room, "").await
}

pub(crate) async fn fetch_key<C>(room: &Room, key: &str) -> Fetched<C>
where
    C: StaticEventContent + DeserializeOwned,
{
    let request = get_state_event_for_key::v3::Request::new(
        room.room_id().to_owned(),
        StateEventType::from(C::TYPE),
        key.to_owned(),
    );
    match room.client().send(request).await {
        Ok(response) => parse(response.into_content().json().get()),
        Err(error) if error.client_api_error_kind() == Some(&ErrorKind::NotFound) => {
            Fetched::Absent
        }
        Err(error) => {
            tracing::warn!(
                "{} event not read: {}",
                C::TYPE,
                crate::support::net::describe_http(&error)
            );
            Fetched::Unknown
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum RawReadError {
    #[error(transparent)]
    Http(#[from] matrix_sdk::HttpError),
    #[error("the state event does not parse: {0}")]
    Parse(#[from] serde_json::Error),
}

/// Raw JSON as the homeserver holds it. Keys no ruma type knows survive. `None` if absent.
pub(crate) async fn raw_key(
    room: &Room,
    event_type: StateEventType,
    key: &str,
) -> Result<Option<serde_json::Map<String, serde_json::Value>>, RawReadError> {
    let request = get_state_event_for_key::v3::Request::new(
        room.room_id().to_owned(),
        event_type,
        key.to_owned(),
    );
    match room.client().send(request).await {
        Ok(response) => Ok(Some(serde_json::from_str(
            response.into_content().json().get(),
        )?)),
        Err(error) if error.client_api_error_kind() == Some(&ErrorKind::NotFound) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// The only reader of a whole room state, under [`ROOM_STATE_TIMEOUT`]. The answer holds every
/// member of a large room. Only the requested types stay in memory.
pub(crate) async fn room_state_of(
    room: &Room,
    types: &[&str],
) -> Result<Vec<Raw<AnyStateEvent>>, matrix_sdk::HttpError> {
    let request = get_state_events::v3::Request::new(room.room_id().to_owned());
    let response = room
        .client()
        .send(request)
        .with_request_config(
            RequestConfig::new()
                .timeout(ROOM_STATE_TIMEOUT)
                .retry_limit(1),
        )
        .await?;
    Ok(of_types(response.room_state, types))
}

// Reads the type field first. An irrelevant event is never fully parsed.
fn of_types<T>(events: Vec<Raw<T>>, types: &[&str]) -> Vec<Raw<T>> {
    events
        .into_iter()
        .filter(|raw| {
            raw.get_field::<String>("type")
                .ok()
                .flatten()
                .is_some_and(|kind| types.contains(&kind.as_str()))
        })
        .collect()
}

// A redacted event has empty content, which the spec reads as no event.
fn parse<C>(json: &str) -> Fetched<C>
where
    C: StaticEventContent + DeserializeOwned,
{
    if serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(json)
        .is_ok_and(|object| object.is_empty())
    {
        return Fetched::Absent;
    }
    match serde_json::from_str(json) {
        Ok(content) => Fetched::Present(content),
        Err(error) => {
            // A serde error's text quotes the content it refused.
            tracing::warn!(
                kind = ?error.classify(),
                line = error.line(),
                column = error.column(),
                "{} event failed to parse",
                C::TYPE
            );
            Fetched::Unknown
        }
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::room::guest_access::{GuestAccess, RoomGuestAccessEventContent};

    use serde_json::json;

    use super::{of_types, parse, Fetched};

    fn raw(value: serde_json::Value) -> matrix_sdk::ruma::serde::Raw<serde_json::Value> {
        serde_json::from_value(value).expect("raw json wraps")
    }

    #[test]
    fn state_read_filters_requested_types() {
        let events = vec![
            raw(json!({ "type": "m.room.member", "state_key": "@bob:example.org", "content": {} })),
            raw(json!({ "type": "m.widget", "state_key": "w1", "content": {} })),
            raw(json!({ "type": "io.element.widgets.layout", "state_key": "", "content": {} })),
            raw(json!({ "state_key": "", "content": {} })),
            raw(json!({ "type": 5, "state_key": "", "content": {} })),
        ];
        let kept = of_types(events, &["m.widget", "io.element.widgets.layout"]);
        assert_eq!(kept.len(), 2);
        assert!(of_types(kept, &[]).is_empty(), "no type, no event");
    }

    fn read(json: &str) -> Fetched<RoomGuestAccessEventContent> {
        parse(json)
    }

    #[test]
    fn redacted_event_is_absent() {
        assert!(matches!(read("{}"), Fetched::Absent));
        assert!(matches!(read(" { } "), Fetched::Absent));
    }

    #[test]
    fn broken_state_event_reads_unknown() {
        assert!(matches!(
            read(r#"{"guest_access":"can_join"}"#),
            Fetched::Present(content) if content.guest_access == GuestAccess::CanJoin
        ));
        assert!(matches!(read(r#"{"other":1}"#), Fetched::Unknown));
    }
}
