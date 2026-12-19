use matrix_sdk::notification_settings::RoomNotificationMode;
use matrix_sdk::ruma::api::client::room::upgrade_room;
use matrix_sdk::ruma::api::client::room::Visibility;
use matrix_sdk::ruma::events::room::avatar::ImageInfo;
use matrix_sdk::ruma::events::room::history_visibility::HistoryVisibility;
use matrix_sdk::ruma::events::room::join_rules::JoinRule;
use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::{RoomOrAliasId, RoomVersionId};
use matrix_sdk::RoomMemberships;
use matrix_sdk::{Client, Room};
use matrix_sdk_ui::timeline::RoomExt;

#[derive(Debug, thiserror::Error)]
pub(crate) enum RoomSettingsError {
    #[error("room settings operation failed: {0}")]
    Sdk(#[from] matrix_sdk::Error),
    #[error("failed to update notification settings: {0}")]
    Notif(#[from] matrix_sdk::NotificationSettingsError),
    #[error(transparent)]
    Http(#[from] matrix_sdk::HttpError),
    #[error("unsupported image type")]
    Mime,
    #[error("invalid room address")]
    Alias,
    #[error("the address names another room")]
    AliasTaken,
    #[error("the address is already on the list")]
    AlreadyListed,
    #[error("couldn't read the room's current setting")]
    NotRead,
    #[error("the setting changed since the page read it")]
    Changed,
    #[error("invalid room id or alias")]
    BadInput,
    #[error("the server list is refused: {0:?}")]
    Acl(super::server_acl::AclRefusal),
    #[error(transparent)]
    Members(#[from] super::members::MembersError),
    #[error("couldn't open the room's timeline: {0}")]
    Timeline(matrix_sdk_ui::timeline::Error),
}

from_panicked!(RoomSettingsError, |panicked| Self::Sdk(panicked.into()));

/// Decoupled from the SDK enum so the GTK side never depends on `matrix-sdk` types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NotifMode {
    Default,
    All,
    Mentions,
    Mute,
}

impl NotifMode {
    pub(crate) fn index(self) -> u32 {
        match self {
            NotifMode::Default => 0,
            NotifMode::All => 1,
            NotifMode::Mentions => 2,
            NotifMode::Mute => 3,
        }
    }

    pub(crate) fn from_index(index: u32) -> NotifMode {
        match index {
            1 => NotifMode::All,
            2 => NotifMode::Mentions,
            3 => NotifMode::Mute,
            _ => NotifMode::Default,
        }
    }

    fn from_sdk(mode: RoomNotificationMode) -> NotifMode {
        match mode {
            RoomNotificationMode::AllMessages => NotifMode::All,
            RoomNotificationMode::MentionsAndKeywordsOnly => NotifMode::Mentions,
            RoomNotificationMode::Mute => NotifMode::Mute,
        }
    }

    pub(super) fn to_sdk(self) -> Option<RoomNotificationMode> {
        match self {
            NotifMode::Default => None,
            NotifMode::All => Some(RoomNotificationMode::AllMessages),
            NotifMode::Mentions => Some(RoomNotificationMode::MentionsAndKeywordsOnly),
            NotifMode::Mute => Some(RoomNotificationMode::Mute),
        }
    }
}

#[derive(Debug, Clone)]
#[expect(clippy::struct_excessive_bools)]
pub(crate) struct RoomDetails {
    pub name: String,
    pub topic: String,
    pub alias: Option<String>,
    pub room_id: String,
    pub member_count: u64,
    /// Bridge service members (`io.element.functional_members`); `None` until members load.
    pub service_count: Option<u64>,
    pub can_edit_name: bool,
    pub can_edit_topic: bool,
    pub notif_mode: NotifMode,
    /// `None` while the state is unknown.
    pub encrypted: Option<bool>,
    pub can_ban: bool,
    pub can_edit_avatar: bool,
    /// The room state names an avatar, loaded or not.
    pub has_avatar: bool,
    /// How long the homeserver keeps messages (MSC1763); `None` is no policy or no answer.
    pub retention: Option<Retention>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Retention {
    pub max_lifetime_ms: Option<u64>,
    pub min_lifetime_ms: Option<u64>,
}

// This returns `None` while members aren't synced, and the main count stays the homeserver's
// summary.
async fn service_count(room: &Room) -> Option<u64> {
    let known = room.joined_user_ids().await.ok()?.len();
    let humans = room
        .human_member_ids_no_sync(RoomMemberships::JOIN)
        .await
        .ok()?
        .len();
    (known > 0 && known > humans).then(|| (known - humans) as u64)
}

pub(crate) fn members_line(member_count: u64, service_count: Option<u64>) -> String {
    let count = member_count.to_string();
    match service_count {
        Some(services) if services > 0 => {
            let words = crate::support::i18n::ngettext("{n} bridge", "{n} bridges", services);
            format!("{count} · {words}")
        }
        _ => count,
    }
}

pub(crate) fn retention_line(retention: Option<Retention>) -> String {
    let Some(retention) = retention else {
        return gettextrs::gettext("The homeserver keeps messages in this room");
    };
    match (retention.max_lifetime_ms, retention.min_lifetime_ms) {
        (Some(max), _) => gettextrs::gettext("The homeserver deletes messages after {n}")
            .replace("{n}", &lifetime_words(max)),
        (None, Some(min)) => gettextrs::gettext("The homeserver keeps messages for at least {n}")
            .replace("{n}", &lifetime_words(min)),
        (None, None) => gettextrs::gettext("The homeserver keeps messages in this room"),
    }
}

fn lifetime_words(ms: u64) -> String {
    const HOUR: u64 = 3_600_000;
    const DAY: u64 = 24 * HOUR;
    if ms < HOUR {
        let minutes = (ms / 60_000).max(1);
        crate::support::i18n::ngettext("{n} minute", "{n} minutes", minutes)
    } else if ms < DAY {
        crate::support::i18n::ngettext("{n} hour", "{n} hours", ms / HOUR)
    } else {
        crate::support::i18n::ngettext("{n} day", "{n} days", ms / DAY)
    }
}

/// Returns `None` with no support (see `effective_retention`) or no policy, and the row hides in
/// both cases.
pub(crate) async fn room_retention(room: &Room) -> Option<Retention> {
    let content = room.effective_retention(true).await.ok().flatten()?;
    let retention = Retention {
        max_lifetime_ms: content.max_lifetime().map(duration_ms),
        min_lifetime_ms: content.min_lifetime().map(duration_ms),
    };
    (retention.max_lifetime_ms.is_some() || retention.min_lifetime_ms.is_some())
        .then_some(retention)
}

fn duration_ms(lifetime: std::time::Duration) -> u64 {
    u64::try_from(lifetime.as_millis()).unwrap_or(u64::MAX)
}

/// `text/html` form of `m.topic`, or `None` without one.
pub(crate) async fn formatted_topic(room: &Room) -> Option<String> {
    use matrix_sdk::ruma::events::room::topic::RoomTopicEventContent;

    let event = room
        .get_state_event_static::<RoomTopicEventContent>()
        .await
        .ok()??
        .deserialize()
        .ok()?;
    // Only joined-room (`Sync`) topics have formatting worth rendering.
    event
        .as_sync()?
        .as_original()?
        .content
        .topic_block
        .text
        .find_html()
        .map(str::to_owned)
}

/// `None` means the state didn't load, and a caller that keeps a secret treats it as encrypted.
pub(crate) async fn encryption_of(room: &Room) -> Option<bool> {
    match room.latest_encryption_state().await {
        Ok(state) => known(&state),
        Err(error) => {
            tracing::debug!(%error, "failed to load encryption state");
            known(&room.encryption_state())
        }
    }
}

pub(crate) fn known(state: &matrix_sdk::EncryptionState) -> Option<bool> {
    match state {
        matrix_sdk::EncryptionState::Unknown => None,
        state => Some(state.is_encrypted()),
    }
}

pub(crate) async fn room_notif_mode(room: &Room) -> NotifMode {
    super::notification_rules::settings(&room.client())
        .await
        .get_user_defined_room_notification_mode(room.room_id())
        .await
        .map_or(NotifMode::Default, NotifMode::from_sdk)
}

pub(crate) async fn load_room_details(room: &Room) -> Result<RoomDetails, RoomSettingsError> {
    // Not `get_member`, which fetches every member of an unlisted room (minutes for a large space).
    let levels = room.power_levels_or_default().await;
    let own = room.own_user_id();
    let can = |kind: StateEventType| levels.user_can_send_state(own, kind);
    let can_edit_name = can(StateEventType::RoomName);
    let can_edit_topic = can(StateEventType::RoomTopic);

    let notif_mode = room_notif_mode(room).await;

    Ok(RoomDetails {
        name: room.name().unwrap_or_default(),
        topic: room.topic().unwrap_or_default(),
        alias: room.canonical_alias().map(|alias| alias.to_string()),
        room_id: room.room_id().to_string(),
        member_count: room.joined_members_count(),
        service_count: service_count(room).await,
        can_edit_name,
        can_edit_topic,
        notif_mode,
        encrypted: encryption_of(room).await,
        can_ban: levels.user_can_ban(room.own_user_id()),
        can_edit_avatar: can(StateEventType::RoomAvatar),
        has_avatar: room.avatar_url().is_some(),
        retention: room_retention(room).await,
    })
}

pub(crate) async fn set_room_name(room: &Room, name: String) -> Result<(), RoomSettingsError> {
    room.set_name(name).await?;
    Ok(())
}

/// A topic with Markdown also sends an `m.topic` HTML block (MSC3765) for spec-aware clients.
pub(crate) async fn set_room_topic(room: &Room, topic: &str) -> Result<(), RoomSettingsError> {
    use matrix_sdk::ruma::events::room::topic::RoomTopicEventContent;
    room.send_state_event(RoomTopicEventContent::markdown(topic))
        .await?;
    Ok(())
}

/// `input` is a localpart or a full `#alias:server`. The alias enters the directory first.
pub(crate) async fn set_room_alias(room: &Room, input: &str) -> Result<(), RoomSettingsError> {
    let own = room.own_user_id().server_name();
    let alias = super::aliases::parse_alias(input, own.as_str()).ok_or(RoomSettingsError::Alias)?;
    let privacy = room.privacy_settings();
    // Only the user's homeserver takes a new directory entry, so any other alias must already
    // resolve here.
    let published =
        alias.server_name() == own && privacy.publish_room_alias_in_room_directory(&alias).await?;
    if !published && room.client().resolve_room_alias(&alias).await?.room_id != room.room_id() {
        return Err(RoomSettingsError::AliasTaken);
    }
    // Take the other aliases from the homeserver: the store lags and would undo a newer change.
    let canonical = match super::aliases::fetch_aliases(room).await {
        // The main alias isn't repeated in the other aliases.
        Ok((_, others)) => privacy
            .update_canonical_alias(
                Some(alias.clone()),
                others.into_iter().filter(|other| *other != alias).collect(),
            )
            .await
            .map_err(RoomSettingsError::from),
        Err(error) => Err(error),
    };
    if let Err(error) = canonical {
        if published {
            if let Err(error) = privacy.remove_room_alias_from_room_directory(&alias).await {
                // The error text can hold the request path, which names the alias.
                let status = error.as_client_api_error().map(|api| api.status_code);
                tracing::warn!(?status, "new address remains in directory");
            }
        }
        return Err(error);
    }
    Ok(())
}

/// Clears the main alias `expected` and its directory entry if it leads here, keeping alternative
/// aliases. A different main alias on the server is left alone.
pub(crate) async fn clear_room_alias(
    room: &Room,
    expected: &matrix_sdk::ruma::RoomAliasId,
) -> Result<(), RoomSettingsError> {
    let (previous, others) = super::aliases::fetch_aliases(room).await?;
    if previous.as_deref() != Some(expected) {
        return Err(RoomSettingsError::Changed);
    }
    let leads_here = match &previous {
        Some(alias) => super::aliases::directory_leads_here(room, alias).await?,
        None => false,
    };
    let privacy = room.privacy_settings();
    privacy.update_canonical_alias(None, others).await?;
    if let Some(alias) = previous {
        super::aliases::remove_from_directory(room, &alias, leads_here).await?;
    }
    Ok(())
}

/// `Default` removes the room's own rules so the account default applies.
pub(crate) async fn set_room_notif(room: &Room, mode: NotifMode) -> Result<(), RoomSettingsError> {
    let _alone = super::room_keywords::one_at_a_time().await;
    let settings = super::notification_rules::settings(&room.client()).await;
    // Each mode change deletes the room's keyword rules, so they're written again afterwards.
    let keywords = super::room_keywords::of_room(&settings.ruleset().await, room.room_id());
    if !keywords.is_empty() {
        return super::room_keywords::apply(&settings, room.room_id(), mode, &keywords).await;
    }
    match mode.to_sdk() {
        Some(mode) => {
            settings
                .set_room_notification_mode(room.room_id(), mode)
                .await?;
        }
        None => {
            settings
                .delete_user_defined_room_rules(room.room_id())
                .await?;
        }
    }
    Ok(())
}

pub(crate) async fn set_room_avatar(
    room: &Room,
    mime: &str,
    data: Vec<u8>,
) -> Result<(), RoomSettingsError> {
    let mime: mime::Mime = mime.parse().map_err(|_| RoomSettingsError::Mime)?;
    let uploaded = super::media::upload_media(&room.client(), &mime, data).await?;
    let mut info = ImageInfo::default();
    info.blurhash = uploaded.blurhash;
    info.mimetype = Some(mime.to_string());
    room.set_avatar_url(&uploaded.content_uri, Some(info))
        .await?;
    Ok(())
}

pub(crate) async fn remove_room_avatar(room: &Room) -> Result<(), RoomSettingsError> {
    room.remove_avatar().await?;
    Ok(())
}

/// The SDK keeps no flag for the `m.server_notice` tag, so this reads the local store. It returns
/// `None` if the store read fails.
pub(crate) async fn is_server_notice_room(room: &Room) -> Option<bool> {
    crate::domain::server_notice::notice_flag(room.tags().await)
}

/// Setting it also clears the contradictory low-priority tag.
pub(crate) async fn set_favourite(room: &Room, on: bool) -> Result<(), RoomSettingsError> {
    room.set_is_favourite(on, None).await?;
    Ok(())
}

/// Setting it also clears the contradictory favorite tag.
pub(crate) async fn set_low_priority(room: &Room, on: bool) -> Result<(), RoomSettingsError> {
    room.set_is_low_priority(on, None).await?;
    Ok(())
}

/// Under sliding sync `room.latest_event()` often has no event ID, so this uses the timeline
/// instead.
pub(crate) async fn mark_read(room: &Room, public: bool) -> Result<(), RoomSettingsError> {
    let timeline = room.timeline().await.map_err(RoomSettingsError::Timeline)?;
    crate::matrix::timeline::mark_read(&timeline, public).await?;
    room.set_unread_flag(false).await?;
    Ok(())
}

pub(crate) async fn mark_unread(room: &Room) -> Result<(), RoomSettingsError> {
    room.set_unread_flag(true).await?;
    Ok(())
}

// No other joined member could change the settings. A member missing from the store counts.
pub(crate) async fn last_admin(room: &Room) -> bool {
    let client = room.client();
    let (Some(own), Ok(levels)) = (client.user_id(), room.power_levels().await) else {
        return false;
    };
    let admin = |user| levels.user_can_send_state(user, StateEventType::RoomPowerLevels);
    if !admin(own) {
        return false;
    }
    let creators = room.creators().unwrap_or_default();
    let others = levels.users.keys().chain(&creators);
    for user in others.filter(|user| *user != own && admin(user)) {
        match room.get_member_no_sync(user).await {
            Ok(Some(member)) if *member.membership() != MembershipState::Join => {}
            _ => return false,
        }
    }
    true
}

/// Also declines a pending invitation, which bypasses `Room::leave` (see [`super::forget`]). An
/// invitation the homeserver no longer holds is dropped from the local store.
pub(crate) async fn leave_room(room: &Room) -> Result<(), RoomSettingsError> {
    let invited = room.state() == matrix_sdk::RoomState::Invited;
    let left = if invited {
        super::forget::decline_invite(room).await
    } else {
        room.leave().await
    };
    match left {
        Ok(()) => Ok(()),
        Err(error) if invited && invite_is_gone(&error) => {
            tracing::info!("homeserver has no such invitation; removed from device");
            mark_invite_dropped(room.room_id().as_str());
            if let Err(error) = room
                .client()
                .state_store()
                .remove_room(room.room_id())
                .await
            {
                tracing::warn!(%error, "store still holds invitation");
            }
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}

// Invitations the homeserver no longer knows, declined this session. The SDK room list keeps them
// until restart. The set is per session, so the next account isn't affected.
fn dropped_invites() -> std::sync::MutexGuard<'static, std::collections::HashSet<String>> {
    static DROPPED: crate::support::session_scope::Scoped<std::collections::HashSet<String>> =
        crate::support::session_scope::Scoped::new(std::collections::HashSet::new);
    DROPPED.lock()
}

pub(crate) fn mark_invite_dropped(room_id: &str) {
    dropped_invites().insert(room_id.to_owned());
}

pub(crate) fn invite_dropped(room_id: &str) -> bool {
    dropped_invites().contains(room_id)
}

// A 404 (`M_NOT_FOUND` or `M_UNKNOWN`) or a 403, which `Room::leave` also treats as a leave.
fn invite_is_gone(error: &matrix_sdk::Error) -> bool {
    use matrix_sdk::ruma::exports::http::StatusCode;
    error.as_client_api_error().is_some_and(|api| {
        matches!(
            api.status_code,
            StatusCode::NOT_FOUND | StatusCode::FORBIDDEN
        )
    })
}

pub(crate) async fn join_room(room: &Room) -> Result<(), RoomSettingsError> {
    room.join().await?;
    Ok(())
}

pub(crate) async fn set_is_direct(room: &Room, is_direct: bool) -> Result<(), RoomSettingsError> {
    room.set_is_direct(is_direct).await?;
    Ok(())
}

pub(crate) async fn discard_room_session(room: &Room) -> Result<(), RoomSettingsError> {
    room.discard_room_key().await?;
    Ok(())
}

pub(crate) async fn enable_room_encryption(room: &Room) -> Result<(), RoomSettingsError> {
    room.enable_encryption().await?;
    Ok(())
}

pub(crate) async fn set_join_rule(room: &Room, rule: JoinRule) -> Result<(), RoomSettingsError> {
    room.privacy_settings().update_join_rule(rule).await?;
    Ok(())
}

pub(crate) async fn set_history_visibility(
    room: &Room,
    visibility: HistoryVisibility,
) -> Result<(), RoomSettingsError> {
    room.privacy_settings()
        .update_room_history_visibility(visibility)
        .await?;
    Ok(())
}

pub(crate) async fn set_directory_visibility(
    room: &Room,
    visibility: Visibility,
) -> Result<(), RoomSettingsError> {
    room.privacy_settings()
        .update_room_visibility(visibility)
        .await?;
    Ok(())
}

pub(crate) async fn knock_room(
    client: &Client,
    id_or_alias: &str,
    reason: Option<String>,
) -> Result<(), RoomSettingsError> {
    let target = <&RoomOrAliasId>::try_from(id_or_alias)
        .map_err(|_| RoomSettingsError::BadInput)?
        .to_owned();
    client.knock(target, reason, Vec::new()).await?;
    Ok(())
}

pub(crate) async fn upgrade_room_version(
    room: &Room,
    version: &str,
) -> Result<(), RoomSettingsError> {
    let version = RoomVersionId::try_from(version).map_err(|_| RoomSettingsError::BadInput)?;
    let request = upgrade_room::v3::Request::new(room.room_id().to_owned(), version);
    let client = room.client();
    let answer = client.send(request).await?;
    // The new room replaces the old one in its spaces once it arrives, and the page doesn't wait.
    let (old, new) = (room.room_id().to_owned(), answer.replacement_room);
    crate::support::runtime::spawn_detached(async move {
        crate::matrix::spaces::carry_into_spaces(&client, &old, &new).await;
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    // Join rules and aliases both give `NotRead`, and its text names neither.
    #[test]
    fn not_read_names_no_setting() {
        let text = super::RoomSettingsError::NotRead.to_string();
        assert!(!text.contains("address"), "{text}");
    }

    #[test]
    fn declined_invite_hidden_for_session() {
        let room = "!declined-test:example.org";
        assert!(!super::invite_dropped(room));
        super::mark_invite_dropped(room);
        assert!(super::invite_dropped(room));
        crate::support::session_scope::end();
        assert!(!super::invite_dropped(room));
    }

    #[test]
    fn unknown_encryption_is_no_answer() {
        use matrix_sdk::EncryptionState;
        assert_eq!(super::known(&EncryptionState::Unknown), None);
        assert_eq!(super::known(&EncryptionState::NotEncrypted), Some(false));
    }

    #[test]
    fn invite_gone_on_404_403() {
        use crate::matrix::media_limiter::fixtures::api_error;
        use matrix_sdk::ruma::api::error::ErrorKind;
        use matrix_sdk::ruma::exports::http::StatusCode;
        let unknown = api_error(
            StatusCode::NOT_FOUND,
            ErrorKind::Unknown,
            "Not a known room",
        );
        assert!(super::invite_is_gone(&unknown));
        let not_found = api_error(StatusCode::NOT_FOUND, ErrorKind::NotFound, "Not found");
        assert!(super::invite_is_gone(&not_found));
        let forbidden = api_error(StatusCode::FORBIDDEN, ErrorKind::Forbidden, "No");
        assert!(super::invite_is_gone(&forbidden));
        let busy = api_error(StatusCode::BAD_GATEWAY, ErrorKind::Unknown, "Down");
        assert!(!super::invite_is_gone(&busy));
    }

    use super::{retention_line, NotifMode, Retention};

    #[test]
    fn mode_survives_index_conversion() {
        for mode in [
            NotifMode::Default,
            NotifMode::All,
            NotifMode::Mentions,
            NotifMode::Mute,
        ] {
            assert_eq!(NotifMode::from_index(mode.index()), mode);
        }
        assert_eq!(NotifMode::Default.index(), 0);
    }

    const HOUR: u64 = 3_600_000;
    const DAY: u64 = 24 * HOUR;

    #[test]
    fn retention_line_states_bound() {
        assert_eq!(
            retention_line(None),
            "The homeserver keeps messages in this room"
        );
        assert_eq!(
            retention_line(Some(Retention {
                max_lifetime_ms: Some(30 * DAY),
                min_lifetime_ms: None,
            })),
            "The homeserver deletes messages after 30 days"
        );
        assert_eq!(
            retention_line(Some(Retention {
                max_lifetime_ms: None,
                min_lifetime_ms: Some(2 * DAY),
            })),
            "The homeserver keeps messages for at least 2 days"
        );
    }

    #[test]
    fn longest_lifetime_is_one_stated() {
        assert_eq!(
            retention_line(Some(Retention {
                max_lifetime_ms: Some(DAY),
                min_lifetime_ms: Some(HOUR),
            })),
            "The homeserver deletes messages after 1 day"
        );
    }

    #[test]
    fn short_lifetime_stated_in_minutes() {
        assert_eq!(
            retention_line(Some(Retention {
                max_lifetime_ms: Some(90_000),
                min_lifetime_ms: None,
            })),
            "The homeserver deletes messages after 1 minute"
        );
        assert_eq!(
            retention_line(Some(Retention {
                max_lifetime_ms: Some(5 * HOUR),
                min_lifetime_ms: None,
            })),
            "The homeserver deletes messages after 5 hours"
        );
    }

    #[test]
    fn mode_index_converts_and_falls_back() {
        for mode in [
            NotifMode::Default,
            NotifMode::All,
            NotifMode::Mentions,
            NotifMode::Mute,
        ] {
            assert_eq!(NotifMode::from_index(mode.index()), mode);
        }
        assert_eq!(NotifMode::Default.index(), 0);
        assert_eq!(NotifMode::from_index(99), NotifMode::Default);
    }

    #[test]
    fn mode_survives_sdk_conversion() {
        for mode in [NotifMode::All, NotifMode::Mentions, NotifMode::Mute] {
            let sdk = mode.to_sdk().expect("a mode of the room's own");
            assert_eq!(NotifMode::from_sdk(sdk), mode);
        }
        assert_eq!(NotifMode::Default.to_sdk(), None);
    }
}

#[cfg(test)]
mod sdk_tests {
    use std::collections::BTreeMap;

    use matrix_sdk::ruma::events::room::member::{MembershipState, RoomMemberEventContent};
    use matrix_sdk::ruma::events::room::name::RoomNameEventContent;
    use matrix_sdk::ruma::events::room::topic::RoomTopicEventContent;
    use matrix_sdk::ruma::{int, room_id, RoomVersionId};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::{async_test, JoinedRoomBuilder};

    use super::{last_admin, load_room_details, NotifMode};

    async fn levels_room(other: MembershipState) -> bool {
        let room_id = room_id!("!room:localhost");
        let other_user = matrix_sdk::ruma::user_id!("@other:localhost");
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let own = client.user_id().expect("signed in").to_owned();
        let f = EventFactory::new().room(room_id);
        let levels = BTreeMap::from([(own.clone(), int!(100)), (other_user.to_owned(), int!(100))]);
        let room = server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(room_id)
                    .add_state_event(f.create(&own, RoomVersionId::V11))
                    .add_state_event(f.power_levels().set_users(levels).sender(&own))
                    .add_state_event(
                        f.event(RoomMemberEventContent::new(other))
                            .sender(other_user)
                            .state_key(other_user),
                    ),
            )
            .await;
        last_admin(&room).await
    }

    #[async_test]
    async fn test_sole_joined_admin_is_last() {
        assert!(levels_room(MembershipState::Leave).await);
    }

    #[async_test]
    async fn test_second_admin_not_last() {
        assert!(!levels_room(MembershipState::Join).await);
    }

    #[async_test]
    async fn test_load_gates_editing_by_power() {
        let room_id = room_id!("!room:localhost");

        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        // `load_room_details()` gates editing on the user's power, so the user must hold it.
        let owned_creator = client.user_id().expect("client is logged in").to_owned();
        let creator = &*owned_creator;
        let room = server.sync_joined_room(&client, room_id).await;

        let f = EventFactory::new().room(room_id);
        let mut levels = BTreeMap::from([(creator.to_owned(), int!(100))]);
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(room_id)
                    .add_state_event(f.create(creator, RoomVersionId::V11))
                    .add_state_event(
                        f.power_levels()
                            .set_users(std::mem::take(&mut levels))
                            .sender(creator),
                    )
                    .add_state_event(
                        f.event(RoomNameEventContent::new("The Room".to_owned()))
                            .sender(creator)
                            .state_key(""),
                    )
                    .add_state_event(
                        f.event(RoomTopicEventContent::new("A topic".to_owned()))
                            .sender(creator)
                            .state_key(""),
                    ),
            )
            .await;

        // Power levels decide what the user can edit. The load must not fetch every member of a
        // large room.
        let creator_member = f
            .event(RoomMemberEventContent::new(MembershipState::Join))
            .sender(creator)
            .state_key(creator)
            .into_raw();
        server
            .mock_get_members()
            .ok(vec![creator_member])
            .never()
            .mount()
            .await;

        let details = load_room_details(&room).await.unwrap();

        assert_eq!(details.name, "The Room");
        assert_eq!(details.topic, "A topic");
        assert_eq!(details.room_id, room_id.to_string());
        assert!(details.can_edit_name, "creator (100) can edit the name");
        assert!(details.can_edit_topic, "creator (100) can edit the topic");
        assert_eq!(details.notif_mode, NotifMode::Default);
    }

    #[async_test]
    async fn test_ordinary_member_cannot_edit() {
        let room_id = room_id!("!space:localhost");
        let other = matrix_sdk::ruma::user_id!("@admin:localhost");

        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room = server.sync_joined_room(&client, room_id).await;

        let f = EventFactory::new().room(room_id);
        let mut levels = BTreeMap::from([(other.to_owned(), int!(100))]);
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(room_id)
                    .add_state_event(f.create(other, RoomVersionId::V11))
                    .add_state_event(
                        f.power_levels()
                            .set_users(std::mem::take(&mut levels))
                            .sender(other),
                    ),
            )
            .await;
        server.mock_get_members().error500().never().mount().await;

        let details = load_room_details(&room).await.expect("the settings load");

        assert!(!details.can_edit_name);
        assert!(!details.can_edit_topic);
    }
}
