use std::cell::{Cell, RefCell};

use super::*;
use glib::Properties;

#[derive(Default, Properties)]
#[properties(wrapper_type = super::TimelineItemObject)]
pub struct TimelineItemObject {
    pub item: RefCell<Option<Arc<TimelineItem>>>,
    /// Set for a stable poll vote or end. The timeline passes it to its poll.
    pub(crate) poll_relation: RefCell<Option<super::PollRelation>>,
    pub(crate) poll_votes: RefCell<Vec<super::PollRelation>>,
    #[property(get, set, builder(ItemKind::Message))]
    pub kind: Cell<ItemKind>,
    /// See [`super::mapping::room_event`].
    #[property(get, set)]
    pub room_event_class: Cell<u8>,
    #[property(get, set)]
    pub location_uri: RefCell<String>,
    /// [`SendStatus::None`] means no local echo, or already sent.
    #[property(get, set, builder(SendStatus::None))]
    pub send_status: Cell<SendStatus>,
    #[property(get, set, builder(SendFailure::None))]
    pub send_failure: Cell<SendFailure>,
    /// Per mille, or `NO_UPLOAD`. See `upload.rs`.
    #[property(get, set, minimum = -1, maximum = 1000, default = -1)]
    pub upload_permille: Cell<i32>,
    #[property(get, set, builder(Trust::None))]
    pub trust: Cell<Trust>,
    #[property(get, set, builder(AuxSend::None))]
    pub aux_send: Cell<AuxSend>,
    #[property(get, set)]
    pub sender: RefCell<String>,
    #[property(get, set)]
    pub sender_id: RefCell<String>,
    /// Sender, or the shared account key if a user has several accounts. Color and runs use it.
    #[property(get, set)]
    pub identity_key: RefCell<String>,
    /// Which of a grouped user's accounts wrote the message. Empty otherwise.
    #[property(get, set)]
    pub account_tag: RefCell<String>,
    /// For a ban, the banned user, who isn't the sender.
    #[property(get, set)]
    pub subject: RefCell<String>,
    #[property(get, set)]
    pub subject_id: RefCell<String>,
    #[property(get, set, nullable)]
    pub avatar: RefCell<Option<gdk::Paintable>>,
    /// A sender with no avatar stops after a few attempts.
    pub avatar_attempts: Cell<u8>,
    /// Timed waits during a deferral. They send no request. `avatar_attempts` ignores them.
    pub avatar_defer_rounds: Cell<u8>,
    /// Each bind runs `fetch_media`. A broken file needs a limit.
    pub media_attempts: Cell<u8>,
    /// Source of `media_image`. A `Set` with another image clears the old one.
    pub media_source_key: RefCell<Option<String>>,
    /// Decoded video poster with its source. A revision doesn't decode it again.
    pub media_poster_image: RefCell<Option<(String, gdk::Paintable)>>,
    /// Lets only one fetch start. Several signals call `fetch_media`.
    pub media_in_flight: Cell<bool>,
    pub media_fetch_key: RefCell<Option<String>>,
    /// Number of rows showing this item. The far-media sweep skips it while any do.
    /// A bound row fetches only on its next bind.
    pub row_binds: Cell<u8>,
    /// Set while a lookup runs. A second bind then spends no attempt.
    pub avatar_in_flight: Cell<bool>,
    /// Retries of a deferred image that the network refused. The file isn't broken.
    pub media_deferrals: Cell<u8>,
    /// All deferred rounds, including those that sent no request. Bounds the total wait.
    pub media_defer_rounds: Cell<u8>,
    #[property(get, set)]
    pub media_failed: Cell<bool>,
    #[property(get, set)]
    pub media_deferred: Cell<bool>,
    #[property(get, set)]
    pub media_hidden: Cell<bool>,
    /// The user showed the image with its button. The settings no longer apply to it.
    pub media_revealed: Cell<bool>,
    /// The media `media_revealed` and `media_hidden` apply to (image, video file or direct video
    /// link). A different one needs Show again.
    pub media_gate_key: RefCell<Option<String>>,
    #[property(get, set)]
    pub utd_session_id: RefCell<String>,
    /// Label of the unlock button. Empty if this device can't help.
    #[property(get, set)]
    pub utd_help: RefCell<String>,
    #[property(get, set, nullable)]
    pub media_image: RefCell<Option<gdk::Paintable>>,
    #[property(get, set)]
    pub sticker: Cell<bool>,
    #[property(get, set)]
    pub body: RefCell<String>,
    /// Pango markup from the HTML `formatted_body`. Empty if there is no formatting.
    #[property(get, set)]
    pub body_markup: RefCell<String>,
    /// `body_markup` with each `data-mx-spoiler` span shown. Empty if there is no spoiler.
    #[property(get, set)]
    pub body_markup_revealed: RefCell<String>,
    #[property(get, set)]
    pub quote_markup: RefCell<String>,
    #[property(get, set)]
    pub quote_markup_revealed: RefCell<String>,
    /// The quote comes before the rest of the message, as the sender wrote it.
    #[property(get, set)]
    pub quote_leads: Cell<bool>,
    /// Parsed on first read by `rendered_markup`. Only rows GTK shows pay for it.
    pub html_source: RefCell<Option<String>>,
    /// Leading text of an attachment line, without the link. `None` for other messages.
    pub attachment_lead: RefCell<Option<String>>,
    /// One avatar beside each mention in `body_markup` and `body_markup_revealed`.
    pub(crate) body_avatars: RefCell<Vec<crate::models::markup::MentionAvatar>>,
    pub(crate) body_avatars_revealed: RefCell<Vec<crate::models::markup::MentionAvatar>>,
    /// Markup is current for `html_source` and `body`. Populating the row clears it.
    pub markup_computed: Cell<bool>,
    /// The start of a long `body`, shown in the row. `None` if `body` fits.
    pub body_cut: RefCell<Option<String>>,
    /// A cap cut off part of what the row shows, and the user hasn't asked for the rest.
    pub body_clamped: Cell<bool>,
    pub show_full: Cell<bool>,
    #[property(get, set)]
    pub timestamp: RefCell<String>,
    /// Unix ms. `0` for a virtual row.
    #[property(get, set)]
    pub timestamp_ms: Cell<u64>,
    /// "now", "5m" and so on. Empty after one hour. A 60 s timer updates it.
    #[property(get, set)]
    pub relative_age: RefCell<String>,
    /// Long-pause marker above this message, or empty. The grouping pass sets it.
    #[property(get, set)]
    pub gap_before: RefCell<String>,
    #[property(get, set)]
    pub is_own: Cell<bool>,
    #[property(get, set)]
    pub grouped: Cell<bool>,
    /// A live arrival, for a one-time entrance animation. The row clears it when first shown.
    #[property(get, set)]
    pub fresh: Cell<bool>,
    #[property(get, set)]
    pub edited: Cell<bool>,
    /// Unix ms. `0` if never edited.
    #[property(get, set)]
    pub edited_ms: Cell<u64>,
    #[property(get, set)]
    pub can_edit: Cell<bool>,
    #[property(get, set)]
    pub can_delete: Cell<bool>,
    /// Empty for a local echo or a non-event row.
    #[property(get, set)]
    pub event_id: RefCell<String>,
    #[property(get, set)]
    pub reply_count: Cell<u32>,
    /// Pango markup of the quote, empty until the quoted event is there.
    #[property(get, set)]
    pub reply_quote: RefCell<String>,
    #[property(get, set)]
    pub reply_to_id: RefCell<String>,
    /// The message a state line pinned or unpinned.
    #[property(get, set)]
    pub state_target: RefCell<String>,
    /// A line of that message, fetched on first bind. Empty until it arrives.
    #[property(get, set)]
    pub state_detail: RefCell<String>,
    pub state_detail_requested: Cell<bool>,
    #[property(get, set)]
    pub thread_preview: RefCell<String>,
    /// `HH:MM`. Empty if there are no replies.
    #[property(get, set)]
    pub thread_updated: RefCell<String>,
    /// On the leader of a run of room events (the row with the arrow), the number of rows in
    /// the run that the timeline keeps. `0` otherwise.
    #[property(get, set)]
    pub tech_group_count: Cell<u32>,
    #[property(get, set)]
    pub tech_group_summary: RefCell<String>,
    /// The run this room event belongs to shows all its rows. See `summary::RunPlace`.
    #[property(get, set)]
    pub tech_expanded: Cell<bool>,
    /// While the room is open, the arrow closes the room events and doesn't fold the run.
    #[property(get, set)]
    pub tech_open: Cell<bool>,
    /// A row of a collapsed run that isn't its leader. The timeline filter drops it.
    #[property(get, set)]
    pub tech_collapsed: Cell<bool>,
    /// A row from the earlier room, joined above an upgraded room's log. Read-only.
    #[property(get, set)]
    pub earlier: Cell<bool>,
    /// The first row of a log that has the earlier room's log above it.
    #[property(get, set)]
    pub upgrade_divider: Cell<bool>,
    /// Bumped on each in-place update. The row refreshes properties it doesn't bind.
    #[property(get, set)]
    pub revision: Cell<u32>,
    /// Lets `update` detect a content change. See `RowContent`.
    pub content_hash: Cell<u64>,
    /// Bumped when the receipts change. Receipts move often and skip `revision`.
    #[property(get, set)]
    pub receipts_revision: Cell<u32>,
    #[property(get, set)]
    pub reactions_revision: Cell<u32>,
    /// One of our sends has been in flight too long. The SDK can leave a send in flight forever.
    /// See `mapping::send_has_stalled`.
    #[property(get, set)]
    pub send_stalled: Cell<bool>,
    #[property(get, set)]
    pub highlighted: Cell<bool>,
    #[property(get, set)]
    pub reply_target: Cell<bool>,
    #[property(get, set)]
    pub preview_url: RefCell<String>,
    /// See `PREVIEW_*`.
    #[property(get, set)]
    pub preview_state: Cell<u8>,
    #[property(get, set)]
    pub preview_title: RefCell<String>,
    #[property(get, set)]
    pub preview_description: RefCell<String>,
    #[property(get, set, nullable)]
    pub preview_image: RefCell<Option<gdk::Paintable>>,
    /// Last link `fetch_url_preview` requested a card for. One request per link despite edits.
    pub preview_for: RefCell<Option<String>>,
    /// The content of a message that has a link preview (MSC4095).
    pub content_json: RefCell<Option<std::sync::Arc<serde_json::Value>>>,
}

#[glib::object_subclass]
impl ObjectSubclass for TimelineItemObject {
    const NAME: &'static str = "TimelineItemObject";
    type Type = super::TimelineItemObject;
}

#[glib::derived_properties]
impl ObjectImpl for TimelineItemObject {
    fn constructed(&self) {
        self.parent_constructed();
        self.upload_permille.set(super::upload::NO_UPLOAD);
        crate::support::metrics::track_timeline_item(1);
    }

    fn dispose(&self) {
        crate::support::metrics::track_timeline_item(-1);
    }
}

impl std::fmt::Debug for TimelineItemObject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TimelineItemObject").finish_non_exhaustive()
    }
}
