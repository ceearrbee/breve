use std::sync::Arc;

use gtk::gdk;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use matrix_sdk::media::{MediaFormat, MediaRequestParameters};
use matrix_sdk::ruma::events::room::message::MessageType;
use matrix_sdk::ruma::events::room::MediaSource;
use matrix_sdk::ruma::{OwnedUserId, UInt};
use matrix_sdk::Room;
use matrix_sdk_ui::timeline::{
    EncryptedMessage, EventSendState, EventTimelineItem, MembershipChange, Message, MsgLikeKind,
    TimelineDetails, TimelineEventItemId, TimelineItem, TimelineItemContent, VirtualTimelineItem,
};

use super::avatar;
use super::markup;
use super::reduce::reduce_in_place;

mod imp;

glib::wrapper! {
    pub struct TimelineItemObject(ObjectSubclass<imp::TimelineItemObject>);
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
#[expect(clippy::struct_excessive_bools)]
pub(crate) struct PollData {
    pub event_id: String,
    /// Gates the "End poll" action, which only the creator (or a moderator) sees.
    pub sender_id: String,
    pub question: String,
    pub ended: bool,
    /// 0 while the poll is open or the end time is unknown.
    pub end_ms: u64,
    pub start_ms: u64,
    /// Counts show only after the poll ends.
    pub undisclosed: bool,
    /// At least 1.
    pub max_selections: u64,
    pub answers: Vec<PollAnswer>,
    /// Set for a stable `m.poll.start`, and votes and ends then go out as stable events too.
    pub stable: bool,
    /// Set when the start was encrypted. An unencrypted vote or end is then refused.
    /// Only the homeserver could have added it.
    pub encrypted: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub(crate) struct PollAnswer {
    pub id: String,
    pub text: String,
    pub voters: Vec<String>,
}

mod item;

mod stable_poll;
pub(crate) use stable_poll::{next_selection, PollRelation};

mod attachment;
mod fetch_end;
mod media;
mod voice;
pub(crate) use voice::VoiceShape;

mod kind;
pub(crate) use kind::ItemKind;

mod row_data;
use row_data::{poll_data, row_data, MarkupSource, RowData};

mod mapping;
mod redaction;
mod state_line;
use mapping::*;

mod trust;
use trust::trust_of;
pub(crate) use trust::Trust;

mod upload;
pub(crate) use upload::{fraction as upload_fraction, is_showing_bar, upload_label};

mod bundled_preview;
mod preview;
mod rendered;
mod summary;
pub(crate) use mapping::{
    first_http_url, room_event_class, row_visible, send_failure_line, send_status_affordance,
    video_site_label, AuxSend, RoomEventChoices, SendFailure, SendStatus, TypedMessage,
};
pub(crate) use media::set_image_box_source;
#[cfg(test)]
pub(crate) use media::DEFAULT_IMAGE_BOX;
pub(crate) use preview::{
    bundled_data, fetch_preview_data, preview_applies, preview_step, PreviewData, PreviewStep,
};
mod preview_images;
pub(crate) use preview_images::{cached_preview_image, remember_preview_image};
pub(crate) use summary::room_event_look;

mod change;
pub(crate) use change::{changed_facets, BatchShape, ChangeMask, Facets};

mod diffs;
use diffs::minimize_diffs;

mod log;
pub(crate) use log::TimelineLog;

#[cfg(test)]
mod tests;
