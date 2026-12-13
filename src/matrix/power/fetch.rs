//! Reads the room's power levels from the homeserver just before a change. State has no
//! compare-and-swap, so writing from the local store could undo another user's newer change.

use matrix_sdk::ruma::events::room::power_levels::{
    RoomPowerLevels, RoomPowerLevelsEventContent, RoomPowerLevelsSource,
};
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::room_version_rules::AuthorizationRules;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::Room;
use serde_json::{Map, Value};

use super::PowerError;
use crate::matrix::state_fetch::raw_key;

pub(super) struct Held {
    pub content: Map<String, Value>,
    pub rules: AuthorizationRules,
    pub creators: Vec<OwnedUserId>,
}

impl Held {
    pub(super) fn levels(
        &self,
        content: &Map<String, Value>,
    ) -> Result<RoomPowerLevels, PowerError> {
        let typed: RoomPowerLevelsEventContent =
            serde_json::from_value(Value::Object(content.clone()))?;
        Ok(RoomPowerLevels::new(
            RoomPowerLevelsSource::Original(typed),
            &self.rules,
            self.creators.clone(),
        ))
    }

    /// Creators from room version 12 on. Earlier rooms put the creator's level in the map instead.
    pub(super) fn privileged_creators(&self) -> &[OwnedUserId] {
        if self.rules.explicitly_privilege_room_creators {
            &self.creators
        } else {
            &[]
        }
    }
}

/// With no power levels event, starts from the spec defaults, which keep the creator at full power.
pub(super) async fn fetch(room: &Room) -> Result<Held, PowerError> {
    let rules = room
        .clone_info()
        .room_version_rules_or_default()
        .authorization;
    let creators = room.creators().unwrap_or_default();
    let content = match raw_key(room, StateEventType::RoomPowerLevels, "").await? {
        Some(content) => content,
        None => default_content(room).await?,
    };
    Ok(Held {
        content,
        rules,
        creators,
    })
}

async fn default_content(room: &Room) -> Result<Map<String, Value>, PowerError> {
    let content = RoomPowerLevelsEventContent::try_from(room.power_levels_or_default().await)?;
    match serde_json::to_value(content)? {
        Value::Object(map) => Ok(map),
        _ => Ok(Map::new()),
    }
}
