//! Creating rooms and direct messages, user-directory search, inviting and forgetting
//! rooms. Thin wrappers over `matrix-sdk`.

use matrix_sdk::ruma::api::client::room::create_room::{
    self,
    v3::{CreationContent, RoomPreset},
};
use matrix_sdk::ruma::api::client::room::Visibility;
use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::ruma::events::room::avatar::RoomAvatarEventContent;
use matrix_sdk::ruma::events::room::encryption::RoomEncryptionEventContent;
use matrix_sdk::ruma::events::room::join_rules::{AllowRule, RoomJoinRulesEventContent};
use matrix_sdk::ruma::events::InitialStateEvent;
use matrix_sdk::ruma::room::RoomType;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedRoomId, OwnedUserId};
use matrix_sdk::{Client, Room};

#[derive(Debug, thiserror::Error)]
pub(crate) enum CreateError {
    #[error(transparent)]
    Sdk(#[from] matrix_sdk::Error),
    #[error(transparent)]
    Http(#[from] matrix_sdk::HttpError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("invalid user id")]
    UserId,
    #[error("the space didn't list the new room: {0}")]
    SpaceLink(matrix_sdk::Error),
    #[error("the address is in use")]
    AddressTaken,
    #[error("the picture has no known type")]
    Mime,
    #[error("the server took too long")]
    TimedOut,
}

// Cap for a user search, retries included. The SDK retries a transient error without end.
const CALL_LIMIT: std::time::Duration = std::time::Duration::from_secs(60);

async fn bounded<T, E: Into<CreateError>>(
    call: impl std::future::Future<Output = Result<T, E>>,
) -> Result<T, CreateError> {
    match tokio::time::timeout(CALL_LIMIT, call).await {
        Ok(answer) => answer.map_err(Into::into),
        Err(_) => Err(CreateError::TimedOut),
    }
}

from_panicked!(CreateError, |panicked| Self::Sdk(panicked.into()));

/// Public spaces are listed in the room directory and get `alias_localpart` (a local part, as on
/// [`NewRoom`]) as the main alias. Private spaces take none.
pub(crate) async fn create_space(
    client: &Client,
    name: &str,
    topic: &str,
    public: bool,
    alias_localpart: &str,
) -> Result<Room, CreateError> {
    let mut request = create_room::v3::Request::new();
    let name = name.trim();
    if !name.is_empty() {
        request.name = Some(name.to_owned());
    }
    let topic = topic.trim();
    if !topic.is_empty() {
        request.topic = Some(topic.to_owned());
    }
    if public {
        request.preset = Some(RoomPreset::PublicChat);
        request.visibility = Visibility::Public;
        request.room_alias_name = local_part(alias_localpart);
    } else {
        request.preset = Some(RoomPreset::PrivateChat);
        request.visibility = Visibility::Private;
    }
    let mut creation = CreationContent::new();
    creation.room_type = Some(RoomType::Space);
    request.creation_content = Some(Raw::new(&creation)?);
    // A space lists rooms and holds no conversation, so only an admin posts in it.
    request.power_level_content_override =
        Some(Raw::new(&serde_json::json!({ "events_default": 100 }))?.cast_unchecked());
    client.create_room(request).await.map_err(creation_error)
}

/// If `space` is set, the room is listed in that space once it exists.
#[derive(Debug, Clone, Default)]
pub(crate) struct NewRoom {
    pub name: String,
    pub topic: String,
    pub public: bool,
    pub encrypted: bool,
    pub space: Option<OwnedRoomId>,
    pub space_members_join: bool,
    /// Local part of the main alias (`team` in `#team:example.org`), or empty if there is none.
    pub alias_localpart: String,
    pub avatar_file: Option<(Vec<u8>, String)>,
}

// Strips `#`; `None` if empty. Callers check `is_valid_alias_localpart` first.
fn local_part(input: &str) -> Option<String> {
    let local = input.trim().trim_start_matches('#');
    (!local.is_empty()).then(|| local.to_owned())
}

/// Empty is valid (no alias).
pub(crate) fn is_valid_alias_localpart(input: &str) -> bool {
    let local = input.trim().trim_start_matches('#');
    !local.contains(|c: char| c == ':' || c == '#' || c.is_whitespace() || c.is_control())
}

pub(crate) fn suggested_alias(name: &str) -> String {
    let mut out = String::new();
    for character in name.trim().chars().flat_map(char::to_lowercase) {
        if character.is_alphanumeric() || character == '_' {
            out.push(character);
        } else if (character.is_whitespace() || character == '-') && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_owned()
}

fn creation_error(error: matrix_sdk::Error) -> CreateError {
    if error.client_api_error_kind() == Some(&ErrorKind::RoomInUse) {
        CreateError::AddressTaken
    } else {
        CreateError::Sdk(error)
    }
}

// Overrides the preset so members of the space join its private room without an invite.
fn join_rule_for(room: &NewRoom) -> Option<RoomJoinRulesEventContent> {
    match (&room.space, room.public, room.space_members_join) {
        (Some(space), false, true) => Some(RoomJoinRulesEventContent::restricted(vec![
            AllowRule::room_membership(space.clone()),
        ])),
        _ => None,
    }
}

// Whether the default room version can join through a space and, if not, the version to request
// instead.
async fn space_rule_support(client: &Client) -> Option<crate::domain::join_rule::Support> {
    let versions = client
        .homeserver_capabilities()
        .room_versions()
        .await
        .ok()?;
    // Only a stable version, as the project builds on stable protocol alone.
    let available: Vec<String> = versions
        .available
        .iter()
        .filter(|(_, stability)| {
            matches!(
                stability,
                matrix_sdk::ruma::api::client::discovery::get_capabilities::v3::RoomVersionStability::Stable
            )
        })
        .map(|(version, _)| version.to_string())
        .collect();
    let default = versions.default.to_string();
    Some(crate::domain::join_rule::support(
        crate::domain::join_rule::JoinKind::Space,
        Some(&default),
        &available,
        None,
    ))
}

/// If the space refuses the link, the room stays and the error is [`CreateError::SpaceLink`].
pub(crate) async fn create_room(client: &Client, room: &NewRoom) -> Result<Room, CreateError> {
    let mut request = create_room::v3::Request::new();
    let name = room.name.trim();
    if !name.is_empty() {
        request.name = Some(name.to_owned());
    }
    let topic = room.topic.trim();
    if !topic.is_empty() {
        request.topic = Some(topic.to_owned());
    }
    request.preset = Some(if room.public {
        RoomPreset::PublicChat
    } else {
        RoomPreset::PrivateChat
    });
    request.visibility = if room.public {
        Visibility::Public
    } else {
        Visibility::Private
    };
    if room.encrypted {
        let content = RoomEncryptionEventContent::with_recommended_defaults();
        request
            .initial_state
            .push(InitialStateEvent::with_empty_state_key(content).to_raw_any());
    }
    if let Some(rule) = join_rule_for(room) {
        use crate::domain::join_rule::Support;
        match space_rule_support(client).await {
            // With unknown capabilities the homeserver decides.
            None | Some(Support::Yes) => request
                .initial_state
                .push(InitialStateEvent::with_empty_state_key(rule).to_raw_any()),
            Some(Support::NeedsUpgrade(version)) => {
                request.room_version = matrix_sdk::ruma::RoomVersionId::try_from(version).ok();
                request
                    .initial_state
                    .push(InitialStateEvent::with_empty_state_key(rule).to_raw_any());
            }
            // No version takes the rule. The room keeps the preset's invite-only rule.
            Some(Support::No) => {}
        }
    }
    request.room_alias_name = local_part(&room.alias_localpart);
    // The avatar uploads first, and a failed upload makes no room.
    if let Some((data, mime)) = &room.avatar_file {
        let mime: mime::Mime = mime.parse().map_err(|_| CreateError::Mime)?;
        let uploaded = super::media::upload_media(client, &mime, data.clone()).await?;
        let mut avatar = RoomAvatarEventContent::new();
        avatar.url = Some(uploaded.content_uri);
        request
            .initial_state
            .push(InitialStateEvent::with_empty_state_key(avatar).to_raw_any());
    }
    let created = client.create_room(request).await.map_err(creation_error)?;
    if let Some(space) = &room.space {
        super::spaces::add_room_to_space(client, space, created.room_id())
            .await
            .map_err(CreateError::SpaceLink)?;
    }
    Ok(created)
}

// The DM this session made with each user, behind its own lock. A new room counts as a DM only
// once `m.direct` comes back. A second call before then would make a second room.
type MadeDm = std::sync::Arc<tokio::sync::Mutex<Option<OwnedRoomId>>>;

static MADE_DMS: crate::support::session_scope::Scoped<
    std::collections::BTreeMap<OwnedUserId, MadeDm>,
> = crate::support::session_scope::Scoped::new(std::collections::BTreeMap::new);

/// The existing DM with `user_id`, else a new one. `Client::create_dm` alone makes a new room each
/// time. One call per user runs at a time. Two in flight both missed the room and made two.
pub(crate) async fn open_or_create_dm(client: &Client, user_id: &str) -> Result<Room, CreateError> {
    let user = OwnedUserId::try_from(user_id).map_err(|_| CreateError::UserId)?;
    let slot = MADE_DMS.lock().entry(user.clone()).or_default().clone();
    let mut made = slot.lock().await;
    if let Some(room) = client.get_dm_room(&user) {
        return Ok(room);
    }
    if let Some(room) = made
        .as_ref()
        .and_then(|room_id| client.get_room(room_id))
        .filter(|room| room.state() != matrix_sdk::RoomState::Left)
    {
        return Ok(room);
    }
    // No overall limit. A creation cut off after the server made the room would make a second
    // one on retry. The SDK sends the creation once, under its request timeout.
    let room = client.create_dm(&user).await?;
    *made = Some(room.room_id().to_owned());
    Ok(room)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UserSearchResult {
    pub user_id: String,
    pub display_name: String,
}

pub(crate) async fn invite_user(room: &Room, user_id: &str) -> Result<(), CreateError> {
    let user = OwnedUserId::try_from(user_id).map_err(|_| CreateError::UserId)?;
    room.invite_user_by_id(&user).await?;
    Ok(())
}

/// Leaves first if the account is in the room. An invite is only declined. The next sync marks it
/// left.
pub(crate) async fn forget_room(room: &Room) -> Result<(), CreateError> {
    let state = room.state();
    if state == matrix_sdk::RoomState::Invited {
        super::forget::decline_invite(room).await?;
        return Ok(());
    }
    if must_leave_first(state) {
        room.leave().await?;
    }
    super::forget::forget_left_room(room).await?;
    Ok(())
}

pub(crate) fn must_leave_first(state: matrix_sdk::RoomState) -> bool {
    use matrix_sdk::RoomState;
    matches!(
        state,
        RoomState::Joined | RoomState::Invited | RoomState::Knocked
    )
}

fn directory_name(name: Option<&str>) -> String {
    super::names::shown_name(name).unwrap_or_default()
}

async fn search_users(client: &Client, term: &str) -> Result<Vec<UserSearchResult>, CreateError> {
    let response = bounded(client.search_users(term, 20)).await?;
    Ok(response
        .results
        .into_iter()
        .map(|user| UserSearchResult {
            display_name: directory_name(user.display_name.as_deref()),
            user_id: user.user_id.to_string(),
        })
        .collect())
}

#[derive(Debug, Default)]
pub(crate) struct UsersFound {
    pub found_users: Vec<UserSearchResult>,
    pub directory_failed: bool,
}

// Cap on the profile lookup for a complete user ID. A wrong or half-typed host can hold a
// federation request open.
const PROFILE_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

async fn exact_row(client: &Client, id: OwnedUserId) -> UserSearchResult {
    let name = tokio::time::timeout(PROFILE_WAIT, super::profile::profile_name(client, &id))
        .await
        .unwrap_or_else(|_| crate::domain::matrix_uri::localpart(id.as_str()).to_owned());
    UserSearchResult {
        display_name: name,
        user_id: id.to_string(),
    }
}

async fn both<A, B>(
    exact: impl std::future::Future<Output = A>,
    directory: impl std::future::Future<Output = B>,
) -> (A, B) {
    futures_util::future::join(exact, directory).await
}

/// A full user ID is always the first result. Many directories list only users who share a
/// room with you. Its profile and the directory are queried concurrently.
pub(crate) async fn find_users(client: &Client, term: &str) -> UsersFound {
    let exact = async {
        match OwnedUserId::try_from(term.trim()) {
            Ok(id) => Some(exact_row(client, id).await),
            Err(_) => None,
        }
    };
    let (exact, directory) = both(exact, search_users(client, term.trim())).await;
    let (found, directory_failed) = match directory {
        Ok(found) => (found, false),
        Err(error) => {
            tracing::debug!(%error, "user directory did not answer");
            (Vec::new(), true)
        }
    };
    UsersFound {
        found_users: with_exact(exact, found),
        directory_failed,
    }
}

fn with_exact(
    exact: Option<UserSearchResult>,
    found: Vec<UserSearchResult>,
) -> Vec<UserSearchResult> {
    let Some(mut exact) = exact else {
        return found;
    };
    let mut rest = Vec::with_capacity(found.len());
    for user in found {
        if user.user_id == exact.user_id {
            if exact.display_name.is_empty() {
                exact.display_name = user.display_name;
            }
        } else {
            rest.push(user);
        }
    }
    let mut found_users = vec![exact];
    found_users.extend(rest);
    found_users
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod search_tests;

#[cfg(test)]
mod dm_tests;
