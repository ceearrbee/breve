use std::hash::{DefaultHasher, Hash, Hasher};

use super::*;

/// Content part of [`RowData`]. A change bumps `revision`. The bound row renders again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub(super) struct RowContent {
    pub(super) kind: ItemKind,
    pub(super) send_status: SendStatus,
    pub(super) is_own: bool,
    pub(super) edited: bool,
    pub(super) highlighted: bool,
    pub(super) edited_ms: u64,
    pub(super) reply_count: u32,
    pub(super) timestamp_ms: u64,
    pub(super) body: String,
    pub(super) reply_quote: String,
    pub(super) reply_to_id: String,
    pub(super) thread_preview: String,
    pub(super) sender: String,
    pub(super) sender_id: String,
    pub(super) utd_session_id: String,
    /// Label of the help button on an undecryptable message. Empty means no button.
    pub(super) utd_help: String,
    pub(super) event_id: String,
    /// The SDK can change it later, once one of the sender's devices becomes known.
    pub(super) trust: Trust,
    /// A vote or an end changes no other field. The row needs this one to notice it.
    pub(super) poll: Option<PollData>,
    /// The message a state line pinned or unpinned.
    pub(super) state_target: String,
}

impl RowContent {
    /// `update` compares two hashes. No copy of the strings is kept.
    pub(super) fn hash_value(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.hash(&mut hasher);
        hasher.finish()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct RowData {
    pub(super) content: RowContent,
    pub(super) room_event_class: u8,
    pub(super) location_uri: String,
    pub(super) send_failure: SendFailure,
    pub(super) aux_send: AuxSend,
    /// Media echo progress, which stays out of `RowContent` so a tick doesn't render the row again.
    pub(super) upload_permille: i32,
    pub(super) timestamp: String,
    pub(super) relative_age: String,
    pub(super) subject: String,
    pub(super) subject_id: String,
    /// A stable vote or end, which the timeline passes to its poll.
    pub(super) poll_relation: Option<PollRelation>,
    pub(super) sticker: bool,
    pub(super) can_delete: bool,
    pub(super) can_edit: bool,
    pub(super) thread_updated: String,
    pub(super) markup: MarkupSource,
    /// Message content, for a preview that came with it (MSC4095).
    pub(super) content_json: Option<std::sync::Arc<serde_json::Value>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) enum MarkupSource {
    #[default]
    None,
    Plain,
    Html(String),
    /// A plain lead without a link, then the caption, from its HTML if it has one.
    Attachment {
        lead: String,
        html: Option<String>,
    },
}

/// `collapse_room_events` folds a state line into the room-events summary. `now_ms` is the
/// time for the relative age.
pub(super) fn row_data(item: &TimelineItem, collapse_room_events: bool, now_ms: u64) -> RowData {
    if let Some(event) = item.as_event() {
        event_row(event, collapse_room_events, now_ms)
    } else if let Some(virtual_item) = item.as_virtual() {
        let (kind, text) = virtual_row(virtual_item);
        RowData {
            content: RowContent {
                kind,
                ..RowContent::default()
            },
            timestamp: text.unwrap_or_default(),
            ..RowData::default()
        }
    } else {
        RowData {
            content: RowContent {
                kind: ItemKind::Other,
                ..RowContent::default()
            },
            ..RowData::default()
        }
    }
}

fn event_row(event: &EventTimelineItem, collapse_room_events: bool, now_ms: u64) -> RowData {
    let sender = crate::matrix::sender_name(event);
    let content = event.content();
    let stable = super::stable_poll::of_event(event);
    let (classified, body) = match &stable {
        Some(super::stable_poll::StableEvent::Start(poll)) if !poll.question.is_empty() => {
            (ItemKind::Poll, poll.question.clone())
        }
        Some(super::stable_poll::StableEvent::Start(_)) => {
            (ItemKind::Poll, gettextrs::gettext("Poll"))
        }
        // A vote or an end is part of its poll, never a row of its own.
        Some(super::stable_poll::StableEvent::Relation(_)) => (ItemKind::Other, String::new()),
        None => classify_content(content, &sender),
    };
    let body = match classified {
        ItemKind::Redacted => super::redaction::deleted_line_of(event).unwrap_or(body),
        _ => body,
    };
    let kind = collapse_kind(classified, collapse_room_events);
    let ts_ms = u64::from(event.timestamp().0);
    // The user the line is about. A state row shows their avatar, which opens the profile.
    let subject = membership_subject_of(content);
    let (subject, subject_id) = state_subject(
        subject
            .as_ref()
            .map(|(name, id)| (name.as_str(), id.as_str())),
        &sender,
        event.sender().as_str(),
    );
    let mut data = RowData {
        content: RowContent {
            kind,
            send_status: classify_send_state(event.send_state()),
            is_own: event.is_own(),
            highlighted: event.is_highlighted(),
            timestamp_ms: ts_ms,
            body,
            sender,
            sender_id: event.sender().to_string(),
            event_id: event
                .event_id()
                .map(ToString::to_string)
                .unwrap_or_default(),
            poll: match &stable {
                Some(super::stable_poll::StableEvent::Start(poll)) => Some(poll.clone()),
                _ => poll_data(event),
            },
            trust: trust_of(event),
            state_target: super::state_line::state_line(content, "")
                .and_then(|line| line.target)
                .unwrap_or_default(),
            ..RowContent::default()
        },
        room_event_class: room_event_class(content),
        location_uri: location_uri(content),
        send_failure: classify_send_failure(event.send_state()),
        aux_send: classify_aux_send(event.edit_send_state(), event.redaction_send_state()),
        upload_permille: super::upload::upload_permille(event.send_state()),
        timestamp: format_time(event.timestamp()),
        relative_age: crate::support::time::relative_age(crate::support::time::age_ms(
            now_ms, ts_ms,
        )),
        subject,
        subject_id,
        // A sticker shows only its image. The body keeps the shortcode for notifications, reply
        // quotes and failed loads.
        sticker: content.as_sticker().is_some(),
        poll_relation: match stable {
            Some(super::stable_poll::StableEvent::Relation(relation)) => Some(relation),
            _ => None,
        },
        ..RowData::default()
    };
    if kind == ItemKind::UnableToDecrypt {
        data.content.utd_session_id = utd_session_id(content).unwrap_or_default();
        data.content.utd_help = utd_help(content);
    }
    if kind == ItemKind::Message {
        message_row(&mut data, event);
    }
    data
}

fn message_row(data: &mut RowData, event: &EventTimelineItem) {
    data.content_json = event
        .latest_json()
        .and_then(|raw| raw.get_field::<serde_json::Value>("content").ok().flatten())
        // The newest JSON of an edited message is the edit. Its new content is what counts.
        .map(|content| match content.get("m.new_content") {
            Some(new) => new.clone(),
            None => content,
        })
        .filter(|content| content.get("com.beeper.linkpreviews").is_some())
        .map(std::sync::Arc::new);
    let content = event.content();
    if let Some(message) = content.as_message() {
        data.content.edited = message.is_edited();
        if message.is_edited() {
            data.content.edited_ms = edit_timestamp_ms(event).unwrap_or(0);
        }
        data.markup = match (message_html(message), attachment_line(message)) {
            (Some(html), _) => MarkupSource::Html(html),
            (None, Some((lead, html))) => MarkupSource::Attachment { lead, html },
            (None, None) => MarkupSource::Plain,
        };
    }
    data.content.reply_quote = reply_quote(content).unwrap_or_default();
    if let Some(details) = content.in_reply_to() {
        data.content.reply_to_id = details.event_id.to_string();
    }
    data.can_delete = event.is_own();
    // The SDK allows editing media, but a text edit replaces the whole message with text.
    data.can_edit = event.is_own()
        && event.is_editable()
        && content.as_message().is_some_and(|message| {
            matches!(
                message.msgtype(),
                MessageType::Text(_) | MessageType::Emote(_)
            )
        });
    if let Some(summary) = content.thread_summary() {
        data.content.reply_count = summary.num_replies;
        if let TimelineDetails::Ready(latest) = &summary.latest_event {
            data.content.thread_preview = crate::matrix::sender_preview(
                &latest.content,
                &crate::matrix::profile_sender_name(&latest.sender_profile, &latest.sender),
            );
            data.thread_updated = format_time(latest.timestamp);
        }
    }
}

/// `None` for any other event, or for a poll with no event ID yet. A stable poll has no votes
/// here; [`super::stable_poll::tally`] adds them.
pub(super) fn poll_data(event: &EventTimelineItem) -> Option<PollData> {
    if let Some(super::stable_poll::StableEvent::Start(poll)) = super::stable_poll::of_event(event)
    {
        return Some(poll);
    }
    let event_id = event.event_id()?.to_string();
    let TimelineItemContent::MsgLike(msglike) = event.content() else {
        return None;
    };
    let MsgLikeKind::Poll(state) = &msglike.kind else {
        return None;
    };
    let results = state.results();
    let end_ms = results.end_time.map_or(0, |ts| u64::from(ts.0));
    let answers = results
        .answers
        .iter()
        .map(|answer| PollAnswer {
            voters: results
                .votes
                .get(&answer.id)
                .map(|voters| voters.iter().map(ToString::to_string).collect())
                .unwrap_or_default(),
            id: answer.id.clone(),
            text: answer.text.clone(),
        })
        .collect();
    Some(PollData {
        event_id,
        sender_id: event.sender().to_string(),
        question: results.question,
        ended: results.end_time.is_some(),
        end_ms,
        start_ms: u64::from(event.timestamp().0),
        undisclosed: results.kind == matrix_sdk::ruma::events::poll::start::PollKind::Undisclosed,
        max_selections: results.max_selections.max(1),
        answers,
        stable: false,
        encrypted: event.encryption_info().is_some(),
    })
}

// From `latest_edit_json`. `None` if there is no edit.
fn edit_timestamp_ms(event: &EventTimelineItem) -> Option<u64> {
    use matrix_sdk::ruma::MilliSecondsSinceUnixEpoch;
    let ts = event
        .latest_edit_json()?
        .get_field::<MilliSecondsSinceUnixEpoch>("origin_server_ts")
        .ok()??;
    Some(u64::from(ts.0))
}

/// The read marker becomes the "New messages" line, and the timeline start says nothing is
/// earlier.
pub(super) fn virtual_row(virtual_item: &VirtualTimelineItem) -> (ItemKind, Option<String>) {
    match virtual_item {
        VirtualTimelineItem::DateDivider(ts) => (ItemKind::DateDivider, Some(format_date(*ts))),
        VirtualTimelineItem::TimelineStart => (
            ItemKind::TimelineStart,
            Some(gettextrs::gettext("Beginning of the conversation")),
        ),
        VirtualTimelineItem::ReadMarker => (
            ItemKind::UnreadDivider,
            Some(gettextrs::gettext("New messages")),
        ),
    }
}
