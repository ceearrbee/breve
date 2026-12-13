//! Facts for the pre-join sheet. These are the room summary (MSC3266, stable in Matrix 1.15), room
//! state, bridges, ban list hits, the top power users with shared rooms and the holding spaces.

use matrix_sdk::ruma::{OwnedRoomId, OwnedRoomOrAliasId, OwnedServerName};
use matrix_sdk::Client;

use crate::domain::join_sheet::SheetFacts;
use crate::matrix::room_preview::Preview;

const SHARED_ROOMS_MAX: usize = 300;
// Users shown under "Who runs it".
const RUNNERS_MAX: usize = 3;

#[derive(Debug, Clone, Default)]
pub(crate) struct SheetLoad {
    pub summary: Option<crate::matrix::RoomSummary>,
    pub facts: SheetFacts,
    /// Users at the top power level, each with the count of rooms shared with them.
    pub runners: Vec<(String, usize)>,
    pub spaces: Vec<String>,
}

pub(crate) async fn sheet_load(
    client: &Client,
    target: OwnedRoomOrAliasId,
    via: Vec<OwnedServerName>,
    lists: Vec<String>,
) -> SheetLoad {
    let summary = match crate::matrix::room_summary(client, &target, via).await {
        crate::matrix::SummaryResult::Summary(summary) => Some(*summary),
        _ => None,
    };
    let mut room_id: Option<OwnedRoomId> = summary
        .as_ref()
        .and_then(|summary| OwnedRoomId::try_from(summary.room_id.as_str()).ok())
        .or_else(|| OwnedRoomId::try_from(target.as_str()).ok());
    // No summary for an alias, but the ban lists still need the room ID.
    if room_id.is_none() {
        if let Ok(alias) = matrix_sdk::ruma::OwnedRoomAliasId::try_from(target.as_str()) {
            room_id = client
                .resolve_room_alias(&alias)
                .await
                .ok()
                .map(|answer| answer.room_id);
        }
    }
    let mut load = SheetLoad {
        facts: SheetFacts {
            encrypted: summary.as_ref().map(|summary| summary.encrypted),
            world_readable: summary
                .as_ref()
                .is_some_and(|summary| summary.world_readable),
            ..SheetFacts::default()
        },
        summary,
        ..SheetLoad::default()
    };
    let Some(room_id) = room_id else {
        return load;
    };
    if let Preview::Read(state) =
        crate::matrix::room_preview::room_state(client, room_id.clone()).await
    {
        load.facts.history = state.history.clone();
        if load.facts.encrypted.is_none() {
            load.facts.encrypted = Some(state.encrypted);
        }
        load.facts.retention_days = state
            .retention
            .and_then(|retention| retention.max_lifetime_ms)
            .map(|ms| ms / 86_400_000);
        load.runners = runners(client, &state.power_users).await;
    }
    if let Preview::Read(bridges) =
        crate::matrix::room_preview::bridges(client, room_id.clone()).await
    {
        load.facts.bridges = bridges;
    }
    let aliases: Vec<String> = load
        .summary
        .as_ref()
        .and_then(|summary| summary.canonical_alias.clone())
        .into_iter()
        .collect();
    let snapshot = crate::matrix::invite_risk::snapshot(client, &lists).await;
    load.facts.flagged = snapshot
        .room_hits(room_id.as_str(), &aliases)
        .into_iter()
        .next()
        .map(|hit| (hit.list, hit.reason));
    load.spaces = holding_spaces(client, room_id.as_str()).await;
    load
}

async fn runners(client: &Client, power_users: &[(String, i64)]) -> Vec<(String, usize)> {
    let Some(top) = power_users.iter().map(|(_, level)| *level).max() else {
        return Vec::new();
    };
    let mut rooms = client.joined_rooms();
    rooms.truncate(SHARED_ROOMS_MAX);
    let mut out = Vec::new();
    for (user, _) in power_users
        .iter()
        .filter(|(_, level)| *level == top)
        .take(RUNNERS_MAX)
    {
        let Ok(user_id) = matrix_sdk::ruma::OwnedUserId::try_from(user.as_str()) else {
            continue;
        };
        let mut shared = 0usize;
        for room in &rooms {
            if matches!(room.get_member_no_sync(&user_id).await, Ok(Some(member))
                if *member.membership() == matrix_sdk::ruma::events::room::member::MembershipState::Join)
            {
                shared += 1;
            }
        }
        out.push((user.clone(), shared));
    }
    out
}

async fn holding_spaces(client: &Client, room_id: &str) -> Vec<String> {
    let mut out = Vec::new();
    for space in client.joined_rooms() {
        if space.is_space() && super::space_child_ids(&space).await.contains(room_id) {
            out.push(super::room_label(&space));
        }
    }
    out
}
