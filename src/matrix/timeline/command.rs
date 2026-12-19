//! Commands from the GTK side to the task that owns a timeline, each served in one place.

use std::path::PathBuf;

use matrix_sdk::room::edit::EditedContent;
use matrix_sdk::ruma::api::client::receipt::create_receipt::v3::ReceiptType;
use matrix_sdk::ruma::events::poll::start::PollKind;
use matrix_sdk::ruma::events::sticker::StickerEventContent;
use matrix_sdk::ruma::OwnedEventId;
use matrix_sdk_ui::timeline::TimelineEventItemId;
use matrix_sdk_ui::Timeline;
use tokio::sync::mpsc::UnboundedSender;

use super::send::{
    discard_send, edit_content, emote_with_mentions, end_poll, is_action_item,
    markdown_with_mentions, reply, retry_send, send_attachment, send_formatted, send_location,
    send_poll, send_poll_response, send_sticker, send_voice, sent,
};
use super::{parse_event_id, TimelineStatus, PAGE_BUDGET, PAGE_SIZE};
use crate::logging::warn_err;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReplyBody {
    Markdown(String),
    Emote(String),
    Plain(String),
    /// An explicit HTML body (`/html`, `/spoiler`). `emote` sends it as `m.emote`.
    Html {
        plain: String,
        html: String,
        emote: bool,
    },
}

#[derive(Debug)]
pub(crate) enum TimelineCommand {
    Paginate,
    PaginateForward,
    Send(String),
    Emote(String),
    /// `emote` sends it as `m.emote` instead of `m.text`.
    SendHtml {
        plain: String,
        html: String,
        emote: bool,
    },
    SendPlain(String),
    Reply(OwnedEventId, ReplyBody, bool),
    /// The caption doubles as alt text. A set `in_reply_to` makes it a reply.
    SendAttachment {
        path: PathBuf,
        mime: String,
        caption: Option<String>,
        in_reply_to: Option<OwnedEventId>,
        clean: bool,
    },
    /// MSC3245 voice message. The private file at `path` is removed after the read; `waveform`
    /// holds values in 0..1.
    SendVoice {
        path: PathBuf,
        length: std::time::Duration,
        waveform: Vec<f32>,
        in_reply_to: Option<OwnedEventId>,
    },
    SendSticker(Box<StickerEventContent>),
    /// Retry decrypting these megolm sessions after keys arrive. Matrix has no key request API.
    RetryDecryption(Vec<String>),
    /// The send queue sends in order, and a wedged request blocks the rest. Restarting the queue
    /// clears no wedge.
    RetrySend(TimelineEventItemId),
    DiscardSend(TimelineEventItemId),
    Typing(bool),
    /// Sends the receipt and the fully-read marker, which moves the "New messages" line. `public`
    /// false sends `m.read.private`. `stamp` comes back in [`TimelineStatus::Receipt`].
    MarkRead {
        public: bool,
        stamp: u64,
    },
    /// The fully-read marker stays. The "New messages" line keeps messages that arrive while the
    /// room is open.
    SendReadReceipt {
        public: bool,
        stamp: u64,
    },
    ToggleReaction(TimelineEventItemId, String),
    Edit(TimelineEventItemId, String),
    Redact {
        id: TimelineEventItemId,
        reason: Option<String>,
    },
    /// `stable` is true if the start was a stable `m.poll.start`.
    SendPollResponse {
        poll_id: String,
        answers: Vec<String>,
        stable: bool,
    },
    SendPoll {
        question: String,
        answers: Vec<String>,
        kind: PollKind,
        max_selections: u8,
    },
    /// No further votes count after this. `stable` is the same flag as in `SendPollResponse`.
    EndPoll {
        poll_id: String,
        stable: bool,
    },
    Pin(String),
    /// Moves the fully-read marker to the message before this event (MSC2867).
    MarkUnreadFrom(String),
    Report {
        event_id: String,
        reason: Option<String>,
    },
    SendLocation {
        geo_uri: String,
        in_reply_to: Option<OwnedEventId>,
    },
    /// Oldest first. The timeline lives in the task, so the answer comes back on a one-shot
    /// channel.
    EditHistory {
        id: TimelineEventItemId,
        reply: tokio::sync::oneshot::Sender<Vec<EditRevision>>,
    },
    /// Votes and ends of a stable poll from `/relations`. Runs in its own task and doesn't block a
    /// send.
    PollRelations {
        poll_id: OwnedEventId,
        reply: tokio::sync::oneshot::Sender<Vec<super::FetchedRelation>>,
    },
    /// The nearest shown event at or before the fully-read marker, or the user's latest
    /// receipt in a room with no marker.
    FullyRead {
        reply: tokio::sync::oneshot::Sender<Option<String>>,
    },
}

impl TimelineCommand {
    /// True for commands the user asked for. The view reports a user command that can't be sent.
    /// It sends the other commands itself (typing, receipts, loads, reads).
    pub(crate) fn asked_by_user(&self) -> bool {
        !matches!(
            self,
            Self::Paginate
                | Self::PaginateForward
                | Self::Typing(_)
                | Self::MarkRead { .. }
                | Self::SendReadReceipt { .. }
                | Self::RetryDecryption(_)
                | Self::EditHistory { .. }
                | Self::PollRelations { .. }
                | Self::FullyRead { .. }
        )
    }
}

impl TimelineCommand {
    pub(crate) fn posts_message(&self) -> bool {
        matches!(
            self,
            Self::Send(_)
                | Self::Emote(_)
                | Self::SendHtml { .. }
                | Self::SendPlain(_)
                | Self::Reply { .. }
                | Self::SendAttachment { .. }
                | Self::SendVoice { .. }
                | Self::SendSticker { .. }
                | Self::SendPoll { .. }
                | Self::SendLocation { .. }
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FailedAction {
    React,
    Edit,
    Delete,
    Pin,
    MarkUnread,
    Report,
    Send,
    Attachment,
    Voice,
    Sticker,
    Retry,
    Discard,
}

fn report_status<T, E: Into<super::send::Failure>>(
    status_tx: &UnboundedSender<TimelineStatus>,
    action: FailedAction,
    result: Result<T, E>,
) {
    report_unsent(status_tx, action, result, None);
}

// The error text names a code, never a message body.
fn report_unsent<T, E: Into<super::send::Failure>>(
    status_tx: &UnboundedSender<TimelineStatus>,
    action: FailedAction,
    result: Result<T, E>,
    unsent: Option<String>,
) {
    if let Err(error) = result {
        let super::send::Failure { text, reason } = error.into();
        tracing::warn!(error = %text, ?action, "action failed");
        let _ = status_tx.send(TimelineStatus::ActionFailed {
            action,
            error: text,
            reason,
            unsent,
        });
    }
}

// The composer text of a message, as typed.
fn unsent_text(command: &TimelineCommand) -> Option<String> {
    match command {
        TimelineCommand::Send(text)
        | TimelineCommand::Reply(_, ReplyBody::Markdown(text) | ReplyBody::Plain(text), _) => {
            // A sent "/x" was typed as "//x", which the composer reads as text.
            let escape = if text.starts_with('/') { "/" } else { "" };
            Some(format!("{escape}{text}"))
        }
        TimelineCommand::Emote(text) | TimelineCommand::Reply(_, ReplyBody::Emote(text), _) => {
            Some(format!("/me {text}"))
        }
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EditRevision {
    pub body: String,
    /// Send time in ms; `None` for a local echo, which has no timestamp.
    pub ms: Option<u64>,
}

pub(super) async fn handle_command(
    timeline: &Timeline,
    command: TimelineCommand,
    status_tx: &UnboundedSender<TimelineStatus>,
    repaired: &mut bool,
) {
    let Some(command) = handle_send(timeline, command, status_tx).await else {
        return;
    };
    match command {
        TimelineCommand::Paginate | TimelineCommand::PaginateForward => {
            page(timeline, &command, status_tx, repaired).await;
        }
        TimelineCommand::RetryDecryption(session_ids) => {
            timeline.retry_decryption(session_ids).await;
        }
        TimelineCommand::RetrySend(id) => {
            report_status(
                status_tx,
                FailedAction::Retry,
                retry_send(timeline, &id).await,
            );
        }
        TimelineCommand::DiscardSend(id) => {
            report_status(
                status_tx,
                FailedAction::Discard,
                discard_send(timeline, &id).await,
            );
        }
        TimelineCommand::Typing(typing) => warn_err(
            "failed to send typing notice",
            timeline.room().typing_notice(typing).await,
        ),
        TimelineCommand::MarkRead { public, stamp } => {
            let result = mark_read(timeline, public).await;
            let sent = result.is_ok();
            warn_err("failed to mark room read", result);
            let _ = status_tx.send(TimelineStatus::Receipt { stamp, sent });
        }
        TimelineCommand::SendReadReceipt { public, stamp } => {
            let result = timeline.mark_as_read(read_receipt(public)).await;
            let sent = result.is_ok();
            warn_err("failed to send read receipt", result);
            let _ = status_tx.send(TimelineStatus::Receipt { stamp, sent });
        }
        TimelineCommand::ToggleReaction(id, key) => report_status(
            status_tx,
            FailedAction::React,
            timeline.toggle_reaction(&id, &key).await,
        ),
        TimelineCommand::Edit(id, body) => {
            // The message keeps its type. An action stays an action.
            let action = is_action_item(timeline, &id).await;
            let content = EditedContent::RoomMessage(edit_content(body, action));
            report_status(
                status_tx,
                FailedAction::Edit,
                timeline.edit(&id, content).await,
            );
        }
        TimelineCommand::Redact { id, reason } => report_status(
            status_tx,
            FailedAction::Delete,
            timeline.redact(&id, reason.as_deref()).await,
        ),
        TimelineCommand::Pin(event_id) => pin(timeline, event_id, status_tx).await,
        TimelineCommand::MarkUnreadFrom(event_id) => {
            let result = mark_unread_from(timeline, event_id).await;
            report_status(status_tx, FailedAction::MarkUnread, result);
        }
        TimelineCommand::Report { event_id, reason } => {
            report(timeline, event_id, reason, status_tx).await;
        }
        TimelineCommand::EditHistory { id, reply } => {
            let _ = reply.send(edit_revisions(timeline, &id).await);
        }
        TimelineCommand::FullyRead { reply } => {
            let _ = reply.send(timeline.fully_read_event_id().map(|id| id.to_string()));
        }
        TimelineCommand::PollRelations { poll_id, reply } => {
            let room = timeline.room().clone();
            crate::support::runtime::spawn_detached(async move {
                let _ = reply.send(super::poll_relations::fetch(&room, poll_id).await);
            });
        }
        // `handle_send` took every command that sends an event. They are named here so a new
        // command that neither match serves doesn't compile.
        TimelineCommand::Send(_)
        | TimelineCommand::Emote(_)
        | TimelineCommand::SendHtml { .. }
        | TimelineCommand::SendPlain(_)
        | TimelineCommand::Reply(..)
        | TimelineCommand::SendAttachment { .. }
        | TimelineCommand::SendVoice { .. }
        | TimelineCommand::SendSticker(_)
        | TimelineCommand::SendPollResponse { .. }
        | TimelineCommand::SendPoll { .. }
        | TimelineCommand::EndPoll { .. }
        | TimelineCommand::SendLocation { .. } => {
            tracing::error!("command that sends event reached second match");
        }
    }
}

async fn handle_send(
    timeline: &Timeline,
    command: TimelineCommand,
    status_tx: &UnboundedSender<TimelineStatus>,
) -> Option<TimelineCommand> {
    let unsent = unsent_text(&command);
    let (action, result) = match command {
        TimelineCommand::Send(body) => {
            // Markdown (with plain fallback) + MSC3952 mentions.
            let content = markdown_with_mentions(body).into();
            (FailedAction::Send, sent(timeline.send(content).await))
        }
        TimelineCommand::Emote(body) => {
            let content = emote_with_mentions(body).into();
            (FailedAction::Send, sent(timeline.send(content).await))
        }
        TimelineCommand::SendHtml { plain, html, emote } => (
            FailedAction::Send,
            send_formatted(timeline, plain, html, emote).await,
        ),
        TimelineCommand::SendPlain(body) => (
            FailedAction::Send,
            send_formatted(timeline, body, String::new(), false).await,
        ),
        TimelineCommand::Reply(in_reply_to, body, mention) => (
            FailedAction::Send,
            reply(timeline, in_reply_to, body, mention).await,
        ),
        TimelineCommand::SendSticker(content) => (
            FailedAction::Sticker,
            send_sticker(timeline, *content).await,
        ),
        TimelineCommand::SendAttachment {
            path,
            mime,
            caption,
            in_reply_to,
            clean,
        } => (
            FailedAction::Attachment,
            send_attachment(timeline, path, mime, caption, in_reply_to, clean).await,
        ),
        TimelineCommand::SendVoice {
            path,
            length,
            waveform,
            in_reply_to,
        } => (
            FailedAction::Voice,
            send_voice(timeline, path, length, waveform, in_reply_to).await,
        ),
        TimelineCommand::SendPollResponse {
            poll_id,
            answers,
            stable,
        } => (
            FailedAction::Send,
            send_poll_response(timeline, poll_id, answers, stable).await,
        ),
        TimelineCommand::SendPoll {
            question,
            answers,
            kind,
            max_selections,
        } => (
            FailedAction::Send,
            send_poll(timeline, &question, &answers, kind, max_selections).await,
        ),
        TimelineCommand::EndPoll { poll_id, stable } => (
            FailedAction::Send,
            end_poll(timeline, poll_id, stable).await,
        ),
        TimelineCommand::SendLocation {
            geo_uri,
            in_reply_to,
        } => (
            FailedAction::Send,
            send_location(timeline, geo_uri, in_reply_to).await,
        ),
        other => return Some(other),
    };
    report_unsent(status_tx, action, result, unsent);
    None
}

/// Reads the SDK cache, no request. An event with no edit gives one revision.
pub(super) async fn edit_revisions(
    timeline: &Timeline,
    id: &TimelineEventItemId,
) -> Vec<EditRevision> {
    let TimelineEventItemId::EventId(event_id) = id else {
        // A local echo has no event ID yet. It has no history either.
        return Vec::new();
    };
    // An action reads "* name action". A revision needs the sender's name.
    let sender = timeline
        .item_by_event_id(event_id)
        .await
        .map(|item| crate::matrix::sender_name(&item));
    match timeline.edit_revisions(event_id).await {
        Ok(revisions) => revisions
            .iter()
            .map(|revision| EditRevision {
                body: match &sender {
                    Some(sender) => crate::matrix::sender_preview(&revision.content, sender),
                    None => crate::matrix::content_preview(&revision.content),
                },
                ms: revision.timestamp.map(|at| u64::from(at.get())),
            })
            .collect(),
        Err(error) => {
            tracing::warn!(%error, "failed to read message revisions");
            Vec::new()
        }
    }
}

/// Load one more page, past the skip-window calls that add nothing. See `paginate_to`.
pub(super) async fn paginate(
    timeline: &Timeline,
    status_tx: &UnboundedSender<TimelineStatus>,
    repaired: &mut bool,
) {
    let current = timeline.items().await.len();
    let _ = status_tx.send(TimelineStatus::Loading);
    let run = crate::matrix::cache_repair::paginate_repairing(
        timeline,
        current + PAGE_SIZE as usize,
        PAGE_BUDGET,
        repaired,
        status_tx,
    )
    .await;
    let _ = status_tx.send(TimelineStatus::Idle);
    tracing::debug!(
        reached_start = run.reached_start,
        pages = run.pages,
        "back-pagination done"
    );
}

async fn page(
    timeline: &Timeline,
    command: &TimelineCommand,
    status_tx: &UnboundedSender<TimelineStatus>,
    repaired: &mut bool,
) {
    if matches!(command, TimelineCommand::PaginateForward) {
        paginate_forward(timeline, status_tx).await;
    } else {
        paginate(timeline, status_tx, repaired).await;
    }
}

/// The live timeline holds the newest message. It reaches the end at once.
pub(super) async fn paginate_forward(
    timeline: &Timeline,
    status_tx: &UnboundedSender<TimelineStatus>,
) {
    let _ = status_tx.send(TimelineStatus::LoadingNewer);
    match timeline.paginate_forwards(PAGE_SIZE).await {
        Ok(true) => {
            let _ = status_tx.send(TimelineStatus::ReachedEnd);
        }
        Ok(false) => {}
        Err(error) => tracing::warn!(%error, "forward pagination failed"),
    }
    let _ = status_tx.send(TimelineStatus::Idle);
}

// A private receipt still moves the read state on each of the user's devices.
fn read_receipt(public: bool) -> ReceiptType {
    if public {
        ReceiptType::Read
    } else {
        ReceiptType::ReadPrivate
    }
}

/// Sends the receipt and the fully-read marker. The one rule for a room read, shared by the
/// timeline, the roster and notifications. A thread moves only its own receipt: the room's marker
/// isn't among its events and the SDK can't keep it forward.
pub(crate) async fn mark_read(timeline: &Timeline, public: bool) -> Result<(), matrix_sdk::Error> {
    timeline.mark_as_read(read_receipt(public)).await?;
    if !timeline.is_threaded() {
        timeline.mark_as_read(ReceiptType::FullyRead).await?;
    }
    Ok(())
}

// Where `target` is among `events`, in timeline order.
#[derive(Debug, PartialEq, Eq)]
enum Before<'a> {
    Event(&'a matrix_sdk::ruma::OwnedEventId),
    First,
    Absent,
}

fn event_before<'a>(
    events: &'a [matrix_sdk::ruma::OwnedEventId],
    target: &matrix_sdk::ruma::EventId,
) -> Before<'a> {
    match events.iter().position(|id| id == target) {
        None => Before::Absent,
        Some(0) => Before::First,
        Some(at) => events.get(at - 1).map_or(Before::First, Before::Event),
    }
}

// The fully-read marker goes to the message before `event_id` and the room gets the unread mark.
// The first loaded message moves no marker.
async fn mark_unread_from(
    timeline: &Timeline,
    event_id: String,
) -> Result<(), super::send::Failure> {
    use matrix_sdk::ruma::events::receipt::ReceiptThread;
    let target = parse_event_id(event_id, "mark unread")?;
    let events: Vec<_> = timeline
        .items()
        .await
        .iter()
        .filter_map(|item| item.as_event())
        .filter_map(|event| event.event_id().map(ToOwned::to_owned))
        .collect();
    let before = match event_before(&events, &target) {
        Before::Absent => return Err(super::send::Failure::text("the message is not in the log")),
        Before::First => None,
        Before::Event(before) => Some(before),
    };
    let room = timeline.room();
    if let Some(before) = before {
        room.send_single_receipt(
            ReceiptType::FullyRead,
            ReceiptThread::Unthreaded,
            before.clone(),
        )
        .await?;
    }
    // The receipt above clears the mark, and `set_unread_flag` reads a state the sync hasn't
    // changed yet. The mark therefore goes as account data.
    let user = room
        .client()
        .user_id()
        .ok_or_else(|| super::send::Failure::text("no user"))?
        .to_owned();
    let content = matrix_sdk::ruma::events::marked_unread::MarkedUnreadEventContent::new(true);
    let request = matrix_sdk::ruma::api::client::config::set_room_account_data::v3::Request::new(
        user,
        room.room_id().to_owned(),
        &content,
    )
    .map_err(|error| super::send::Failure::text(error.to_string()))?;
    room.client().send(request).await?;
    Ok(())
}

async fn pin(timeline: &Timeline, event_id: String, status_tx: &UnboundedSender<TimelineStatus>) {
    let result = match parse_event_id(event_id, "pin") {
        Ok(id) => crate::matrix::pinned::pin_last(timeline.room(), id.as_str()).await,
        Err(failure) => Err(failure),
    };
    report_status(status_tx, FailedAction::Pin, result);
}

async fn report(
    timeline: &Timeline,
    event_id: String,
    reason: Option<String>,
    status_tx: &UnboundedSender<TimelineStatus>,
) {
    let result = match parse_event_id(event_id, "report") {
        Ok(id) => timeline
            .room()
            .report_content(id, reason)
            .await
            .map_err(super::send::Failure::from),
        Err(failure) => Err(failure),
    };
    report_status(status_tx, FailedAction::Report, result);
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::api::client::receipt::create_receipt::v3::ReceiptType;

    #[test]
    fn returned_slash_text_stays_text() {
        let send = super::TimelineCommand::Send("/x".to_owned());
        assert_eq!(super::unsent_text(&send).as_deref(), Some("//x"));
    }

    use super::read_receipt;

    #[test]
    fn marker_goes_to_message_before() {
        use super::Before;
        use matrix_sdk::ruma::{owned_event_id, OwnedEventId};
        let events: Vec<OwnedEventId> = vec![
            owned_event_id!("$a:h"),
            owned_event_id!("$b:h"),
            owned_event_id!("$c:h"),
        ];
        assert_eq!(
            super::event_before(&events, &events[2]),
            Before::Event(&events[1])
        );
        assert_eq!(super::event_before(&events, &events[0]), Before::First);
        let gone = owned_event_id!("$z:h");
        assert_eq!(super::event_before(&events, &gone), Before::Absent);
    }

    #[test]
    fn only_user_commands_stated() {
        use super::TimelineCommand;
        assert!(TimelineCommand::Send("hi".to_owned()).asked_by_user());
        assert!(TimelineCommand::Pin("$e".to_owned()).asked_by_user());
        assert!(!TimelineCommand::Typing(true).asked_by_user());
        assert!(!TimelineCommand::MarkRead {
            public: true,
            stamp: 0
        }
        .asked_by_user());
        assert!(!TimelineCommand::Paginate.asked_by_user());
        assert!(!TimelineCommand::PaginateForward.asked_by_user());
    }

    #[test]
    fn only_send_commands_post_messages() {
        use super::TimelineCommand;
        assert!(TimelineCommand::Send("hi".to_owned()).posts_message());
        assert!(TimelineCommand::Emote("waves".to_owned()).posts_message());
        assert!(TimelineCommand::SendPlain("hi".to_owned()).posts_message());
        assert!(!TimelineCommand::Paginate.posts_message());
        assert!(!TimelineCommand::PaginateForward.posts_message());
        assert!(!TimelineCommand::Typing(true).posts_message());
        assert!(!TimelineCommand::Pin("$e".to_owned()).posts_message());
    }

    #[test]
    fn receipts_off_sends_private() {
        assert_eq!(read_receipt(true), ReceiptType::Read);
        assert_eq!(read_receipt(false), ReceiptType::ReadPrivate);
    }
}
