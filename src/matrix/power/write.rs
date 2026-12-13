//! The single write path for power levels. [`prepare`] names the risks to confirm, then [`commit`]
//! re-reads, re-checks and sends.

use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevels;
use matrix_sdk::ruma::UserId;
use matrix_sdk::Room;
use serde_json::{Map, Value};

use super::fetch::{fetch, Held};
use super::guard::{assess, loses_control, Facts, Others, Risk};
use super::{control, patch, resolve, Change, PowerError, Resolved};

#[derive(Debug, Clone)]
pub(crate) struct Prepared {
    pub risks: Vec<Risk>,
}

/// The store lags the homeserver, so pages show these levels instead of the store's.
#[derive(Debug, Clone)]
pub(crate) struct Committed {
    pub after: RoomPowerLevels,
    pub resolved: Resolved,
}

struct Fresh {
    risks: Vec<Risk>,
    resolved: Resolved,
    content: Map<String, Value>,
    after: RoomPowerLevels,
}

pub(crate) async fn prepare(
    room: &Room,
    change: &Change,
    bot: Option<&UserId>,
) -> Result<Prepared, PowerError> {
    let held = fetch(room).await?;
    let fresh = assess_fresh(room, &held, change, bot).await?;
    Ok(Prepared { risks: fresh.risks })
}

/// A risk that is new since `confirmed` stops the change for another confirmation.
pub(crate) async fn commit(
    room: &Room,
    change: &Change,
    confirmed: &[Risk],
    bot: Option<&UserId>,
) -> Result<Committed, PowerError> {
    let held = fetch(room).await?;
    let fresh = assess_fresh(room, &held, change, bot).await?;
    if fresh.risks.iter().any(|risk| !confirmed.contains(risk)) {
        return Err(PowerError::NewRisks(fresh.risks));
    }
    room.send_state_event_raw("m.room.power_levels", "", Value::Object(fresh.content))
        .await?;
    Ok(Committed {
        after: fresh.after,
        resolved: fresh.resolved,
    })
}

async fn assess_fresh(
    room: &Room,
    held: &Held,
    change: &Change,
    bot: Option<&UserId>,
) -> Result<Fresh, PowerError> {
    let before = held.levels(&held.content)?;
    let resolved = resolve(change, &before);
    super::guard::resolved_in_range(&resolved).map_err(PowerError::Refused)?;
    let mut content = held.content.clone();
    patch::apply(&mut content, &resolved, held.privileged_creators());
    let after = held.levels(&content)?;
    let own = room.own_user_id();
    let others = if loses_control(&before, &after, own) {
        control::others_in_control(room, &after, held.privileged_creators(), own).await
    } else {
        Others::Keep
    };
    let facts = Facts {
        before: &before,
        content: &held.content,
        after: &after,
        own,
        size_before: patch::size(&held.content),
        size_after: patch::size(&content),
        others,
        bot,
    };
    let risks = assess(&facts, &resolved).map_err(PowerError::Refused)?;
    Ok(Fresh {
        risks,
        resolved,
        content,
        after,
    })
}
