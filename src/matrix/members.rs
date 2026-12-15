use matrix_sdk::room::RoomMember;
use matrix_sdk::ruma::events::room::member::{MembershipState, RoomMemberEventContent};
use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevels;
use matrix_sdk::ruma::events::{MessageLikeEventType, StateEventType};
use matrix_sdk::ruma::{OwnedMxcUri, OwnedUserId, UserId};
use matrix_sdk::{Room, RoomMemberships};

use crate::support::i18n::N_;

#[derive(Debug, thiserror::Error)]
pub(crate) enum MembersError {
    /// Logged. `describe_sdk` drops the request path from transport errors.
    #[error("failed to load room members: {}", crate::support::net::describe_sdk(.0))]
    Sdk(#[from] matrix_sdk::Error),
    #[error("unsupported image type")]
    Mime,
    /// The own member event is in neither the store nor the homeserver's answer, and a write with
    /// no base would erase the room nick or avatar.
    #[error("the user's own member event in the room is unknown")]
    OwnMemberUnknown,
}

from_panicked!(MembersError, |panicked| Self::Sdk(panicked.into()));

#[expect(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MemberInfo {
    pub user_id: OwnedUserId,
    pub display_name: Option<String>,
    /// Another member holds the same display name, so the list adds the user ID.
    pub name_ambiguous: bool,
    /// Lets a reload detect an avatar change.
    pub avatar_url: Option<String>,
    /// The member's power level. Room creators (room v12+) map to [`i64::MAX`].
    pub power_level: i64,
    pub muted: bool,
    pub default_level: i64,
    /// The user's own level, which is also the highest level they can grant.
    pub own_level: i64,
    pub can_kick: bool,
    pub can_ban: bool,
    /// Banned, and the user holds the ban level.
    pub can_unban: bool,
    pub can_change_power: bool,
    /// A fact about the room, not this member.
    pub can_redact_others: bool,
    /// Declared a service member by a bridge or bot (`io.element.functional_members`). The list
    /// shows them but the member count leaves them out.
    pub is_service: bool,
    /// In a call (`m.call`). This comes from the sliding-sync profile and needs no request.
    pub in_a_call: bool,
    pub in_room_call: bool,
    /// Status line (`m.status`, MSC4426) from the same profile. It is empty if there is none.
    pub status: String,
    /// When the membership last changed (a join, for a joined member), or `None` for a stripped
    /// event or a display name or avatar change.
    pub since_ms: Option<u64>,
}

pub(crate) async fn load(room: &Room, shown: Shown) -> Result<Vec<MemberInfo>, MembersError> {
    // Room-list rooms have no synced members yet, so fetch them and fall back to the cache.
    if let Err(error) = room.sync_members().await {
        tracing::warn!(%error, "failed to sync room members before listing");
    }
    load_stored(room, shown).await
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Shown {
    #[default]
    Joined,
    Invited,
    Banned,
    Left,
}

impl Shown {
    pub(crate) const ALL: [Self; 4] = [Self::Joined, Self::Invited, Self::Banned, Self::Left];

    fn memberships(self) -> RoomMemberships {
        match self {
            Self::Joined => RoomMemberships::JOIN,
            Self::Invited => RoomMemberships::INVITE,
            Self::Banned => RoomMemberships::BAN,
            Self::Left => RoomMemberships::LEAVE,
        }
    }
}

/// Like [`load`], but from the store alone. Use after a synced member event.
pub(crate) async fn load_stored(
    room: &Room,
    shown: Shown,
) -> Result<Vec<MemberInfo>, MembersError> {
    let members = room.members(shown.memberships()).await?;
    let power_levels = room.power_levels_or_default().await;
    let own = room.own_user_id().to_owned();
    // Service members (declared by a bridge) are those missing from `human_member_ids`.
    let in_call: std::collections::HashSet<OwnedUserId> =
        super::calls::call_participants(room).into_iter().collect();
    let humans: std::collections::HashSet<OwnedUserId> = room
        .human_member_ids(shown.memberships())
        .await
        .unwrap_or_default()
        .into_iter()
        .collect();
    Ok(members
        .iter()
        .map(|member| {
            let mut info = member_info_from(member, &power_levels, &own);
            info.is_service = !humans.is_empty() && !humans.contains(&info.user_id);
            info.in_room_call = in_call.contains(&info.user_id);
            info
        })
        .collect())
}

/// Ticks on each synced member or power level event so an open member list re-reads the store,
/// which already holds the change. Dropping the guards removes the handlers.
pub(crate) fn watch_member_events(
    room: &Room,
) -> (
    [matrix_sdk::event_handler::EventHandlerDropGuard; 2],
    tokio::sync::mpsc::UnboundedReceiver<()>,
) {
    use matrix_sdk::ruma::events::room::member::SyncRoomMemberEvent;
    use matrix_sdk::ruma::events::room::power_levels::SyncRoomPowerLevelsEvent;
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let client = room.client();
    let levels_tx = tx.clone();
    let members = client.add_room_event_handler(room.room_id(), move |_: SyncRoomMemberEvent| {
        let _ = tx.send(());
        async {}
    });
    let levels =
        client.add_room_event_handler(room.room_id(), move |_: SyncRoomPowerLevelsEvent| {
            let _ = levels_tx.send(());
            async {}
        });
    let guards = [members, levels].map(|handle| client.event_handler_drop_guard(handle));
    (guards, rx)
}

/// Name and ID of each joined member for `@` completion. This is lighter than [`load`].
pub(crate) async fn names(room: &Room) -> Vec<(String, String)> {
    if let Err(error) = room.sync_members().await {
        tracing::warn!(%error, "failed to sync room members before completion");
    }
    room.members(RoomMemberships::JOIN)
        .await
        .unwrap_or_default()
        .iter()
        .map(|member| {
            let id = member.user_id().to_string();
            let name = member
                .display_name()
                .map_or_else(|| id.clone(), ToOwned::to_owned);
            (name, id)
        })
        .collect()
}

/// One member plus the user's moderation permissions over them.
pub(crate) async fn member_info(room: &Room, user_id: &OwnedUserId) -> Option<MemberInfo> {
    if let Err(error) = room.sync_members().await {
        tracing::warn!(%error, "failed to sync members before profile lookup");
    }
    let member = room.get_member(user_id).await.ok().flatten()?;
    let power_levels = room.power_levels_or_default().await;
    let own = room.own_user_id().to_owned();
    Some(member_info_from(&member, &power_levels, &own))
}

fn member_info_from(
    member: &RoomMember,
    power_levels: &RoomPowerLevels,
    own: &OwnedUserId,
) -> MemberInfo {
    let target = member.user_id();
    let is_self = target == own;
    let power_level = super::power::flatten(member.power_level());
    MemberInfo {
        user_id: target.to_owned(),
        display_name: member.display_name().map(ToOwned::to_owned),
        name_ambiguous: member.name_ambiguous(),
        avatar_url: member.avatar_url().map(ToString::to_string),
        power_level,
        muted: super::power::mute::is_muted(power_levels, power_level),
        default_level: power_levels.users_default.into(),
        own_level: super::power::flatten(power_levels.for_user(own)),
        can_kick: !is_self
            && matches!(
                member.membership(),
                MembershipState::Join | MembershipState::Invite | MembershipState::Knock
            )
            && power_levels.user_can_kick_user(own, target),
        can_ban: !is_self
            && *member.membership() != MembershipState::Ban
            && power_levels.user_can_ban_user(own, target),
        can_unban: !is_self
            && *member.membership() == MembershipState::Ban
            && super::moderation::can_unban(power_levels, own)
            // Lifting a ban is a leave event, which needs power over the target.
            && power_levels.user_can_kick_user(own, target),
        can_change_power: !is_self && power_levels.user_can_change_user_power_level(own, target),
        can_redact_others: power_levels.user_can_redact_event_of_other(own),
        is_service: false,
        in_a_call: member.call().is_some(),
        in_room_call: false,
        status: member
            .status()
            .map(|status| super::extended_profile::join_status(&status.emoji, &status.text))
            .unwrap_or_default(),
        since_ms: membership_since(member),
    }
}

/// `None` when the event only changed the profile.
pub(super) fn membership_since(member: &RoomMember) -> Option<u64> {
    use matrix_sdk::deserialized_responses::SyncOrStrippedState;
    let SyncOrStrippedState::Sync(event) = &**member.event() else {
        return None;
    };
    let original = event.as_original()?;
    let before = original
        .unsigned
        .prev_content
        .as_ref()
        .map(|previous| &previous.membership);
    membership_changed(before, &original.content.membership)
        .then(|| u64::from(original.origin_server_ts.0))
}

fn membership_changed(before: Option<&MembershipState>, now: &MembershipState) -> bool {
    before != Some(now)
}

/// Strips direction marks and blank names. Stripped invite state often lacks the inviter's member
/// event, so the sender's localpart stands in.
pub(crate) async fn inviter_name(room: &Room) -> Option<String> {
    let details = room.invite_details().await.ok()?;
    let name = details
        .inviter
        .as_ref()
        .and_then(|inviter| super::shown_name(inviter.display_name()));
    Some(name.unwrap_or_else(|| details.inviter_id.localpart().to_owned()))
}

pub(crate) async fn inviter_id(room: &Room) -> Option<OwnedUserId> {
    // The inviter's member event may be missing, but the ID is always set.
    Some(room.invite_details().await.ok()?.inviter_id)
}

pub(crate) async fn kick(
    room: &Room,
    user_id: &OwnedUserId,
    reason: Option<&str>,
) -> Result<(), MembersError> {
    room.kick_user(user_id, reason).await?;
    Ok(())
}

pub(crate) async fn ban(
    room: &Room,
    user_id: &OwnedUserId,
    reason: Option<&str>,
) -> Result<(), MembersError> {
    room.ban_user(user_id, reason).await?;
    Ok(())
}

pub(crate) async fn unban(
    room: &Room,
    user_id: &OwnedUserId,
    reason: Option<&str>,
) -> Result<(), MembersError> {
    room.unban_user(user_id, reason).await?;
    Ok(())
}

// Applies `edit` to our own `m.room.member` event, keeping other fields. The SDK has no setter.
// The content comes from the homeserver (the store lags a recent write). On failure the store
// serves. With neither, the call refuses.
async fn edit_own_member(
    room: &Room,
    edit: impl FnOnce(&mut RoomMemberEventContent),
) -> Result<(), MembersError> {
    let me = room.own_user_id().to_owned();
    // The raw content keeps keys that the typed one doesn't know.
    let (raw, mut content) = match fetch_own_member_raw(room, &me).await {
        Ok(raw) => {
            let content = serde_json::from_value(serde_json::Value::Object(raw.clone()))
                .map_err(|_| MembersError::OwnMemberUnknown)?;
            (raw, content)
        }
        Err(error) => {
            let content: RoomMemberEventContent = room
                .get_state_event_static_for_key::<RoomMemberEventContent, _>(&me)
                .await?
                .and_then(|raw| raw.deserialize().ok())
                .and_then(|event| event.as_sync().and_then(|e| e.as_original()).cloned())
                .map(|event| event.content)
                .ok_or(error)?;
            (serde_json::Map::new(), content)
        }
    };
    edit(&mut content);
    let Ok(serde_json::Value::Object(edited)) = serde_json::to_value(&content) else {
        return Err(MembersError::OwnMemberUnknown);
    };
    room.send_state_event_raw(
        "m.room.member",
        me.as_str(),
        serde_json::Value::Object(with_member_fields(raw, edited)),
    )
    .await?;
    Ok(())
}

// A cleared display name or avatar is removed, while keys the type doesn't know stay.
fn with_member_fields(
    mut raw: serde_json::Map<String, serde_json::Value>,
    edited: serde_json::Map<String, serde_json::Value>,
) -> serde_json::Map<String, serde_json::Value> {
    for cleared in ["displayname", "avatar_url"] {
        if !edited.contains_key(cleared) {
            raw.remove(cleared);
        }
    }
    raw.extend(edited);
    raw
}

async fn fetch_own_member_raw(
    room: &Room,
    me: &UserId,
) -> Result<serde_json::Map<String, serde_json::Value>, MembersError> {
    let raw = fetch_own_member_text(room, me).await?;
    serde_json::from_str(&raw).map_err(|error| {
        tracing::warn!(%error, "user's own member event failed to parse");
        MembersError::OwnMemberUnknown
    })
}

pub(super) async fn fetch_own_member(
    room: &Room,
    me: &UserId,
) -> Result<RoomMemberEventContent, MembersError> {
    let raw = fetch_own_member_text(room, me).await?;
    serde_json::from_str(&raw).map_err(|error| {
        tracing::warn!(%error, "user's own member event failed to parse");
        MembersError::OwnMemberUnknown
    })
}

async fn fetch_own_member_text(room: &Room, me: &UserId) -> Result<String, MembersError> {
    use matrix_sdk::ruma::api::client::state::get_state_event_for_key;
    let request = get_state_event_for_key::v3::Request::new(
        room.room_id().to_owned(),
        StateEventType::RoomMember,
        me.to_string(),
    );
    let response = room.client().send(request).await.map_err(|error| {
        tracing::warn!(%error, "failed to read user's own member event");
        MembersError::OwnMemberUnknown
    })?;
    Ok(response.event_or_content.get().to_owned())
}

pub(crate) async fn set_room_nick(room: &Room, name: &str) -> Result<(), MembersError> {
    edit_own_member(room, |c| c.displayname = Some(name.to_owned())).await
}

/// Writes the account name back (no name shows the user ID). A failed read writes nothing.
pub(crate) async fn clear_room_nick(room: &Room) -> Result<(), MembersError> {
    let account = account_name(room).await?;
    edit_own_member(room, |c| c.displayname = account).await
}

pub(crate) async fn set_room_member_avatar(
    room: &Room,
    mxc: &OwnedMxcUri,
) -> Result<(), MembersError> {
    edit_own_member(room, |c| c.avatar_url = Some(mxc.clone())).await
}

pub(crate) async fn set_room_member_avatar_bytes(
    room: &Room,
    mime: &str,
    data: Vec<u8>,
) -> Result<(), MembersError> {
    let mime: mime::Mime = mime.parse().map_err(|_| MembersError::Mime)?;
    // Not `Account::upload_avatar`, which also sets the account avatar.
    let mxc = super::media::upload_media(&room.client(), &mime, data)
        .await?
        .content_uri;
    edit_own_member(room, |c| c.avatar_url = Some(mxc)).await
}

pub(crate) async fn clear_room_member_avatar(room: &Room) -> Result<(), MembersError> {
    let account = account_avatar(room).await?;
    edit_own_member(room, |c| c.avatar_url = account).await
}

/// Writes back the selected account name and avatar in one event.
pub(crate) async fn reset_room_profile(
    room: &Room,
    name: bool,
    reset_avatar: bool,
) -> Result<(), MembersError> {
    let account_name = if name {
        account_name(room).await?
    } else {
        None
    };
    let account_avatar = if reset_avatar {
        account_avatar(room).await?
    } else {
        None
    };
    edit_own_member(room, |c| {
        if name {
            c.displayname = account_name;
        }
        if reset_avatar {
            c.avatar_url = account_avatar;
        }
    })
    .await
}

async fn account_name(room: &Room) -> Result<Option<String>, MembersError> {
    Ok(super::account::account_name(&room.client()).await?)
}

async fn account_avatar(room: &Room) -> Result<Option<OwnedMxcUri>, MembersError> {
    Ok(super::account::account_avatar_url(&room.client()).await?)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct InvitePower {
    pub can: bool,
    pub needed: i64,
    pub mine: i64,
}

pub(crate) async fn invite_power(room: &Room) -> InvitePower {
    let power_levels = room.power_levels_or_default().await;
    let me = room.own_user_id();
    InvitePower {
        can: power_levels.user_can_invite(me),
        needed: power_levels.invite.into(),
        mine: super::power::flatten(power_levels.for_user(me)),
    }
}

pub(crate) async fn own_level(room: &Room) -> i64 {
    super::power::flatten(
        room.power_levels_or_default()
            .await
            .for_user(room.own_user_id()),
    )
}

#[derive(Debug, Clone)]
pub(crate) struct Capability {
    pub label: &'static str,
    pub can: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct RoomCapabilities {
    pub level: i64,
    pub role: super::power::Role,
    pub caps: Vec<Capability>,
}

/// `None` where the store has no power levels yet, which isn't level 0.
pub(crate) async fn my_capabilities(room: &Room) -> Option<RoomCapabilities> {
    let power_levels = room.power_levels().await.ok()?;
    let me = room.own_user_id();
    let level = super::power::flatten(power_levels.for_user(me));
    Some(RoomCapabilities {
        level,
        role: super::power::Role::of(&power_levels, level),
        caps: capabilities_for(&power_levels, me),
    })
}

fn capabilities_for(power_levels: &RoomPowerLevels, user: &UserId) -> Vec<Capability> {
    let msg = |ty: MessageLikeEventType| power_levels.user_can_send_message(user, ty);
    let state = |ty: StateEventType| power_levels.user_can_send_state(user, ty);
    let cap = |label, can| Capability { label, can };
    vec![
        cap(N_("Send messages"), msg(MessageLikeEventType::RoomMessage)),
        cap(N_("Send reactions"), msg(MessageLikeEventType::Reaction)),
        cap(N_("Invite people"), power_levels.user_can_invite(user)),
        cap(N_("Remove members"), power_levels.user_can_kick(user)),
        cap(N_("Ban members"), power_levels.user_can_ban(user)),
        cap(
            N_("Remove others' messages"),
            power_levels.user_can_redact_event_of_other(user),
        ),
        cap(
            N_("Remove your own messages"),
            power_levels.user_can_redact_own_event(user),
        ),
        cap(
            N_("Notify the whole room (@room)"),
            power_levels.user_can_trigger_room_notification(user),
        ),
        cap(N_("Change the room name"), state(StateEventType::RoomName)),
        cap(N_("Change the topic"), state(StateEventType::RoomTopic)),
        cap(
            N_("Change the room avatar"),
            state(StateEventType::RoomAvatar),
        ),
        cap(
            N_("Change the main address"),
            state(StateEventType::RoomCanonicalAlias),
        ),
        cap(
            N_("Change permissions"),
            state(StateEventType::RoomPowerLevels),
        ),
        cap(
            N_("Change who can join"),
            state(StateEventType::RoomJoinRules),
        ),
        cap(
            N_("Change history visibility"),
            state(StateEventType::RoomHistoryVisibility),
        ),
        cap(
            N_("Change encryption"),
            state(StateEventType::RoomEncryption),
        ),
        cap(
            N_("Change the server access list"),
            state(StateEventType::RoomServerAcl),
        ),
        cap(N_("Pin messages"), state(StateEventType::RoomPinnedEvents)),
        cap(N_("Upgrade the room"), state(StateEventType::RoomTombstone)),
    ]
}

/// Reads this device's store, where a user with no member event is absent.
pub(crate) async fn member_states(
    room: &Room,
    users: &[String],
) -> std::collections::HashMap<String, MembershipState> {
    let mut states = std::collections::HashMap::new();
    for user in users {
        let Ok(id) = UserId::parse(user) else {
            continue;
        };
        if let Ok(Some(member)) = room.get_member_no_sync(&id).await {
            states.insert(user.clone(), member.membership().clone());
        }
    }
    states
}

/// Rooms where the current user can invite and `user` isn't a member, as (ID, name) by name.
pub(crate) async fn invitable_rooms(
    client: &matrix_sdk::Client,
    user: &str,
) -> Vec<(String, String)> {
    use crate::domain::invite_state::{offers_invite, InviteState};
    let mut rooms = Vec::new();
    for room in client.joined_rooms() {
        let state = member_states(&room, &[user.to_owned()]).await;
        let direct = room.is_direct().await.unwrap_or(false);
        if !offers_invite(
            invite_power(&room).await.can,
            direct,
            room.is_space(),
            InviteState::of(state.get(user)),
        ) {
            continue;
        }
        let id = room.room_id().to_string();
        let name = crate::matrix::room_label(&room);
        rooms.push((id, name));
    }
    rooms.sort_by_cached_key(|(_, name)| name.to_lowercase());
    rooms
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod sdk_tests;
