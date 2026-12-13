//! Kick or ban that also asks the homeserver to delete the user's messages: open MSC4293,
//! `org.matrix.msc4293.redact_events`, sent as raw state (the SDK has no field for it). Synapse
//! drops it unless an experimental option is on, so the UI checks the field and one message first.

use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::{EventId, UserId};
use matrix_sdk::Room;
use serde_json::{json, Value};

use super::Action;
use crate::matrix::archive::read as read_archive;
use crate::matrix::members::MembersError;

const FIELD: &str = "org.matrix.msc4293.redact_events";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum FlagOutcome {
    #[default]
    NotAsked,
    Applied,
    /// The member event kept the field but no message proves the deletion.
    Carried,
    /// The homeserver dropped the field or took no member event.
    Unsupported,
}

fn membership(action: Action) -> Option<&'static str> {
    match action {
        Action::Kick => Some("leave"),
        Action::Ban => Some("ban"),
        Action::Unban | Action::Delete => None,
    }
}

fn content(action: Action, reason: Option<&str>) -> Option<Value> {
    let mut content = json!({ "membership": membership(action)?, FIELD: true });
    if let Some(reason) = reason.filter(|reason| !reason.is_empty()) {
        content["reason"] = Value::from(reason);
    }
    Some(content)
}

fn redact_events_enabled(content: &Value) -> bool {
    content.get(FIELD).and_then(Value::as_bool) == Some(true)
}

fn reads_as_deleted(event: &Value) -> bool {
    let named = event
        .get("unsigned")
        .and_then(|unsigned| unsigned.get("redacted_because"))
        .is_some();
    let empty = event
        .get("content")
        .and_then(Value::as_object)
        .is_some_and(serde_json::Map::is_empty);
    named || empty
}

pub(crate) async fn remove_with_redaction(
    room: &Room,
    action: Action,
    user: &UserId,
    reason: Option<&str>,
) -> Result<FlagOutcome, MembersError> {
    let Some(content) = content(action, reason) else {
        return Ok(FlagOutcome::NotAsked);
    };
    let sent = room
        .send_state_event_raw("m.room.member", user.as_str(), content)
        .await;
    if let Err(error) = sent {
        // A refusal or rate limit says nothing about the field.
        if matches!(
            error.client_api_error_kind(),
            Some(ErrorKind::Forbidden | ErrorKind::LimitExceeded(_))
        ) {
            return Err(error.into());
        }
        // A lost answer can follow a change the homeserver made, and a second kick of someone who
        // left is refused, so this reads the state first.
        let now = member_content(room, user).await;
        if !applied(now.as_ref(), action) {
            tracing::warn!(%error, "failed to send member event with redaction field");
            plain(room, action, user, reason).await?;
            return Ok(FlagOutcome::Unsupported);
        }
        if !now.as_ref().is_some_and(redact_events_enabled) {
            return Ok(FlagOutcome::Unsupported);
        }
    } else if !member_content(room, user)
        .await
        .as_ref()
        .is_some_and(redact_events_enabled)
    {
        return Ok(FlagOutcome::Unsupported);
    }
    Ok(if newest_message_is_deleted(room, user).await {
        FlagOutcome::Applied
    } else {
        FlagOutcome::Carried
    })
}

async fn plain(
    room: &Room,
    action: Action,
    user: &UserId,
    reason: Option<&str>,
) -> Result<(), MembersError> {
    let user = user.to_owned();
    match action {
        Action::Kick => super::kick(room, &user, reason).await,
        Action::Ban => super::ban(room, &user, reason).await,
        Action::Unban | Action::Delete => Ok(()),
    }
}

async fn member_content(room: &Room, user: &UserId) -> Option<Value> {
    match crate::matrix::state_fetch::raw_key(room, StateEventType::RoomMember, user.as_str()).await
    {
        Ok(content) => content.map(Value::Object),
        Err(error) => {
            tracing::warn!(%error, "failed to read back member event");
            None
        }
    }
}

fn applied(content: Option<&Value>, action: Action) -> bool {
    let now = content.and_then(|content| content.get("membership")?.as_str());
    now.is_some() && now == membership(action)
}

async fn newest_message_is_deleted(room: &Room, user: &UserId) -> bool {
    let entries = read_archive(room).await;
    let Some(newest) = entries.iter().rev().find(|entry| {
        entry.sender == user.as_str()
            && !entry.body_state.is_deleted()
            && !entry.event_id.is_empty()
    }) else {
        return false;
    };
    let Ok(event_id) = EventId::parse(&newest.event_id) else {
        return false;
    };
    match room.event(&event_id, None).await {
        Ok(event) => serde_json::from_str::<Value>(event.raw().json().get())
            .is_ok_and(|event| reads_as_deleted(&event)),
        Err(error) => {
            tracing::debug!(%error, "failed to read message back after ban");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn homeserver_change_not_resent() {
        let banned = json!({"membership": "ban", FIELD: true});
        assert!(applied(Some(&banned), Action::Ban));
        assert!(!applied(Some(&banned), Action::Kick));
        assert!(!applied(Some(&json!({"membership": "join"})), Action::Ban));
        assert!(!applied(None, Action::Ban));
    }

    #[test]
    fn kick_and_ban_carry_field() {
        assert_eq!(
            content(Action::Ban, Some("spam")),
            Some(json!({"membership": "ban", FIELD: true, "reason": "spam"}))
        );
        assert_eq!(
            content(Action::Kick, None),
            Some(json!({"membership": "leave", FIELD: true}))
        );
        assert_eq!(
            content(Action::Kick, Some("")),
            Some(json!({"membership": "leave", FIELD: true})),
            "empty reason omitted"
        );
        assert_eq!(content(Action::Unban, None), None);
        assert_eq!(content(Action::Delete, None), None);
    }

    #[test]
    fn field_must_be_true() {
        assert!(redact_events_enabled(
            &json!({"membership": "ban", FIELD: true})
        ));
        assert!(!redact_events_enabled(
            &json!({"membership": "ban", FIELD: false})
        ));
        assert!(!redact_events_enabled(&json!({"membership": "ban"})));
    }

    #[test]
    fn deleted_by_redaction_or_empty() {
        assert!(reads_as_deleted(&json!({
            "content": {},
            "unsigned": {"redacted_because": {"type": "m.room.redaction"}}
        })));
        assert!(reads_as_deleted(&json!({"content": {}})));
        assert!(!reads_as_deleted(&json!({"content": {"body": "hi"}})));
    }
}

#[cfg(test)]
mod sdk_tests {
    use matrix_sdk::ruma::events::StateEventType;
    use matrix_sdk::ruma::{owned_event_id, room_id, user_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;

    const BO: &str = "@bob:localhost";

    async fn room(server: &MatrixMockServer) -> Room {
        crate::test_support::mock_joined_room(server, room_id!("!mod:localhost")).await
    }

    async fn member_reads(server: &MatrixMockServer, content: Value) {
        Mock::given(method("GET"))
            .and(path_regex(r"/state/m\.room\.member/@bob:localhost$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(content))
            .mount(server.server())
            .await;
    }

    async fn ban_bo(room: &Room) -> Result<FlagOutcome, MembersError> {
        remove_with_redaction(room, Action::Ban, user_id!("@bob:localhost"), Some("spam")).await
    }

    #[async_test]
    async fn test_ban_keeping_field_is_carried() {
        let server = MatrixMockServer::new().await;
        let room = room(&server).await;
        server
            .mock_room_send_state()
            .for_type(StateEventType::RoomMember)
            .for_key(BO.to_owned())
            .body_matches_partial_json(json!({"membership": "ban", FIELD: true, "reason": "spam"}))
            .ok(owned_event_id!("$ban"))
            .mock_once()
            .mount()
            .await;
        server.mock_ban_user().ok().never().mount().await;
        member_reads(&server, json!({"membership": "ban", FIELD: true})).await;

        assert_eq!(ban_bo(&room).await.expect("the ban"), FlagOutcome::Carried);
    }

    #[async_test]
    async fn test_dropped_field_is_unsupported() {
        let server = MatrixMockServer::new().await;
        let room = room(&server).await;
        server
            .mock_room_send_state()
            .for_type(StateEventType::RoomMember)
            .ok(owned_event_id!("$ban"))
            .mount()
            .await;
        member_reads(&server, json!({"membership": "ban", "reason": "spam"})).await;

        assert_eq!(
            ban_bo(&room).await.expect("the ban"),
            FlagOutcome::Unsupported
        );
    }

    #[async_test]
    async fn test_failed_member_event_plain_ban() {
        let server = MatrixMockServer::new().await;
        let room = room(&server).await;
        server
            .mock_room_send_state()
            .for_type(StateEventType::RoomMember)
            .error500()
            .mount()
            .await;
        server.mock_ban_user().ok().mock_once().mount().await;

        assert_eq!(
            ban_bo(&room).await.expect("the ban"),
            FlagOutcome::Unsupported
        );
    }

    #[async_test]
    async fn test_refused_ban_errors_no_fallback() {
        let server = MatrixMockServer::new().await;
        let room = room(&server).await;
        server
            .mock_room_send_state()
            .for_type(StateEventType::RoomMember)
            .respond_with(ResponseTemplate::new(403).set_body_json(json!({
                "errcode": "M_FORBIDDEN",
                "error": "You can't ban this person"
            })))
            .mount()
            .await;
        server.mock_ban_user().ok().never().mount().await;

        assert!(ban_bo(&room).await.is_err());
    }

    // The ban fails so the user can retry. No plain ban goes out without the redaction.
    #[async_test]
    async fn test_rate_limit_not_unsupported() {
        let server = MatrixMockServer::new().await;
        let room = room(&server).await;
        server
            .mock_room_send_state()
            .for_type(StateEventType::RoomMember)
            .respond_with(ResponseTemplate::new(429).set_body_json(json!({
                "errcode": "M_LIMIT_EXCEEDED",
                "error": "Too many requests",
                "retry_after_ms": 10
            })))
            .mount()
            .await;
        server.mock_ban_user().ok().never().mount().await;

        assert!(ban_bo(&room).await.is_err());
    }
}
