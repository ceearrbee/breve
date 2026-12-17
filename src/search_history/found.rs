//! One Search and History result in one shape: homeserver or device message, or room event.

use crate::domain::message_kind::Kind;
use crate::matrix::{ArchiveEntry, BodyState, RoomEventEntry, SearchHit, SearchOrder};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Found {
    pub event_id: String,
    pub sender: String,
    /// The sender name the homeserver gave with a hit.
    pub sender_name: Option<String>,
    pub body: String,
    pub timestamp_ms: u64,
    pub kind: Kind,
    pub thread_root: Option<String>,
    /// An edit whose message isn't in the list.
    pub lone_edit: bool,
    pub action: bool,
    pub body_state: BodyState,
    /// Count of deleted events the row stands for.
    pub group_size: usize,
    /// Position in the homeserver's results, best first.
    pub match_order: u32,
    /// The event cache supplied the row. A lookup reads the cache.
    pub from_device: bool,
    /// The member a room event is about, as a removal names it. Empty for a message.
    pub subject: String,
    /// The room of a row from before an upgrade. `None` for the dialog's own room.
    pub earlier_room: Option<String>,
}

impl From<ArchiveEntry> for Found {
    fn from(entry: ArchiveEntry) -> Self {
        Self {
            event_id: entry.event_id,
            sender: entry.sender,
            sender_name: None,
            body: entry.body,
            timestamp_ms: entry.timestamp_ms,
            kind: entry.kind,
            thread_root: entry.thread_root,
            lone_edit: entry.lone_edit,
            action: entry.action,
            body_state: entry.body_state,
            group_size: entry.group_size,
            match_order: u32::MAX,
            from_device: true,
            subject: String::new(),
            earlier_room: None,
        }
    }
}

impl From<SearchHit> for Found {
    fn from(hit: SearchHit) -> Self {
        Self {
            event_id: hit.event_id,
            sender: hit.sender,
            sender_name: hit.sender_name,
            body: hit.body,
            timestamp_ms: hit.timestamp_ms,
            kind: hit.kind,
            thread_root: hit.thread_root,
            lone_edit: hit.lone_edit,
            action: hit.action,
            group_size: 1,
            match_order: hit.match_order,
            ..Self::default()
        }
    }
}

impl Found {
    pub(crate) fn of_hit(mut hit: SearchHit, dialog_room: &str) -> Self {
        let room_id = std::mem::take(&mut hit.room_id);
        Self {
            earlier_room: (room_id != dialog_room).then_some(room_id),
            ..Self::from(hit)
        }
    }

    pub(crate) fn of_room_event(event: &RoomEventEntry, line: String, from_device: bool) -> Self {
        Self {
            event_id: event.event_id.clone(),
            sender: event.sender.clone(),
            subject: event.state_key.clone(),
            body: line,
            timestamp_ms: event.timestamp_ms,
            kind: Kind::RoomEvent,
            group_size: 1,
            match_order: u32::MAX,
            from_device,
            ..Self::default()
        }
    }

    /// The text, or what happened to it. An action reads "* name action".
    pub(crate) fn line(&self, name: &str) -> String {
        match self.body_state {
            BodyState::DeletedEncrypted => gettextrs::gettext("Deleted encrypted message"),
            BodyState::Deleted if self.group_size > 1 => crate::support::i18n::ngettext(
                "Deleted: {n} message",
                "Deleted: {n} messages",
                self.group_size,
            ),
            BodyState::Deleted => gettextrs::gettext("This message was deleted"),
            BodyState::Unreadable => gettextrs::gettext("This device can't read this message"),
            BodyState::Readable if self.action => {
                crate::domain::action::action_text(name, &self.body)
            }
            BodyState::Readable => self.body.clone(),
        }
    }

    /// What a reply, quote or copy can use.
    pub(crate) fn has_words(&self) -> bool {
        self.body_state == BodyState::Readable && self.kind != Kind::RoomEvent
    }

    /// `needle` is folded by [`crate::support::casefold::key`]. A row with no text matches by its
    /// sender only.
    pub(crate) fn matches(&self, needle: &str) -> bool {
        let words = if self.body_state == BodyState::Readable {
            self.body.as_str()
        } else {
            ""
        };
        crate::support::casefold::any_contains([words, self.sender.as_str()], needle)
    }

    /// The homeserver's name, the name this device knows, else the local part of the user ID.
    pub(crate) fn name(&self) -> String {
        self.sender_name
            .clone()
            .or_else(|| crate::matrix::user_display_name(&self.sender))
            .unwrap_or_else(|| crate::domain::matrix_uri::localpart(&self.sender).to_owned())
    }

    /// "in the earlier room", "in a thread", "pinned", or none.
    pub(crate) fn note(&self, pinned: bool) -> Option<String> {
        if self.earlier_room.is_some() {
            Some(gettextrs::gettext("in the earlier room"))
        } else if self.thread_root.is_some() {
            Some(gettextrs::gettext("in a thread"))
        } else if pinned {
            Some(gettextrs::gettext("pinned"))
        } else {
            None
        }
    }

    /// An edit has its message's ID. Two senders can have one ID, hence the pair.
    pub(crate) fn key(&self) -> (&str, &str) {
        (&self.event_id, &self.sender)
    }
}

/// Best match keeps the homeserver's rank, and newest first where two rank the same.
pub(crate) fn sort(found: &mut [Found], order: SearchOrder) {
    order.sort(found, |row| (row.match_order, row.timestamp_ms));
}

/// The hour under its day heading, or the whole date in best match, which has no day headings.
pub(crate) fn row_time(timestamp_ms: u64, order: SearchOrder) -> String {
    if order == SearchOrder::BestMatch {
        crate::support::time::format_full(timestamp_ms)
    } else {
        crate::support::time::format_ms(timestamp_ms, crate::support::time::hour_minute())
    }
}

#[cfg(test)]
mod tests;
