//! Reads each room's members, bans, join rule, encryption and version for a space's Manage tab.
//! Four rooms load at a time, and a large room fetches all its members.

use std::collections::{BTreeMap, HashSet};

use futures_util::StreamExt;
use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::{Room, RoomMemberships};

use crate::domain::space_manage::{BanFact, Mark, RoomFacts};

const AT_ONCE: usize = 4;

/// Joined rooms that are neither spaces nor direct messages, plus the count of rooms the user
/// isn't in. Any space admin can list a direct message, and Ban in All Rooms must not reach it.
pub(crate) fn joined_rooms(
    client: &matrix_sdk::Client,
    ids: &HashSet<String>,
) -> (Vec<Room>, usize) {
    let mut joined = Vec::new();
    let mut not_in = 0usize;
    for id in ids {
        let room = crate::matrix::room_by_id(client, id)
            .filter(|room| room.state() == matrix_sdk::RoomState::Joined);
        match room {
            Some(room) if !room.is_space() && room.direct_targets_length() == 0 => {
                joined.push(room);
            }
            Some(_) => {}
            None => not_in += 1,
        }
    }
    (joined, not_in)
}

/// `full` fetches each member list from the homeserver, and otherwise the lists on this device are
/// used.
pub(crate) async fn manage_facts(rooms: Vec<Room>, full: bool) -> Vec<RoomFacts> {
    let mut facts: Vec<RoomFacts> = futures_util::stream::iter(rooms)
        .map(|room| async move { room_facts(&room, full).await })
        .buffer_unordered(AT_ONCE)
        .collect()
        .await;
    facts.sort_by_cached_key(|room| crate::support::casefold::key(&room.name));
    facts
}

/// Reads power levels from this device, no request.
pub(crate) async fn can_ban_in_any(rooms: &[Room]) -> bool {
    for room in rooms {
        if room
            .power_levels_or_default()
            .await
            .user_can_ban(room.own_user_id())
        {
            return true;
        }
    }
    false
}

async fn room_facts(room: &Room, full: bool) -> RoomFacts {
    let power = room.power_levels_or_default().await;
    let own = room.own_user_id().to_owned();
    let wanted = RoomMemberships::JOIN | RoomMemberships::INVITE | RoomMemberships::BAN;
    let members = if full {
        room.members(wanted).await
    } else {
        room.members_no_sync(wanted).await
    };
    let (members, members_read) = match members {
        Ok(members) => (members, true),
        Err(error) => {
            tracing::warn!(%error, "failed to load members of room in space");
            (Vec::new(), false)
        }
    };
    let own_level = super::super::power::flatten(power.for_user(&own));
    let mut marks = BTreeMap::new();
    let mut bans = Vec::new();
    let mut outranks = std::collections::BTreeSet::new();
    for member in &members {
        let user = member.user_id().to_string();
        let name = member
            .display_name()
            .filter(|name| !name.trim().is_empty())
            .map_or_else(
                || crate::domain::matrix_uri::localpart(&user).to_owned(),
                ToOwned::to_owned,
            );
        let level = super::super::power::flatten(member.power_level());
        // The user's own account is here too, but nobody can ban themselves.
        if level >= own_level {
            outranks.insert(user.clone());
        }
        let mark = match member.membership() {
            MembershipState::Ban => {
                let event = member.event();
                bans.push(BanFact {
                    user: user.clone(),
                    by: event.sender().to_string(),
                    reason: event.reason().map(ToOwned::to_owned),
                    ts_ms: event.timestamp().map(u64::from),
                });
                Mark::Banned
            }
            MembershipState::Invite => Mark::Invited,
            _ if super::super::power::mute::is_muted(&power, level) => Mark::Muted,
            _ if level > i64::from(power.users_default) => Mark::Power,
            _ => Mark::Member,
        };
        marks.insert(user, (name, mark));
    }
    RoomFacts {
        id: room.room_id().to_string(),
        name: crate::matrix::room_label(room),
        member_total: room.joined_members_count(),
        join: room
            .join_rule()
            .map_or(crate::domain::directory::JoinRule::Unknown, |rule| {
                crate::domain::directory::JoinRule::from_kind(rule.kind().as_str())
            }),
        encrypted: crate::matrix::encryption_of(room).await,
        version: room.version().map(|version| version.to_string()),
        can_ban: power.user_can_ban(&own),
        members_read,
        outranks,
        marks,
        bans,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct BanOutcome {
    pub refused: Vec<String>,
    pub undeleted: usize,
}

/// Bans one room at a time through `matrix::moderation`, the one path of all moderation actions.
pub(crate) async fn ban_in_rooms(
    client: &matrix_sdk::Client,
    user: &str,
    rooms: &[String],
    reason: Option<String>,
    redact: bool,
) -> BanOutcome {
    let Ok(user) = matrix_sdk::ruma::OwnedUserId::try_from(user) else {
        return BanOutcome {
            refused: rooms.to_vec(),
            undeleted: 0,
        };
    };
    let session = crate::matrix::current_session_generation();
    let mut outcome = BanOutcome::default();
    let go_on = std::sync::atomic::AtomicBool::new(false);
    for id in rooms {
        let room =
            crate::matrix::room_by_id(client, id).filter(|_| crate::matrix::session_is(session));
        let Some(room) = room else {
            outcome.refused.push(id.clone());
            continue;
        };
        let request = crate::matrix::moderation::Request {
            action: crate::matrix::moderation::Action::Ban,
            user_id: user.clone(),
            reason: reason.clone(),
            redact,
        };
        let pacing = crate::matrix::bulk::PACING;
        match crate::matrix::moderation::apply_paced(&room, &request, pacing, &go_on).await {
            Ok(report) => outcome.undeleted += report.failed,
            Err(error) => {
                tracing::warn!(%error, "ban from Ban in All Rooms refused");
                outcome.refused.push(id.clone());
            }
        }
    }
    outcome
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::room_id;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;

    #[matrix_sdk_test::async_test]
    async fn test_failed_member_list_not_read() {
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id!("!r:localhost")).await;
        server.mock_get_members().error500().mount().await;
        let facts = super::room_facts(&room, true).await;
        assert!(!facts.members_read);
        assert!(facts.marks.is_empty());
    }

    #[matrix_sdk_test::async_test]
    async fn test_ban_refuses_bad_ids() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let rooms = vec!["not a room id".to_owned(), "!unknown:localhost".to_owned()];
        let outcome = super::ban_in_rooms(&client, "@bob:localhost", &rooms, None, false).await;
        assert_eq!(outcome.refused, rooms);
        assert_eq!(outcome.undeleted, 0);
    }

    #[matrix_sdk_test::async_test]
    async fn test_rate_limited_ban_retries() {
        use wiremock::{matchers, Mock, ResponseTemplate};
        let server = MatrixMockServer::new().await;
        let client = server
            .client_builder()
            .on_builder(|builder| {
                builder.request_config(matrix_sdk::config::RequestConfig::new().retry_limit(1))
            })
            .build()
            .await;
        crate::matrix::set_session_active(true);
        server
            .sync_joined_room(&client, room_id!("!r:localhost"))
            .await;
        let ban = || Mock::given(matchers::method("POST")).and(matchers::path_regex("/ban$"));
        ban()
            .respond_with(ResponseTemplate::new(429).set_body_json(serde_json::json!({
                "errcode": "M_LIMIT_EXCEEDED", "error": "Slow down", "retry_after_ms": 1
            })))
            .up_to_n_times(1)
            .mount(server.server())
            .await;
        ban()
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(1)
            .mount(server.server())
            .await;
        let rooms = ["!r:localhost".to_owned()];
        let outcome = super::ban_in_rooms(&client, "@bob:localhost", &rooms, None, false).await;
        assert!(outcome.refused.is_empty(), "{:?}", outcome.refused);
    }

    #[matrix_sdk_test::async_test]
    async fn test_own_account_cannot_be_banned() {
        use matrix_sdk::ruma::events::room::member::{MembershipState, RoomMemberEventContent};
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room = server
            .sync_joined_room(&client, room_id!("!r:localhost"))
            .await;
        let own = client.user_id().expect("signed in").to_owned();
        let joined = matrix_sdk_test::event_factory::EventFactory::new()
            .room(room_id!("!r:localhost"))
            .event(RoomMemberEventContent::new(MembershipState::Join))
            .sender(&own)
            .state_key(own.as_str())
            .into_raw();
        server.mock_get_members().ok(vec![joined]).mount().await;
        let facts = super::room_facts(&room, true).await;
        assert!(facts.outranks.contains(own.as_str()));
    }

    #[matrix_sdk_test::async_test]
    async fn test_page_load_fetches_no_members() {
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id!("!r:localhost")).await;
        server
            .mock_get_members()
            .ok(Vec::new())
            .never()
            .mount()
            .await;
        let facts = super::room_facts(&room, false).await;
        assert!(facts.members_read);
    }
}
