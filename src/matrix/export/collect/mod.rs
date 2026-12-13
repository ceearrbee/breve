//! Reads a room's whole history for an export from `/messages`, back to the first message. It
//! bypasses the event cache so an open tab of the room doesn't grow by the whole history.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use matrix_sdk::event_cache::RoomEventCache;
use matrix_sdk::ruma::api::client::filter::{LazyLoadOptions, RoomEventFilter};
use matrix_sdk::ruma::events::poll::unstable_start::UnstablePollStartEventContent;
use matrix_sdk::ruma::events::room::message::{MessageType, Relation};
use matrix_sdk::ruma::events::{
    AnySyncMessageLikeEvent, AnySyncTimelineEvent, SyncMessageLikeEvent,
};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::EventId;
use matrix_sdk::Room;

use super::{Export, ExportedAttachment, ExportedMessage, Source};
use crate::domain::deletion::{group_deleted, Deleted, Redaction};
use crate::matrix::files::{attachment_fields, file_of, source_mxc, sticker_fields, RoomFile};
use crate::matrix::history::{page_back, SenderNames};

const REQUEST_LIMIT: u32 = 100;

// Cap of 200 000 events per export. The history is held in memory.
const MAX_PAGES: usize = 2_000;

#[derive(Debug)]
enum Item {
    Line(ExportedMessage),
    // A deleted message or deleted encrypted event. No edit gives it text again. `sealed` means
    // the event type is unknown and it can be a deleted reaction. The line joins a group only as
    // an edit that names its message.
    Deleted {
        line: ExportedMessage,
        sealed: bool,
    },
    Edit {
        target: String,
        sender_id: String,
        stamp: (u64, String),
        body: String,
        action: bool,
    },
}

// `stamp` is the edit's time and ID. The newest edit wins, whatever the page order.
#[derive(Debug, Clone)]
struct Edited {
    stamp: (u64, String),
    body: String,
    action: bool,
}

// Who deleted a line, the message it edited where the event names one, and whether it's a
// deleted `m.room.encrypted` (`Deleted::encrypted`).
type Joins = (Redaction, Option<String>, bool);

struct Collected {
    relations_kept: bool,
    lines: Vec<ExportedMessage>,
    edits: HashMap<(String, String), Edited>,
    deleted: HashSet<String>,
    redactions: HashMap<String, Joins>,
}

impl Collected {
    fn new(relations_kept: bool) -> Self {
        Self {
            relations_kept,
            lines: Vec::new(),
            edits: HashMap::new(),
            deleted: HashSet::new(),
            redactions: HashMap::new(),
        }
    }

    // `raw` is the event `item` came from, and a deleted line reads its deleter from it.
    fn push(&mut self, item: Item, raw: &Raw<AnySyncTimelineEvent>) {
        match item {
            Item::Line(line) => self.lines.push(line),
            Item::Deleted { line, sealed } => {
                let deletion = line.event_id.clone().zip(crate::matrix::redaction::of(raw));
                if let Some((id, redaction)) = deletion {
                    let edit_of = self
                        .relations_kept
                        .then(|| crate::matrix::redaction::edit_of(raw))
                        .flatten();
                    self.redactions.insert(id, (redaction, edit_of, sealed));
                }
                self.deleted.extend(line.event_id.clone());
                self.lines.push(line);
            }
            // Page order isn't edit order. The newest edit wins.
            Item::Edit {
                target,
                sender_id,
                stamp,
                body,
                action,
            } => {
                let edited = Edited {
                    stamp,
                    body,
                    action,
                };
                match self.edits.entry((target, sender_id)) {
                    Entry::Occupied(mut kept) if edited.stamp > kept.get().stamp => {
                        kept.insert(edited);
                    }
                    Entry::Occupied(_) => {}
                    Entry::Vacant(slot) => {
                        slot.insert(edited);
                    }
                }
            }
        }
    }
}

/// Collects message-like events, oldest first. `progress` gets the count per page. A `cancel` stops
/// between pages and exports what was read, recorded in [`Export::complete`].
pub(crate) async fn collect(
    room: Room,
    progress: Arc<AtomicUsize>,
    cancel: Arc<AtomicBool>,
) -> matrix_sdk::Result<Export> {
    collect_pages(room, progress, cancel, MAX_PAGES).await
}

async fn collect_pages(
    room: Room,
    progress: Arc<AtomicUsize>,
    cancel: Arc<AtomicBool>,
    max_pages: usize,
) -> matrix_sdk::Result<Export> {
    let room_name = crate::matrix::room_label(&room);
    let relations_kept = crate::matrix::redaction::relations_kept(room.version().as_ref());
    let mut names = SenderNames::default();
    let mut found = Collected::new(relations_kept);
    // Opened at the first deleted encrypted event. The drop handles live as long as the loop.
    let mut cache: Option<Option<(RoomEventCache, _)>> = None;
    let (mut next, mut complete) = (None, false);
    for _ in 0..max_pages {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let page = match page_back(&room, next.take(), REQUEST_LIMIT, export_filter()).await {
            Ok(page) => page,
            Err(error) if found.lines.is_empty() => return Err(error),
            Err(error) => {
                tracing::debug!(%error, "export stopped before first message");
                break;
            }
        };
        names.learn(&page.state);
        for event in &page.chunk {
            let Ok(parsed) = event.raw().deserialize() else {
                continue;
            };
            if is_deleted_encrypted(&parsed) && cache.is_none() {
                #[cfg(test)]
                note_cache_open(&room);
                cache = Some(crate::matrix::room_cache::of(&room).await);
            }
            let held = cache
                .as_ref()
                .and_then(|open| open.as_ref().map(|(c, _)| c));
            let Some(item) = item_of(&known_form(held, parsed).await) else {
                continue;
            };
            found.push(item, event.raw());
        }
        progress.store(found.lines.len(), Ordering::Relaxed);
        next = page.next;
        if next.is_none() {
            complete = true;
            break;
        }
    }
    let Collected {
        mut lines,
        edits,
        deleted,
        redactions,
        ..
    } = found;
    apply_edits(&mut lines, &edits, &deleted);
    // Pages run newest first. A run of deleted lines reads from the oldest.
    lines.reverse();
    let mut lines = join_deleted(lines, &redactions);
    for line in &mut lines {
        if let Ok(sender) = matrix_sdk::ruma::UserId::parse(&line.sender_id) {
            line.sender = names.name(&room, &sender).await;
        }
    }
    Ok(Export {
        room_name,
        room_id: room.room_id().to_string(),
        messages: lines,
        complete,
    })
}

fn export_filter() -> RoomEventFilter {
    let mut filter = RoomEventFilter::default();
    filter.types = Some(
        [
            "m.room.message",
            "m.sticker",
            "m.room.encrypted",
            "m.poll.start",
            "org.matrix.msc3381.poll.start",
        ]
        .map(ToOwned::to_owned)
        .to_vec(),
    );
    filter.lazy_load_options = LazyLoadOptions::Enabled {
        include_redundant_members: false,
    };
    filter
}

// `/messages` prunes a deleted encrypted event and the SDK doesn't decrypt it, but the event
// cache keeps a typed deleted copy if this device decrypted it first. Sends no request, and
// `cache` is `None` when the room's event cache isn't open.
async fn known_form(
    cache: Option<&RoomEventCache>,
    event: AnySyncTimelineEvent,
) -> AnySyncTimelineEvent {
    let Some(cache) = cache.filter(|_| is_deleted_encrypted(&event)) else {
        return event;
    };
    let copy = decrypted_copy(cache, event.event_id()).await;
    copy.unwrap_or(event)
}

fn is_deleted_encrypted(event: &AnySyncTimelineEvent) -> bool {
    matches!(
        event,
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomEncrypted(
            SyncMessageLikeEvent::Redacted(_)
        ))
    )
}

// `None` if the cache has no copy, holds it encrypted, or holds it undeleted.
async fn decrypted_copy(cache: &RoomEventCache, id: &EventId) -> Option<AnySyncTimelineEvent> {
    let copy = cache.find_event(id).await.ok()??.raw().deserialize().ok()?;
    let sealed = matches!(
        copy,
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomEncrypted(_))
    );
    (copy.is_redacted() && !sealed).then_some(copy)
}

// `None` if the event isn't a message. A redacted or encrypted event is marked rather than
// dropped. A transcript with invisible gaps misleads.
fn item_of(event: &AnySyncTimelineEvent) -> Option<Item> {
    let AnySyncTimelineEvent::MessageLike(message) = event else {
        return None;
    };
    let mut action = false;
    let (mut gone, mut sealed) = (false, false);
    let (body, file) = match message {
        AnySyncMessageLikeEvent::RoomMessage(SyncMessageLikeEvent::Original(original)) => {
            if let Some(Relation::Replacement(edit)) = &original.content.relates_to {
                return Some(Item::Edit {
                    target: edit.event_id.to_string(),
                    sender_id: message.sender().to_string(),
                    stamp: (
                        u64::from(message.origin_server_ts().0),
                        message.event_id().to_string(),
                    ),
                    body: edit.new_content.msgtype.body().to_owned(),
                    action: matches!(edit.new_content.msgtype, MessageType::Emote(_)),
                });
            }
            action = matches!(original.content.msgtype, MessageType::Emote(_));
            let file = attachment_fields(&original.content.msgtype);
            (original.content.body().to_owned(), file)
        }
        AnySyncMessageLikeEvent::Sticker(SyncMessageLikeEvent::Original(original)) => (
            original.content.body.clone(),
            Some(sticker_fields(&original.content)),
        ),
        AnySyncMessageLikeEvent::UnstablePollStart(SyncMessageLikeEvent::Original(original)) => {
            // A replacement edits a poll and adds no poll of its own.
            let UnstablePollStartEventContent::New(content) = &original.content else {
                return None;
            };
            (poll_line(&content.poll_start.question.text), None)
        }
        AnySyncMessageLikeEvent::PollStart(SyncMessageLikeEvent::Original(original)) => {
            let question = original.content.poll.question.text.find_plain();
            (poll_line(question.unwrap_or_default()), None)
        }
        AnySyncMessageLikeEvent::RoomMessage(SyncMessageLikeEvent::Redacted(_))
        | AnySyncMessageLikeEvent::Sticker(SyncMessageLikeEvent::Redacted(_))
        | AnySyncMessageLikeEvent::UnstablePollStart(SyncMessageLikeEvent::Redacted(_))
        | AnySyncMessageLikeEvent::PollStart(SyncMessageLikeEvent::Redacted(_)) => {
            gone = true;
            (gettextrs::gettext("[message deleted]"), None)
        }
        // The event cache has no decrypted copy. The type is unknown.
        AnySyncMessageLikeEvent::RoomEncrypted(SyncMessageLikeEvent::Redacted(_)) => {
            (gone, sealed) = (true, true);
            (gettextrs::gettext("[encrypted message deleted]"), None)
        }
        AnySyncMessageLikeEvent::RoomEncrypted(SyncMessageLikeEvent::Original(_)) => {
            (gettextrs::gettext("[unable to decrypt]"), None)
        }
        _ => return None,
    };
    let (event_id, sender_id) = (message.event_id().to_string(), message.sender().as_str());
    let timestamp_ms: u64 = message.origin_server_ts().0.into();
    let attachment = file.map(|fields| {
        attachment_of(file_of(
            Some(event_id.clone()),
            sender_id,
            timestamp_ms,
            fields,
        ))
    });
    let line = ExportedMessage {
        event_id: Some(event_id),
        sender: sender_id.to_owned(),
        sender_id: sender_id.to_owned(),
        timestamp_ms,
        date: crate::support::time::format_ms(timestamp_ms, "%Y-%m-%d"),
        time: crate::support::time::format_ms(timestamp_ms, "%H:%M"),
        body,
        action,
        attachment,
    };
    Some(if gone {
        Item::Deleted { line, sealed }
    } else {
        Item::Line(line)
    })
}

// Joins the deleted lines of one deletion (a message with two edits leaves three) into one counted
// line, oldest first (`group_deleted`). A line missing from `redactions`, which maps event ID to
// deleter and edited message, doesn't join.
fn join_deleted(
    lines: Vec<ExportedMessage>,
    redactions: &HashMap<String, Joins>,
) -> Vec<ExportedMessage> {
    group_deleted(lines, |line| {
        let id = line.event_id.clone()?;
        let (redaction, edit_of, encrypted) = redactions.get(&id)?.clone();
        Some(Deleted {
            id,
            sender: line.sender_id.clone(),
            redaction,
            // The date for the day heading. A group stays under one heading.
            day: line.date.clone(),
            edit_of,
            encrypted,
        })
    })
    .into_iter()
    .map(|(mut line, count)| {
        if count > 1 {
            line.body = crate::support::i18n::ngettext(
                "[{n} message deleted]",
                "[{n} messages deleted]",
                count,
            );
        }
        line
    })
    .collect()
}

fn poll_line(question: &str) -> String {
    format!("[poll] {}", question.trim())
}

fn attachment_of(file: RoomFile) -> ExportedAttachment {
    ExportedAttachment {
        kind: file.kind.export_id().to_owned(),
        file_name: file.file_name,
        mime: file.mime,
        size: file.size,
        mxc_uri: source_mxc(&file.source).to_string(),
        source: Some(Source(file.source)),
        local: None,
    }
}

// Puts each line's last edit in place of its body, keyed by event and sender (only the sender can
// edit). A `deleted` message keeps its mark, and an edit doesn't restore its text.
fn apply_edits(
    lines: &mut [ExportedMessage],
    edits: &HashMap<(String, String), Edited>,
    deleted: &HashSet<String>,
) {
    for line in lines {
        let Some(event_id) = line.event_id.clone() else {
            continue;
        };
        if deleted.contains(&event_id) {
            continue;
        }
        if let Some(edited) = edits.get(&(event_id, line.sender_id.clone())) {
            line.body.clone_from(&edited.body);
            line.action = edited.action;
        }
    }
}

// Rooms whose event cache an export opened, in order. Each test reads its own room's opens.
#[cfg(test)]
static CACHE_OPENS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

#[cfg(test)]
fn note_cache_open(room: &Room) {
    if let Ok(mut opens) = CACHE_OPENS.lock() {
        opens.push(room.room_id().to_string());
    }
}

#[cfg(test)]
fn cache_opens(room_id: &str) -> usize {
    CACHE_OPENS
        .lock()
        .map(|opens| opens.iter().filter(|id| *id == room_id).count())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
