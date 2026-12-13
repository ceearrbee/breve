//! The Homeservers and Bridges section shows the creating server (MSC4291), alias owner and aliases
//! (MSC2432), join servers, room version, any bridge (MSC2346) and policy server (MSC4284).

use adw::prelude::*;

use super::{fact_row, section, Data, PeekState};
use crate::domain::directory::facts::{lives, LivesFacts};
use crate::matrix::room_preview::Preview;

// Most bridges the line names.
const BRIDGES_SHOWN: usize = 5;

pub(super) fn render_lives(slot: &gtk::Box, data: &Data) {
    let content = section(slot, &gettextrs::gettext("Homeservers and Bridges"));
    let state = data.read_state();
    let mut bridges = data.bridges.clone().unwrap_or_default();
    if let PeekState::Shown(Preview::Read(peek)) = &data.peek {
        for name in &peek.bridges {
            if !bridges.contains(name) {
                bridges.push(name.clone());
            }
        }
    }
    bridges.truncate(BRIDGES_SHOWN);
    let facts = LivesFacts {
        room_id: data.room.room_id.to_string(),
        creator: state.and_then(|state| state.creator.clone()),
        alias: data
            .room
            .alias
            .as_ref()
            .map(ToString::to_string)
            .or_else(|| state.and_then(|state| state.alias.clone())),
        alt_aliases: state
            .map(|state| state.alt_aliases.clone())
            .unwrap_or_default(),
        listed_by: data.listed_by.clone(),
        join_via: data.via.iter().map(ToString::to_string).collect(),
        room_version: data
            .summary()
            .and_then(|summary| summary.room_version.clone())
            .or_else(|| state.and_then(|state| state.room_version.clone())),
        bridges,
        policy_server: state.is_some_and(|state| state.policy_server),
    };
    for fact in lives(&facts) {
        content.append(&fact_row(&fact.title, &fact.value));
    }
    content.append(&super::note(&gettextrs::gettext(
        "Room history is replicated across participating servers.",
    )));
}
