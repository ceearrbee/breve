//! Removals that the SDK store hasn't applied yet. Account data and room state reach it only with
//! the next sync. A removal stays here until the store agrees, or for [`HOLD`] at most.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use matrix_sdk::ruma::{OwnedMxcUri, OwnedRoomId};

use super::personal::drop_sticker_use;
use super::{PackSource, VisiblePack};

const HOLD: Duration = Duration::from_secs(120);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PackKey {
    Personal,
    Room(OwnedRoomId, String),
}

#[derive(Clone, Debug)]
struct Removal {
    pack: PackKey,
    url: OwnedMxcUri,
    at: Instant,
}

static PENDING: Mutex<Vec<Removal>> = Mutex::new(Vec::new());

pub(super) fn note_removed(pack: PackKey, url: OwnedMxcUri) {
    if let Ok(mut pending) = PENDING.lock() {
        pending.push(Removal {
            pack,
            url,
            at: Instant::now(),
        });
    }
}

pub(super) fn note_added<'a>(pack: &PackKey, urls: impl IntoIterator<Item = &'a OwnedMxcUri>) {
    let urls: Vec<OwnedMxcUri> = urls.into_iter().cloned().collect();
    if let Ok(mut pending) = PENDING.lock() {
        end_removals(&mut pending, pack, &urls);
    }
}

fn end_removals(pending: &mut Vec<Removal>, pack: &PackKey, urls: &[OwnedMxcUri]) {
    pending.retain(|removal| removal.pack != *pack || !urls.contains(&removal.url));
}

pub(crate) fn clear() {
    if let Ok(mut pending) = PENDING.lock() {
        pending.clear();
    }
}

/// Drops from `packs` (the packs of `room`) each sticker whose removal the store hasn't applied.
pub(super) fn apply(packs: &mut [VisiblePack], room: &OwnedRoomId) {
    if let Ok(mut pending) = PENDING.lock() {
        apply_at(&mut pending, packs, room, Instant::now());
    }
}

fn key_of(source: &PackSource, room: &OwnedRoomId) -> PackKey {
    match source {
        PackSource::Personal => PackKey::Personal,
        PackSource::Room { state_key, .. } => PackKey::Room(room.clone(), state_key.clone()),
        PackSource::Elsewhere { room_id, state_key } => {
            PackKey::Room(room_id.clone(), state_key.clone())
        }
    }
}

fn apply_at(
    pending: &mut Vec<Removal>,
    packs: &mut [VisiblePack],
    room: &OwnedRoomId,
    now: Instant,
) {
    pending.retain(|removal| now.duration_since(removal.at) < HOLD);
    pending.retain(|removal| {
        let mut seen = false;
        let mut held = false;
        // A stable pack under the same key isn't the one Breve wrote.
        for pack in packs.iter_mut().filter(|pack| pack.ponies) {
            if key_of(&pack.source, room) != removal.pack {
                continue;
            }
            seen = true;
            held |= drop_sticker_use(&mut pack.images, &removal.url);
        }
        // A pack not read here says nothing about this removal.
        !seen || held
    });
}

#[cfg(test)]
mod tests;
