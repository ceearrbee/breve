//! Builds the overview of a space page: its children from local state and `/hierarchy`, plus what
//! the user can change there.

use std::collections::{HashMap, HashSet};

use matrix_sdk::ruma::OwnedServerName;
use matrix_sdk::Room;

use super::{can_manage_space, read_child_links, settle_children, suggested_children};

/// `/hierarchy` pages read at first and added at each Show More.
pub(crate) const HIERARCHY_PAGES: usize = 5;

/// Summary from `/hierarchy`. A child the user hasn't joined still shows name, avatar and topic.
#[derive(Clone, Debug)]
pub(crate) struct ChildSummary {
    pub name: String,
    pub topic: String,
    pub avatar_url: Option<matrix_sdk::ruma::OwnedMxcUri>,
    pub is_space: bool,
    pub members: u64,
    pub join_rule: crate::domain::directory::JoinRule,
    pub allowed_rooms: Vec<String>,
    /// Right after a join the child state isn't on this device yet, so this is the only source.
    pub suggested: bool,
    pub via: Vec<OwnedServerName>,
}

// Reads `/hierarchy` through the SDK's `SpaceRoomList`, also for rooms not joined (see
// `super::child_ids`). After an error it returns what the earlier pages held. It returns `Err` only
// if the first page failed.
async fn child_summaries(
    space: &Room,
    pages: usize,
) -> Result<(HashMap<String, ChildSummary>, bool), String> {
    use matrix_sdk::ruma::room::RoomType;
    use matrix_sdk_ui::spaces::room_list::SpaceRoomListPaginationState;

    let list =
        matrix_sdk_ui::spaces::SpaceRoomList::new(space.client(), space.room_id().to_owned()).await;
    let mut more = true;
    for page in 0..pages {
        if let Err(error) = list.paginate().await {
            tracing::warn!(%error, "failed to fetch space hierarchy");
            if page == 0 {
                return Err(error.to_string());
            }
            break;
        }
        if matches!(
            list.pagination_state(),
            SpaceRoomListPaginationState::Idle { end_reached: true }
        ) {
            more = false;
            break;
        }
    }
    let rooms = list
        .rooms()
        .await
        .into_iter()
        .map(|room| {
            (
                room.room_id.to_string(),
                ChildSummary {
                    name: crate::matrix::shown_name(room.name.as_deref()).unwrap_or_default(),
                    topic: crate::matrix::clean_topic(room.topic.as_deref().unwrap_or_default()),
                    avatar_url: room.avatar_url,
                    is_space: room.room_type == Some(RoomType::Space),
                    members: room.num_joined_members,
                    join_rule: room
                        .join_rule
                        .as_ref()
                        .map_or(crate::domain::directory::JoinRule::Unknown, |rule| {
                            crate::domain::directory::JoinRule::from_kind(rule.kind().as_str())
                        }),
                    allowed_rooms: allowed_rooms(room.join_rule.as_ref()),
                    suggested: room.suggested,
                    via: room.via,
                },
            )
        })
        .collect();
    Ok((rooms, more))
}

fn allowed_rooms(rule: Option<&matrix_sdk::ruma::room::JoinRuleSummary>) -> Vec<String> {
    use matrix_sdk::ruma::room::JoinRuleSummary;
    match rule {
        Some(JoinRuleSummary::Restricted(summary) | JoinRuleSummary::KnockRestricted(summary)) => {
            summary
                .allowed_room_ids
                .iter()
                .map(ToString::to_string)
                .collect()
        }
        _ => Vec::new(),
    }
}

pub(crate) struct SpaceOverview {
    pub ids: HashSet<String>,
    pub summaries: HashMap<String, ChildSummary>,
    pub can_manage: bool,
    pub can_invite: bool,
    pub suggested: HashSet<String>,
    pub orders: HashMap<String, String>,
    /// The homeserver holds more children than the pages read.
    pub more: bool,
}

/// A space joined a moment ago may hold no child state on this device yet. The homeserver's
/// list counts too. `Err` if neither gives a child: an empty page would be a guess.
/// `pages` bounds the `/hierarchy` walk so opening a space can't traverse a federation-sized
/// directory; Show More asks again with more.
pub(crate) async fn overview(space: &Room, pages: usize) -> Result<SpaceOverview, String> {
    let links = read_child_links(space).await;
    let orders = links
        .iter()
        .flatten()
        .filter_map(|(id, order)| Some((id.clone(), order.clone()?)))
        .collect();
    let local = links.map(|links| links.into_keys().collect());
    let listed = child_summaries(space, pages).await;
    let more = listed.as_ref().is_ok_and(|(_, more)| *more);
    let (ids, summaries) = settle_children(local, listed.map(|(rooms, _)| rooms))?;
    // The homeserver's flag wins where it gave a summary, and the local state serves the rest.
    let mut suggested: HashSet<String> = suggested_children(space)
        .await
        .into_iter()
        .filter(|id| !summaries.contains_key(id))
        .collect();
    suggested.extend(
        summaries
            .iter()
            .filter(|(_, summary)| summary.suggested)
            .map(|(id, _)| id.clone()),
    );
    Ok(SpaceOverview {
        ids,
        summaries,
        can_manage: can_manage_space(space).await,
        can_invite: crate::matrix::members::invite_power(space).await.can,
        suggested,
        orders,
        more,
    })
}
