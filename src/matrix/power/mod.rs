//! The single path that changes power levels, plus the checks before a change. [`prepare`] and
//! [`commit`] each read the event from the homeserver.

pub(crate) mod bot;
mod control;
mod fetch;
pub(crate) mod guard;
pub(crate) mod mute;
mod patch;
mod role;
pub(crate) mod view;
mod write;

use matrix_sdk::ruma::events::room::power_levels::{
    PowerLevelsError, RoomPowerLevels, UserPowerLevel,
};
use matrix_sdk::ruma::{OwnedUserId, UserId};

pub(crate) use guard::{Refusal, Risk};
pub(crate) use role::{Role, ADMIN, MODERATOR};
pub(crate) use write::{commit, prepare, Committed};

#[derive(Debug, thiserror::Error)]
pub(crate) enum PowerError {
    #[error(transparent)]
    Http(#[from] matrix_sdk::HttpError),
    #[error(transparent)]
    Sdk(#[from] matrix_sdk::Error),
    #[error("couldn't read the room's power levels: {0}")]
    Json(#[from] serde_json::Error),
    #[error("couldn't convert the room's power levels: {0}")]
    Levels(#[from] PowerLevelsError),
    #[error("Breve refuses the change: {0:?}")]
    Refused(Refusal),
    #[error("the power levels changed after the user confirmed")]
    NewRisks(Vec<Risk>),
}

from_panicked!(PowerError, |panicked| Self::Sdk(panicked.into()));

impl From<crate::matrix::state_fetch::RawReadError> for PowerError {
    fn from(error: crate::matrix::state_fetch::RawReadError) -> Self {
        match error {
            crate::matrix::state_fetch::RawReadError::Http(error) => Self::Http(error),
            crate::matrix::state_fetch::RawReadError::Parse(error) => Self::Json(error),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Rule {
    UsersDefault,
    EventsDefault,
    StateDefault,
    Invite,
    Kick,
    Ban,
    Redact,
    Event(String),
    RoomNotification,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UserLevel {
    Exact(i64),
    /// The room default. The user leaves the map.
    Default,
    Mute,
    Unmute,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Change {
    Person {
        user_id: OwnedUserId,
        to: UserLevel,
    },
    /// One write for everyone. A refusal for one person stops it for all.
    People {
        user_ids: Vec<OwnedUserId>,
        to: UserLevel,
    },
    Rules(Vec<(Rule, i64)>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Resolved {
    Person { user_id: OwnedUserId, level: i64 },
    People(Vec<(OwnedUserId, i64)>),
    Rules(Vec<(Rule, i64)>),
}

/// Creators of room version 12 or later are [`i64::MAX`] and sort above every level.
pub(crate) fn flatten(level: UserPowerLevel) -> i64 {
    match level {
        UserPowerLevel::Int(value) => value.into(),
        UserPowerLevel::Infinite => i64::MAX,
        // `UserPowerLevel` is `#[non_exhaustive]`, so an unknown level reads as 0.
        _ => 0,
    }
}

pub(crate) fn resolve(change: &Change, levels: &RoomPowerLevels) -> Resolved {
    match change {
        Change::Rules(rules) => Resolved::Rules(rules.clone()),
        Change::Person { user_id, to } => Resolved::Person {
            user_id: user_id.clone(),
            level: level_for(levels, user_id, *to),
        },
        Change::People { user_ids, to } => Resolved::People(
            user_ids
                .iter()
                .map(|user_id| (user_id.clone(), level_for(levels, user_id, *to)))
                .collect(),
        ),
    }
}

fn level_for(levels: &RoomPowerLevels, user_id: &UserId, to: UserLevel) -> i64 {
    let current = flatten(levels.for_user(user_id));
    match to {
        UserLevel::Exact(level) => level,
        UserLevel::Default => levels.users_default.into(),
        // Only a muted user returns to the default. Unmuting a moderator keeps their level.
        UserLevel::Unmute if mute::is_muted(levels, current) => levels.users_default.into(),
        UserLevel::Unmute => current,
        UserLevel::Mute => mute::mute_level(levels, current),
    }
}

#[cfg(test)]
mod io_tests;
#[cfg(test)]
mod tests;
