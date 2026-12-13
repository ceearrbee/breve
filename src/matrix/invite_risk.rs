//! Facts behind an invite's warning (`domain::invite_risk`), from a local-store scan and then a
//! bounded homeserver query once the user opens it. Nothing here writes. Logs hold counts only.

use futures_util::StreamExt;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::{OwnedRoomId, OwnedUserId, UserId};
use matrix_sdk::{Client, Room, RoomMemberships};
use serde_json::Value;

use crate::domain::invite_risk::{self, Account, Ban, ListHit, NameFacts, Risk};
use crate::domain::membership_line::clean_reason;

const STORED_ROOMS_MAX: usize = 500;
const BANNED_MAX: usize = 2000;
const ASKED_ROOMS_MAX: usize = 20;
const ASKED_LISTS_MAX: usize = 10;
const AT_ONCE: usize = 4;

/// Room type of a ban list room (MSC3784).
const LIST_ROOM_TYPE: &str = "support.feline.policy.lists.msc.v1";

#[derive(Debug, Clone)]
pub(crate) struct Inviter {
    pub user_id: OwnedUserId,
    pub display_name: Option<String>,
    pub has_avatar_url: bool,
}

/// The member event can be absent. The user ID alone still serves bans and rules. `None` if the
/// invite isn't in the store.
pub(crate) async fn inviter_of(room: &Room) -> Option<Inviter> {
    let invite = room.invite_details().await.ok()?;
    let member = invite.inviter.as_ref();
    Some(Inviter {
        user_id: invite.inviter_id.clone(),
        display_name: member.and_then(|m| m.display_name().map(ToOwned::to_owned)),
        has_avatar_url: member.is_some_and(|m| m.avatar_url().is_some()),
    })
}

// Includes the port. A server rule matches the host or the whole name.
fn server_of(user: &UserId) -> &str {
    user.server_name().as_str()
}

/// Inviter-independent store facts (banned accounts, ban-list rules). One scan serves every invite.
#[derive(Debug, Clone, Default)]
pub(crate) struct Snapshot {
    banned: Vec<Account>,
    lists: Vec<(OwnedRoomId, String, Vec<Value>)>,
}

/// Scans joined rooms in the store with no request, and `lists` names the ban lists configured in
/// Moderation. It misses bans this device never saw: sliding sync loads no full member list.
pub(crate) async fn snapshot(client: &Client, lists: &[String]) -> Snapshot {
    let mut snapshot = Snapshot::default();
    let mut rooms = client.joined_rooms();
    rooms.truncate(STORED_ROOMS_MAX);
    let configured = configured_lists(client, lists);
    for room in &rooms {
        if snapshot.banned.len() < BANNED_MAX {
            snapshot.banned.extend(banned_accounts(room).await);
        }
        let events = stored_rules(room).await;
        if !events.is_empty()
            || is_list_room(room)
            || configured.iter().any(|id| id == room.room_id())
        {
            snapshot
                .lists
                .push((room.room_id().to_owned(), super::room_label(room), events));
        }
    }
    // A configured ban list past the scan bound is still read on open.
    for id in configured {
        if !snapshot.lists.iter().any(|(listed, _, _)| *listed == id) {
            let name = client
                .get_room(&id)
                .map_or_else(|| id.to_string(), |room| super::room_label(&room));
            snapshot.lists.push((id, name, Vec::new()));
        }
    }
    snapshot.banned.truncate(BANNED_MAX);
    tracing::debug!(
        banned = snapshot.banned.len(),
        lists = snapshot.lists.len(),
        "store scan for invites"
    );
    snapshot
}

impl Snapshot {
    pub(crate) fn list_naming(&self, user: &str) -> Option<String> {
        let parsed = matrix_sdk::ruma::UserId::parse(user).ok()?;
        let host = parsed.server_name().as_str();
        self.lists
            .iter()
            .find(|(_, name, events)| !hits_of(name, events, user, host).is_empty())
            .map(|(_, name, _)| name.clone())
    }

    /// Rules of each ban list that name `room_id`, one of its `aliases`, or one of their servers.
    pub(crate) fn room_hits(&self, room_id: &str, aliases: &[String]) -> Vec<ListHit> {
        self.lists
            .iter()
            .flat_map(|(_, name, events)| {
                super::policy::room_hits_in(events, room_id, aliases)
                    .into_iter()
                    .map(|(entity, kind, reason)| ListHit {
                        list: name.clone(),
                        entity,
                        kind,
                        reason,
                    })
            })
            .collect()
    }
}

/// Excludes the shared-room count, which costs a request. [`Stored::risk_with`] adds it where
/// available.
#[derive(Debug, Clone, Default)]
pub(crate) struct Stored {
    pub risk: Risk,
    pub lists: Vec<OwnedRoomId>,
    names: NameFacts,
}

impl Stored {
    pub(crate) fn risk_with(&self, shared_rooms: Option<usize>) -> Risk {
        let mut risk = self.risk.clone();
        risk.looks = invite_risk::looks(&NameFacts {
            shared_rooms,
            ..self.names.clone()
        });
        risk
    }
}

pub(crate) async fn stored_risk(client: &Client, inviter: &Inviter, snapshot: &Snapshot) -> Stored {
    let user = inviter.user_id.as_str();
    let host = server_of(&inviter.user_id);
    let mut stored = Stored::default();
    let mut rooms = client.joined_rooms();
    rooms.truncate(STORED_ROOMS_MAX);
    for room in &rooms {
        if let Some(ban) = stored_ban(room, &inviter.user_id).await {
            stored.risk.bans.push(ban);
        }
    }
    for (id, name, events) in &snapshot.lists {
        stored.risk.hits.extend(hits_of(name, events, user, host));
        stored.lists.push(id.clone());
    }
    stored.names = NameFacts {
        inviter: Account {
            user_id: user.to_owned(),
            display_name: inviter.display_name.clone(),
        },
        has_avatar_url: inviter.has_avatar_url,
        shared_rooms: None,
        banned: snapshot.banned.clone(),
    };
    stored.risk.looks = invite_risk::looks(&stored.names);
    tracing::debug!(
        bans = stored.risk.bans.len(),
        hits = stored.risk.hits.len(),
        looks = stored.risk.looks.len(),
        "stored risk of invite"
    );
    stored
}

async fn stored_ban(room: &Room, user: &UserId) -> Option<Ban> {
    let member = room.get_member_no_sync(user).await.ok()??;
    (*member.membership() == matrix_sdk::ruma::events::room::member::MembershipState::Ban).then(
        || Ban {
            room_id: room.room_id().to_string(),
            room: super::room_label(room),
            reason: clean_reason(member.event().reason()),
        },
    )
}

async fn banned_accounts(room: &Room) -> Vec<Account> {
    room.members_no_sync(RoomMemberships::BAN)
        .await
        .unwrap_or_default()
        .iter()
        .map(|member| Account {
            user_id: member.user_id().to_string(),
            display_name: member.display_name().map(ToOwned::to_owned),
        })
        .collect()
}

async fn stored_rules(room: &Room) -> Vec<Value> {
    let mut events = Vec::new();
    for kind in super::policy::USER_RULE_TYPES
        .iter()
        .chain(super::policy::SERVER_RULE_TYPES.iter())
        .chain(super::policy::ROOM_RULE_TYPES.iter())
    {
        let Ok(raws) = room.get_state_events(StateEventType::from(*kind)).await else {
            continue;
        };
        for raw in raws {
            let json = match &raw {
                matrix_sdk::deserialized_responses::RawAnySyncOrStrippedState::Sync(raw) => {
                    raw.json().get()
                }
                matrix_sdk::deserialized_responses::RawAnySyncOrStrippedState::Stripped(raw) => {
                    raw.json().get()
                }
            };
            if let Ok(value) = serde_json::from_str(json) {
                events.push(value);
            }
        }
    }
    events
}

fn hits_of(list: &str, events: &[Value], user: &str, host: &str) -> Vec<ListHit> {
    super::policy::hits_in(events, user, host)
        .into_iter()
        .map(|(entity, kind, reason)| ListHit {
            list: list.to_owned(),
            entity,
            kind,
            reason,
        })
        .collect()
}

fn is_list_room(room: &Room) -> bool {
    room.room_type()
        .is_some_and(|kind| kind.to_string() == LIST_ROOM_TYPE)
}

// Resolves room IDs or aliases against joined rooms and drops unknown names.
fn configured_lists(client: &Client, texts: &[String]) -> Vec<OwnedRoomId> {
    let joined = client.joined_rooms();
    texts
        .iter()
        .map(|text| text.trim())
        .filter_map(|text| {
            joined.iter().find(|room| {
                room.room_id().as_str() == text
                    || room
                        .canonical_alias()
                        .is_some_and(|alias| alias.as_str() == text)
                    || room
                        .alt_aliases()
                        .iter()
                        .any(|alias| alias.as_str() == text)
            })
        })
        .map(|room| room.room_id().to_owned())
        .collect()
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Asked {
    pub risk: Risk,
    pub unanswered: usize,
}

/// Reads the inviter's member event in up to [`ASKED_ROOMS_MAX`] joined rooms (ones where the user
/// can ban first) and the state of up to [`ASKED_LISTS_MAX`] ban lists.
pub(crate) async fn asked_risk(client: &Client, inviter: &Inviter, stored: &Stored) -> Asked {
    let mut asked = Asked {
        risk: stored.risk.clone(),
        unanswered: 0,
    };
    let known: Vec<String> = stored
        .risk
        .bans
        .iter()
        .map(|ban| ban.room_id.clone())
        .collect();
    let rooms = rooms_to_ask(client, &known).await;
    let answers: Vec<Result<Option<Ban>, ()>> = futures_util::stream::iter(rooms)
        .map(|room| {
            let user = inviter.user_id.clone();
            async move { asked_ban(&room, &user).await }
        })
        .buffer_unordered(AT_ONCE)
        .collect()
        .await;
    for answer in answers {
        match answer {
            Ok(Some(ban)) => asked.risk.bans.push(ban),
            Ok(None) => {}
            Err(()) => asked.unanswered += 1,
        }
    }
    let user = inviter.user_id.as_str();
    let host = server_of(&inviter.user_id);
    let lists: Vec<Room> = stored
        .lists
        .iter()
        .filter_map(|id| client.get_room(id))
        .take(ASKED_LISTS_MAX)
        .collect();
    let read: Vec<Result<Vec<ListHit>, ()>> = futures_util::stream::iter(lists)
        .map(|list| async move {
            let events: Vec<Value> = super::state_fetch::room_state_of(
                &list,
                &[
                    super::policy::USER_RULE_TYPES.as_slice(),
                    super::policy::SERVER_RULE_TYPES.as_slice(),
                ]
                .concat(),
            )
            .await
            .map_err(|_| ())?
            .iter()
            .filter_map(|raw| serde_json::from_str(raw.json().get()).ok())
            .collect();
            Ok(hits_of(&super::room_label(&list), &events, user, host))
        })
        .buffer_unordered(AT_ONCE)
        .collect()
        .await;
    for hits in read {
        match hits {
            Ok(hits) => {
                for hit in hits {
                    if !asked.risk.hits.contains(&hit) {
                        asked.risk.hits.push(hit);
                    }
                }
            }
            Err(()) => asked.unanswered += 1,
        }
    }
    tracing::debug!(
        bans = asked.risk.bans.len(),
        hits = asked.risk.hits.len(),
        unanswered = asked.unanswered,
        "asked risk of invite"
    );
    asked
}

// Skips rooms the store answered, and ones where the user can ban come first, capped at
// `ASKED_ROOMS_MAX`.
async fn rooms_to_ask(client: &Client, known: &[String]) -> Vec<Room> {
    let mut moderated = Vec::new();
    let mut others = Vec::new();
    for room in client.joined_rooms() {
        if known.iter().any(|id| id == room.room_id().as_str()) {
            continue;
        }
        let own = room.own_user_id().to_owned();
        let can_ban = room
            .get_member_no_sync(&own)
            .await
            .ok()
            .flatten()
            .is_some_and(|member| member.can_ban());
        if can_ban {
            moderated.push(room);
        } else {
            others.push(room);
        }
    }
    moderated.extend(others);
    moderated.truncate(ASKED_ROOMS_MAX);
    moderated
}

// `Ok(None)` for no ban or no member event, and `Err` if the homeserver didn't answer.
async fn asked_ban(room: &Room, user: &UserId) -> Result<Option<Ban>, ()> {
    let content = super::state_fetch::raw_key(room, StateEventType::RoomMember, user.as_str())
        .await
        .map_err(|_| ())?;
    Ok(ban_of(content.as_ref()).map(|found| Ban {
        room_id: room.room_id().to_string(),
        room: super::room_label(room),
        reason: found.reason,
    }))
}

#[derive(Debug, PartialEq, Eq)]
struct BanFound {
    reason: Option<String>,
}

fn ban_of(content: Option<&serde_json::Map<String, Value>>) -> Option<BanFound> {
    let content = content?;
    (content.get("membership").and_then(Value::as_str) == Some("ban")).then(|| BanFound {
        reason: clean_reason(content.get("reason").and_then(Value::as_str)),
    })
}

#[cfg(test)]
mod tests;
