//! Captions that edits give files. A scan reads newest first, so an edit comes before the file it
//! edits and can come in an earlier scan.

use std::collections::{HashMap, HashSet};

use matrix_sdk::ruma::events::room::message::Relation;
use matrix_sdk::ruma::events::{AnySyncMessageLikeEvent, SyncMessageLikeEvent};

use super::RoomFile;

#[derive(Debug, Clone, Default)]
pub(crate) struct CaptionEdits {
    // File event ID to its edits, newest first: edit sender and new caption.
    pending: HashMap<String, Vec<(String, Option<String>)>>,
}

impl CaptionEdits {
    /// Keeps `message`'s caption if it's an edit of a file, and an older edit stays behind
    /// newer ones.
    pub(crate) fn note(&mut self, message: &AnySyncMessageLikeEvent) {
        let AnySyncMessageLikeEvent::RoomMessage(SyncMessageLikeEvent::Original(original)) =
            message
        else {
            return;
        };
        let Some(Relation::Replacement(replacement)) = &original.content.relates_to else {
            return;
        };
        let Some(fields) = super::attachment_fields(&replacement.new_content.msgtype) else {
            return;
        };
        self.pending
            .entry(replacement.event_id.to_string())
            .or_default()
            .push((original.sender.to_string(), fields.4));
    }

    /// Uses the newest edit by the file's own sender. Another user's edit changes nothing.
    pub(crate) fn apply(&mut self, file: &mut RoomFile) {
        let Some(id) = file.event_id.as_deref() else {
            return;
        };
        let Some(edits) = self.pending.remove(id) else {
            return;
        };
        if let Some((_, caption)) = edits.into_iter().find(|(by, _)| *by == file.sender_id) {
            file.caption = caption;
        }
    }

    /// Takes the edits of an older scan. The edits held now are newer.
    pub(crate) fn absorb(&mut self, older: Self) {
        for (id, edits) in older.pending {
            self.pending.entry(id).or_default().extend(edits);
        }
    }
}

/// A cycle of tokens ends the scan. The token stays for Load Older, and a cycle says nothing about
/// the start of the room. A short or empty page doesn't end it: a homeserver that filters after
/// paging sends those.
pub(crate) fn repeats(next: Option<&str>, seen: &mut HashSet<String>) -> bool {
    next.is_some_and(|token| !seen.insert(token.to_owned()))
}

/// The relation of an encrypted event is in the clear, and a reaction or an edit holds no file.
/// Anything that doesn't parse counts.
pub(crate) fn may_hold_a_file(event_json: &str) -> bool {
    #[derive(serde::Deserialize)]
    struct Event {
        content: Content,
    }
    #[derive(serde::Deserialize)]
    struct Content {
        #[serde(rename = "m.relates_to")]
        relates_to: Option<Relates>,
    }
    #[derive(serde::Deserialize)]
    struct Relates {
        rel_type: Option<String>,
    }
    let rel_type = serde_json::from_str::<Event>(event_json)
        .ok()
        .and_then(|event| event.content.relates_to)
        .and_then(|relates| relates.rel_type);
    !matches!(rel_type.as_deref(), Some("m.annotation" | "m.replace"))
}
