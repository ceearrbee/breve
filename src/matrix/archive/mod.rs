//! Messages this device holds, read from the SDK event cache with no request. Works offline.
//! The SDK trims the cache, so this isn't the full history. Back-pagination extends it online.

use std::collections::hash_map::Entry as Slot;
use std::collections::HashMap;

use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::ruma::events::room::message::{MessageType, Relation};
use matrix_sdk::ruma::events::{
    AnySyncMessageLikeEvent, AnySyncTimelineEvent, SyncMessageLikeEvent,
};
use matrix_sdk::Room;

mod room_events;

pub(crate) use room_events::{read as read_room_events, room_events_of, RoomEventEntry};

use crate::domain::deletion::{self, Deleted, Redaction};
use crate::domain::message_kind::{self, Kind};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum BodyState {
    #[default]
    Readable,
    /// Still encrypted, and the key never arrived on this device.
    Unreadable,
    Deleted,
    /// Deleted while still `m.room.encrypted`. Its type is unknown. A copy decrypted before
    /// the deletion is [`Self::Deleted`].
    DeletedEncrypted,
}

impl BodyState {
    pub(crate) fn is_deleted(self) -> bool {
        matches!(self, Self::Deleted | Self::DeletedEncrypted)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ArchiveEntry {
    /// An edit row carries the ID of the message it edits, which lets a jump find it.
    pub event_id: String,
    /// User ID. The widget resolves the name through the timeline's name cache.
    pub sender: String,
    pub body: String,
    /// The message's time, or the edit's own when the message isn't in the batch.
    pub timestamp_ms: u64,
    pub edited_ms: Option<u64>,
    pub body_state: BodyState,
    /// Who deleted the event and when; `None` if not deleted or the homeserver named no redaction.
    pub redaction: Option<Redaction>,
    /// The message a deleted edit replaced, where the event still names it. See
    /// [`Deleted::edit_of`].
    pub edit_of: Option<String>,
    /// Deleted events this row stands for; 1 unless [`group_deleted`] built the row from a group.
    pub group_size: usize,
    /// An `m.emote` (`/me`), shown as "* name action".
    pub action: bool,
    /// Root of the thread, for a reply in a thread. The room timeline doesn't hold those.
    pub thread_root: Option<String>,
    pub lone_edit: bool,
    pub kind: Kind,
}

/// Reads the store only and returns entries oldest first.
pub(crate) async fn read(room: &Room) -> Vec<ArchiveEntry> {
    entries_of(cached_events(room).await.iter().map(TimelineEvent::raw))
}

pub(super) async fn read_redactable(room: &Room, sender: &str) -> Vec<Vec<String>> {
    redactable_messages(
        cached_events(room).await.iter().map(TimelineEvent::raw),
        sender,
    )
}

// Empty if the event cache isn't open.
async fn cached_events(room: &Room) -> Vec<TimelineEvent> {
    let Some((cache, _drop_handles)) = super::room_cache::of(room).await else {
        return Vec::new();
    };
    cache.events().await.unwrap_or_default()
}

/// Asks the homeserver for older history. The archive's only network access, run only on user
/// request. `false` only if the request failed. Reaching the start of history isn't a failure.
pub(crate) async fn paginate_back(room: &Room, target_total: usize) -> bool {
    use matrix_sdk_ui::timeline::RoomExt;

    let timeline = match room.timeline().await {
        Ok(timeline) => timeline,
        Err(error) => {
            tracing::warn!(%error, "no timeline opened to load older history");
            return false;
        }
    };
    !super::timeline::paginate_to(&timeline, target_total, PAGE_BUDGET)
        .await
        .failed
}

const PAGE_BUDGET: u16 = 20;

#[derive(Clone, Debug)]
pub(super) enum Listed {
    Entry(ArchiveEntry),
    Edit(Edit),
}

#[derive(Clone, Debug)]
pub(super) struct Edit {
    event_id: String,
    target: String,
    sender: String,
    timestamp_ms: u64,
    body: String,
    action: bool,
    kind: Kind,
}

enum Placed {
    Entry(ArchiveEntry),
    Edit((String, String), String),
}

impl Listed {
    pub(super) fn event_id(&self) -> &str {
        match self {
            Self::Entry(entry) => &entry.event_id,
            Self::Edit(edit) => &edit.event_id,
        }
    }

    pub(super) fn sender(&self) -> &str {
        match self {
            Self::Entry(entry) => &entry.sender,
            Self::Edit(edit) => &edit.sender,
        }
    }
}

impl Edit {
    // Row for an edit whose message isn't in the batch, under the message's ID.
    fn into_entry(self) -> ArchiveEntry {
        ArchiveEntry {
            event_id: self.target,
            sender: self.sender,
            body: self.body,
            timestamp_ms: self.timestamp_ms,
            edited_ms: Some(self.timestamp_ms),
            body_state: BodyState::Readable,
            redaction: None,
            edit_of: None,
            group_size: 1,
            action: self.action,
            thread_root: None,
            lone_edit: true,
            kind: self.kind,
        }
    }
}

fn entries_of<'a>(
    events: impl IntoIterator<Item = &'a matrix_sdk::ruma::serde::Raw<AnySyncTimelineEvent>>,
) -> Vec<ArchiveEntry> {
    collapse(events.into_iter().filter_map(listed_of))
}

/// One row per message with the original's ID, sender, time and thread and the newest edit's text,
/// even over an unreadable original. Edits by others, of a redacted message or of an edit are
/// dropped. An edit whose message predates `listed` keeps one row per sender under that ID.
pub(super) fn collapse(listed: impl IntoIterator<Item = Listed>) -> Vec<ArchiveEntry> {
    let mut placed = Vec::new();
    let mut newest: HashMap<(String, String), Edit> = HashMap::new();
    let mut edit_ids = std::collections::HashSet::new();
    for listed in listed {
        match listed {
            Listed::Entry(entry) => placed.push(Placed::Entry(entry)),
            Listed::Edit(edit) => {
                edit_ids.insert(edit.event_id.clone());
                let key = (edit.target.clone(), edit.sender.clone());
                placed.push(Placed::Edit(key.clone(), edit.event_id.clone()));
                // Event order is unknown. The newest edit wins. A tie within a millisecond goes to
                // the greater event ID, per the spec.
                match newest.entry(key) {
                    Slot::Occupied(mut kept)
                        if (edit.timestamp_ms, &edit.event_id)
                            > (kept.get().timestamp_ms, &kept.get().event_id) =>
                    {
                        kept.insert(edit);
                    }
                    Slot::Occupied(_) => {}
                    Slot::Vacant(slot) => {
                        slot.insert(edit);
                    }
                }
            }
        }
    }
    newest.retain(|key, _| !edit_ids.contains(&key.0));
    let settled = if newest.is_empty() {
        std::collections::HashSet::new()
    } else {
        apply_edits(&mut placed, &newest)
    };
    placed
        .into_iter()
        .filter_map(|item| match item {
            Placed::Entry(entry) => Some(entry),
            Placed::Edit(key, id) => {
                if settled.contains(&key) || newest.get(&key)?.event_id != id {
                    return None;
                }
                newest.remove(&key).map(Edit::into_entry)
            }
        })
        .collect()
}

// Returns the keys of edits that need no row (applied, forged, or on a redacted message).
fn apply_edits(
    placed: &mut [Placed],
    newest: &HashMap<(String, String), Edit>,
) -> std::collections::HashSet<(String, String)> {
    let originals: HashMap<String, usize> = placed
        .iter()
        .enumerate()
        .filter_map(|(at, item)| match item {
            Placed::Entry(entry) => Some((entry.event_id.clone(), at)),
            Placed::Edit(..) => None,
        })
        .collect();
    let mut settled = std::collections::HashSet::new();
    for (key, edit) in newest {
        let Some(&at) = originals.get(&key.0) else {
            continue;
        };
        let Placed::Entry(entry) = &mut placed[at] else {
            continue;
        };
        // A forged edit, or one of a deleted message, settles without a change.
        if entry.sender == key.1 && !entry.body_state.is_deleted() {
            // The edit can be readable where its message is not.
            entry.body.clone_from(&edit.body);
            entry.action = edit.action;
            entry.kind = edit.kind;
            entry.edited_ms = Some(edit.timestamp_ms);
            entry.body_state = BodyState::Readable;
        }
        settled.insert(key.clone());
    }
    settled
}

/// `sender`'s removable events, one group per message (with its edits, and edits of edits) in
/// `events` order. Edits of an absent message form one group. Redacted messages are left out but
/// their edits stay. [`entries_of`] collapses edits. A purge can't use it.
pub(super) fn redactable_messages<'a>(
    events: impl IntoIterator<Item = &'a matrix_sdk::ruma::serde::Raw<AnySyncTimelineEvent>>,
    sender: &str,
) -> Vec<Vec<String>> {
    let events: Vec<_> = events.into_iter().collect();
    let listed: Vec<Listed> = events.iter().copied().filter_map(listed_of).collect();
    let targets: HashMap<&str, &str> = listed
        .iter()
        .filter_map(|item| match item {
            Listed::Edit(edit) => Some((edit.event_id.as_str(), edit.target.as_str())),
            Listed::Entry(_) => None,
        })
        .collect();
    let mut groups: Vec<Vec<String>> = Vec::new();
    let mut at: HashMap<&str, usize> = HashMap::new();
    for item in &listed {
        let (message, id) = match item {
            Listed::Entry(entry) if entry.sender == sender && !entry.body_state.is_deleted() => {
                (entry.event_id.as_str(), entry.event_id.as_str())
            }
            Listed::Edit(edit) if edit.sender == sender => {
                (message_of(&targets, &edit.target), edit.event_id.as_str())
            }
            _ => continue,
        };
        let group = *at.entry(message).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[group].push(id.to_owned());
    }
    // Stickers and polls are the user's messages too, though the archive doesn't list them.
    groups.extend(
        events
            .iter()
            .filter_map(|raw| other_message_of(raw, sender))
            .map(|id| vec![id]),
    );
    groups
}

// Event ID of a sticker or poll start from `sender` that isn't deleted yet.
fn other_message_of(
    raw: &matrix_sdk::ruma::serde::Raw<AnySyncTimelineEvent>,
    sender: &str,
) -> Option<String> {
    let AnySyncTimelineEvent::MessageLike(message) = raw.deserialize().ok()? else {
        return None;
    };
    let other = matches!(
        message,
        AnySyncMessageLikeEvent::Sticker(SyncMessageLikeEvent::Original(_))
            | AnySyncMessageLikeEvent::PollStart(SyncMessageLikeEvent::Original(_))
            | AnySyncMessageLikeEvent::UnstablePollStart(SyncMessageLikeEvent::Original(_))
    );
    (other && message.sender() == sender).then(|| message.event_id().to_string())
}

// Follows edit chains from `id` to the message. A loop ends after `targets.len()` steps.
fn message_of<'a>(targets: &HashMap<&'a str, &'a str>, mut id: &'a str) -> &'a str {
    for _ in 0..targets.len() {
        match targets.get(id) {
            Some(next) => id = *next,
            None => break,
        }
    }
    id
}

pub(super) fn listed_of(
    raw: &matrix_sdk::ruma::serde::Raw<AnySyncTimelineEvent>,
) -> Option<Listed> {
    let event = raw.deserialize().ok()?;
    let AnySyncTimelineEvent::MessageLike(message) = event else {
        return None;
    };
    let (event_id, sender, timestamp_ms) = (
        message.event_id().to_string(),
        message.sender().to_string(),
        message.origin_server_ts().0.into(),
    );
    let entry = match message {
        AnySyncMessageLikeEvent::RoomMessage(SyncMessageLikeEvent::Original(original)) => {
            // An edit holds its text in `m.new_content`. The top level only has the "* new text"
            // fallback for clients without edit support.
            let thread_root = match &original.content.relates_to {
                Some(Relation::Replacement(edit)) => {
                    return Some(Listed::Edit(Edit {
                        event_id,
                        target: edit.event_id.to_string(),
                        sender,
                        timestamp_ms,
                        body: edit.new_content.msgtype.body().trim().to_owned(),
                        action: matches!(edit.new_content.msgtype, MessageType::Emote(_)),
                        kind: kind_of(&edit.new_content.msgtype),
                    }));
                }
                Some(Relation::Thread(thread)) => Some(thread.event_id.to_string()),
                _ => None,
            };
            let msgtype = &original.content.msgtype;
            let body =
                super::search::body_without_fallback(msgtype, original.content.relates_to.as_ref());
            ArchiveEntry {
                event_id,
                sender,
                body: body.trim().to_owned(),
                timestamp_ms,
                edited_ms: None,
                body_state: BodyState::Readable,
                redaction: None,
                edit_of: None,
                group_size: 1,
                action: matches!(msgtype, MessageType::Emote(_)),
                thread_root,
                lone_edit: false,
                kind: kind_of(msgtype),
            }
        }
        AnySyncMessageLikeEvent::RoomMessage(SyncMessageLikeEvent::Redacted(_)) => {
            deleted_entry(event_id, sender, timestamp_ms, raw, false)
        }
        // A deleted encrypted event arrives pruned and the cache has no decrypted copy. The row
        // can't say what it was.
        AnySyncMessageLikeEvent::RoomEncrypted(SyncMessageLikeEvent::Redacted(_)) => {
            deleted_entry(event_id, sender, timestamp_ms, raw, true)
        }
        AnySyncMessageLikeEvent::RoomEncrypted(SyncMessageLikeEvent::Original(_)) => ArchiveEntry {
            event_id,
            sender,
            body: String::new(),
            timestamp_ms,
            edited_ms: None,
            body_state: BodyState::Unreadable,
            redaction: None,
            edit_of: None,
            group_size: 1,
            action: false,
            thread_root: None,
            lone_edit: false,
            kind: Kind::Message,
        },
        _ => return None,
    };
    Some(Listed::Entry(entry))
}

// `encrypted` marks an event the cache holds as a deleted `m.room.encrypted`.
fn deleted_entry(
    event_id: String,
    sender: String,
    timestamp_ms: u64,
    raw: &matrix_sdk::ruma::serde::Raw<AnySyncTimelineEvent>,
    encrypted: bool,
) -> ArchiveEntry {
    let (redaction, edit_of) = (super::redaction::of(raw), super::redaction::edit_of(raw));
    ArchiveEntry {
        event_id,
        sender,
        body: String::new(),
        timestamp_ms,
        edited_ms: None,
        body_state: if encrypted {
            BodyState::DeletedEncrypted
        } else {
            BodyState::Deleted
        },
        redaction,
        edit_of,
        group_size: 1,
        action: false,
        thread_root: None,
        lone_edit: false,
        kind: Kind::Message,
    }
}

pub(crate) fn kind_of(msgtype: &MessageType) -> Kind {
    match msgtype {
        MessageType::Image(_) | MessageType::Video(_) => Kind::Media,
        MessageType::File(_) | MessageType::Audio(_) => Kind::File,
        other => message_kind::of_text(other.body()),
    }
}

impl ArchiveEntry {
    // A deleted row that names its redaction. A deleted encrypted row can be a deleted reaction. It
    // joins only as an edit that names its message (see `Deleted::encrypted`).
    fn deletion(&self) -> Option<Deleted> {
        if !self.body_state.is_deleted() {
            return None;
        }
        Some(Deleted {
            id: self.event_id.clone(),
            sender: self.sender.clone(),
            redaction: self.redaction.clone()?,
            // This is the local day, and a group stays under one day heading.
            day: crate::support::time::day_key(self.timestamp_ms),
            edit_of: self.edit_of.clone(),
            encrypted: self.body_state == BodyState::DeletedEncrypted,
        })
    }
}

/// Joins the deleted rows of one deletion (a message with two edits leaves three), oldest first,
/// per [`deletion::group_deleted`]. The first row stands for the group; `group_size` counts it.
pub(crate) fn group_deleted(
    mut entries: Vec<ArchiveEntry>,
    relations_kept: bool,
) -> Vec<ArchiveEntry> {
    if !relations_kept {
        for entry in &mut entries {
            entry.edit_of = None;
        }
    }
    entries.sort_by_key(|entry| entry.timestamp_ms);
    deletion::group_deleted(entries, ArchiveEntry::deletion)
        .into_iter()
        .map(|(mut entry, size)| {
            entry.group_size = size;
            entry
        })
        .collect()
}

pub(crate) async fn read_grouped(room: &Room) -> Vec<ArchiveEntry> {
    let kept = super::redaction::relations_kept(room.version().as_ref());
    group_deleted(read(room).await, kept)
}

#[cfg(test)]
mod deleted_tests;
#[cfg(test)]
mod kind_tests;
#[cfg(test)]
mod tests;
