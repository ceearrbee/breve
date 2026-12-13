//! Joining from the directory, and the messages for a failed join.

use matrix_sdk::ruma::{OwnedRoomId, RoomOrAliasId, ServerName};
use matrix_sdk::Client;

use super::DirectoryError;

/// A bare room ID carries no routing, so it needs via-servers.
pub(crate) async fn join(
    client: &Client,
    id_or_alias: &RoomOrAliasId,
    via: &[matrix_sdk::ruma::OwnedServerName],
) -> Result<OwnedRoomId, DirectoryError> {
    let room = client.join_room_by_id_or_alias(id_or_alias, via).await?;
    Ok(room.room_id().to_owned())
}

pub(crate) async fn knock(
    client: &Client,
    id_or_alias: &RoomOrAliasId,
    via: Vec<matrix_sdk::ruma::OwnedServerName>,
    reason: Option<String>,
) -> Result<OwnedRoomId, DirectoryError> {
    let room = client.knock(id_or_alias.to_owned(), reason, via).await?;
    Ok(room.room_id().to_owned())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JoinFailure {
    /// The room needs an invite, or the account is banned.
    Refused,
    NoSuchRoom,
    RateLimited,
    /// The homeserver gave no answer, or none that says why.
    Other,
}

impl DirectoryError {
    pub(crate) fn join_failure(&self) -> JoinFailure {
        let kind = match self {
            Self::Http(error) => error.client_api_error_kind(),
            Self::Join(error) => error.client_api_error_kind(),
        };
        join_failure(kind)
    }
}

fn join_failure(kind: Option<&matrix_sdk::ruma::api::error::ErrorKind>) -> JoinFailure {
    use matrix_sdk::ruma::api::error::ErrorKind;
    match kind {
        Some(ErrorKind::Forbidden) => JoinFailure::Refused,
        Some(ErrorKind::NotFound) => JoinFailure::NoSuchRoom,
        Some(ErrorKind::LimitExceeded(_)) => JoinFailure::RateLimited,
        _ => JoinFailure::Other,
    }
}

pub(crate) fn join_failure_message(failure: JoinFailure) -> String {
    match failure {
        JoinFailure::Refused => {
            gettextrs::gettext("Couldn't join this room. You might need an invite from a member.")
        }
        JoinFailure::NoSuchRoom => gettextrs::gettext("No room has that address."),
        JoinFailure::RateLimited => {
            gettextrs::gettext("Too many requests to the homeserver. Try again in a moment.")
        }
        JoinFailure::Other => {
            gettextrs::gettext("Couldn't join that room. Check the address and your connection.")
        }
    }
}

/// The room ID's own server name, or none.
pub(crate) fn via_for(
    room_id: &matrix_sdk::ruma::RoomId,
) -> Vec<matrix_sdk::ruma::OwnedServerName> {
    room_id
        .server_name()
        .map(ServerName::to_owned)
        .into_iter()
        .collect()
}

#[cfg(test)]
mod join_tests {
    use matrix_sdk::ruma::api::error::ErrorKind;

    use super::{join_failure, join_failure_message, JoinFailure};

    #[test]
    fn each_refusal_has_its_own_words() {
        assert_eq!(
            join_failure(Some(&ErrorKind::Forbidden)),
            JoinFailure::Refused
        );
        assert_eq!(
            join_failure(Some(&ErrorKind::NotFound)),
            JoinFailure::NoSuchRoom
        );
        assert_eq!(join_failure(Some(&ErrorKind::Unknown)), JoinFailure::Other);
        assert_eq!(join_failure(None), JoinFailure::Other);
        let all = [
            JoinFailure::Refused,
            JoinFailure::NoSuchRoom,
            JoinFailure::RateLimited,
            JoinFailure::Other,
        ];
        let words: std::collections::HashSet<String> =
            all.iter().map(|f| join_failure_message(*f)).collect();
        assert_eq!(words.len(), all.len());
    }
}

#[cfg(test)]
mod tests {
    use super::DirectoryError;

    #[tokio::test]
    async fn failed_join_names_no_address() {
        let error = reqwest::Client::new()
            .post("http://127.0.0.1:1/_matrix/client/v3/join/%23secret%3Aexample.org")
            .send()
            .await
            .expect_err("nothing listens on port 1");
        let http = matrix_sdk::HttpError::Reqwest(error);
        let text = DirectoryError::Join(matrix_sdk::Error::Http(Box::new(http))).to_string();
        assert!(!text.contains("secret"), "{text}");
    }
}
