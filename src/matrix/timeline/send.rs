use std::path::PathBuf;

use matrix_sdk::ruma::events::poll::end::PollEndEventContent;
use matrix_sdk::ruma::events::poll::response::{PollResponseEventContent, SelectionsContentBlock};
use matrix_sdk::ruma::events::poll::start::PollKind;
use matrix_sdk::ruma::events::poll::unstable_end::UnstablePollEndEventContent;
use matrix_sdk::ruma::events::poll::unstable_response::UnstablePollResponseEventContent;
use matrix_sdk::ruma::events::poll::unstable_start::{
    NewUnstablePollStartEventContent, UnstablePollAnswer, UnstablePollAnswers,
    UnstablePollStartContentBlock, UnstablePollStartEventContent,
};
use matrix_sdk::ruma::events::relation::{InReplyTo, Reply, Thread};
use matrix_sdk::ruma::events::room::message::Relation;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation;
use matrix_sdk::ruma::events::room::message::TextMessageEventContent;
use matrix_sdk::ruma::events::sticker::StickerEventContentWithoutRelation;
use matrix_sdk::ruma::events::AnyMessageLikeEventContent;
use matrix_sdk::ruma::events::Mentions;
use matrix_sdk::ruma::OwnedEventId;
use matrix_sdk_ui::timeline::{
    AttachmentConfig, AttachmentSource, EventSendState, EventTimelineItem, SendTarget,
    TimelineEventItemId,
};
use matrix_sdk_ui::Timeline;

use super::ReplyBody;
use crate::logging::warn_err;

pub(super) type Sent = Result<(), Failure>;

pub(crate) use crate::domain::error_text::Failure;

pub(super) fn sent<T, E: Into<Failure>>(result: Result<T, E>) -> Sent {
    result.map(drop).map_err(Into::into)
}

pub(crate) fn markdown_with_mentions(body: String) -> RoomMessageEventContent {
    let mentions = crate::matrix::mentions::parse_mentions(&body);
    RoomMessageEventContent::text_markdown(body).add_mentions(mentions)
}

pub(crate) fn emote_with_mentions(body: String) -> RoomMessageEventContent {
    let mentions = crate::matrix::mentions::parse_mentions(&body);
    RoomMessageEventContent::emote_markdown(body).add_mentions(mentions)
}

/// Reply typed in a notification. The send queue retries it, and an open conversation shows the
/// echo.
pub(super) async fn send_text(
    room: &matrix_sdk::Room,
    body: String,
) -> Result<matrix_sdk::send_queue::SendHandle, matrix_sdk::send_queue::RoomSendQueueError> {
    let content = AnyMessageLikeEventContent::RoomMessage(markdown_with_mentions(body));
    room.send_queue().send(content).await
}

/// A sent echo has no handle. Use the queue or a redaction instead.
async fn event_item(timeline: &Timeline, id: &TimelineEventItemId) -> Option<EventTimelineItem> {
    timeline
        .items()
        .await
        .iter()
        .filter_map(|item| item.as_event().cloned())
        .find(|event| &event.identifier() == id)
}

/// With `clean`, an image goes without metadata, sent from a copy that is removed afterwards.
pub(super) async fn send_attachment(
    timeline: &Timeline,
    path: PathBuf,
    mime: String,
    caption: Option<String>,
    in_reply_to: Option<OwnedEventId>,
    clean: bool,
) -> Sent {
    let copy = if clean && crate::support::image_metadata::cleans(&mime) {
        let source = path.clone();
        let copy = tokio::task::spawn_blocking(move || {
            crate::support::image_metadata::cleaned_copy(&source)
        })
        .await
        .ok()
        .flatten();
        match copy {
            Some(crate::support::image_metadata::Cleaning::Cleaned(path, mime)) => {
                Some((path, mime))
            }
            Some(crate::support::image_metadata::Cleaning::AsItIs) => None,
            // An image that failed to clean is not sent with its metadata.
            None => {
                return Err(Failure {
                    text: "the details of a picture were not removed".to_owned(),
                    reason: Some(crate::domain::error_text::Reason::PictureDetails),
                })
            }
        }
    } else {
        None
    };
    let (path, mime) = match &copy {
        Some((copy, mime)) => (copy.clone(), (*mime).to_owned()),
        None => (path, mime),
    };
    let held = copy.map(|(copy, _)| crate::support::image_metadata::Discard(copy));
    let result = send_file(timeline, path, mime, caption, in_reply_to).await;
    drop(held);
    result
}

fn caption_content(caption: Option<String>) -> (Option<TextMessageEventContent>, Option<Mentions>) {
    match caption.filter(|c| !c.is_empty()) {
        Some(text) => {
            let mentions = crate::matrix::mentions::parse_mentions(&text);
            (
                Some(TextMessageEventContent::markdown(text)),
                Some(mentions),
            )
        }
        None => (None, None),
    }
}

async fn send_file(
    timeline: &Timeline,
    path: PathBuf,
    mime: String,
    caption: Option<String>,
    in_reply_to: Option<OwnedEventId>,
) -> Sent {
    let mime: mime::Mime = mime.parse().unwrap_or(mime::APPLICATION_OCTET_STREAM);
    let (info, thumbnail) = {
        let (path, mime) = (path.clone(), mime.clone());
        tokio::task::spawn_blocking(move || super::attachment_info::describe(&path, &mime))
            .await
            .unwrap_or_default()
    };
    let (caption, mentions) = caption_content(caption);
    // The timeline's `AttachmentConfig` has public fields and no builder.
    let config = AttachmentConfig {
        caption,
        mentions,
        info,
        thumbnail,
        in_reply_to,
        ..AttachmentConfig::default()
    };
    sent(
        timeline
            .send_attachment(AttachmentSource::File(path), mime, config)
            .use_send_queue()
            .await,
    )
}

const VOICE_FILE_NAME: &str = "Voice message.ogg";

/// The SDK writes the MSC3245 voice mark and MSC1767 waveform from `AttachmentInfo::Voice`. The
/// file is removed once the queue has the message. A failed read or enqueue leaves it on disk.
pub(super) async fn send_voice(
    timeline: &Timeline,
    path: PathBuf,
    length: std::time::Duration,
    waveform: Vec<f32>,
    in_reply_to: Option<OwnedEventId>,
) -> Sent {
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|error| Failure::text(format!("the recording did not read: {error}")))?;
    let size = u64::try_from(bytes.len())
        .ok()
        .and_then(|len| matrix_sdk::ruma::UInt::try_from(len).ok());
    let info =
        matrix_sdk::attachment::AttachmentInfo::Voice(matrix_sdk::attachment::BaseAudioInfo {
            duration: Some(length),
            size,
            waveform: Some(waveform),
        });
    let config = AttachmentConfig {
        info: Some(info),
        in_reply_to,
        ..AttachmentConfig::default()
    };
    let source = AttachmentSource::Data {
        bytes,
        filename: VOICE_FILE_NAME.to_owned(),
    };
    let mime: mime::Mime = "audio/ogg"
        .parse()
        .unwrap_or(mime::APPLICATION_OCTET_STREAM);
    let result = sent(
        timeline
            .send_attachment(source, mime, config)
            .use_send_queue()
            .await,
    );
    settle_recording(&path, &result);
    result
}

/// Deletes the recording once the queue has its message (the queue keeps its own copy). On failure
/// the file stays and the view keeps it (`chat::voice`).
pub(super) fn settle_recording(path: &std::path::Path, result: &Sent) {
    if result.is_err() {
        tracing::warn!("voice message not sent; file kept");
        return;
    }
    warn_err(
        "failed to delete voice recording",
        crate::support::files::remove_if_present(path),
    );
}

/// Sends an explicit HTML body (`/spoiler`, `/rainbow`, `/html`). With empty `html`, it sends
/// plain text without Markdown parsing (`/plain`).
pub(super) async fn send_formatted(
    timeline: &Timeline,
    plain: String,
    html: String,
    emote: bool,
) -> Sent {
    sent(
        timeline
            .send(formatted_content(plain, html, emote).into())
            .await,
    )
}

fn formatted_content(plain: String, html: String, emote: bool) -> RoomMessageEventContent {
    if html.is_empty() {
        RoomMessageEventContent::text_plain(plain)
    } else if emote {
        RoomMessageEventContent::emote_html(plain, html)
    } else {
        RoomMessageEventContent::text_html(plain, html)
    }
}

pub(super) fn reply_content(body: ReplyBody) -> RoomMessageEventContentWithoutRelation {
    match body {
        ReplyBody::Markdown(text) => markdown_with_mentions(text),
        ReplyBody::Emote(text) => {
            let mentions = crate::matrix::mentions::parse_mentions(&text);
            RoomMessageEventContent::emote_markdown(text).add_mentions(mentions)
        }
        ReplyBody::Plain(text) => RoomMessageEventContent::text_plain(text),
        ReplyBody::Html { plain, html, emote } => formatted_content(plain, html, emote),
    }
    .into()
}

/// An `m.emote` stays an emote when edited. Everything else becomes text.
pub(super) fn edit_content(body: String, action: bool) -> RoomMessageEventContentWithoutRelation {
    reply_content(if action {
        ReplyBody::Emote(body)
    } else {
        ReplyBody::Markdown(body)
    })
}

pub(super) async fn is_action_item(timeline: &Timeline, id: &TimelineEventItemId) -> bool {
    timeline
        .items()
        .await
        .iter()
        .filter_map(|item| item.as_event())
        .find(|event| &event.identifier() == id)
        .is_some_and(|event| crate::matrix::is_action(event.content()))
}

/// Relation for a sticker replying to `reply`. It is a plain reply in the main timeline and a
/// reply inside `thread_root` in a thread view. `None` with no reply: the timeline adds the
/// thread relation itself.
pub(crate) fn sticker_relation(
    reply: Option<OwnedEventId>,
    thread_root: Option<OwnedEventId>,
) -> Option<Relation<StickerEventContentWithoutRelation>> {
    let reply = reply?;
    Some(match thread_root {
        Some(root) => Relation::Thread(Thread::reply(root, reply)),
        None => Relation::Reply(Reply::new(InReplyTo::new(reply))),
    })
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PollBuildError {
    EmptyQuestion,
    /// MSC3381 requires at least one non-empty answer.
    NoAnswers,
    TooManyAnswers,
}

/// Takes a question and 1 to 20 answers. Trims the text, drops blank answers and assigns ordinal
/// IDs.
pub(super) fn build_poll_content(
    question: &str,
    answers: &[String],
    kind: PollKind,
    max_selections: u8,
) -> Result<UnstablePollStartEventContent, PollBuildError> {
    use matrix_sdk::ruma::events::poll::start::PollAnswersError;

    let question = question.trim();
    if question.is_empty() {
        return Err(PollBuildError::EmptyQuestion);
    }
    let answers: Vec<UnstablePollAnswer> = answers
        .iter()
        .map(|answer| answer.trim())
        .filter(|answer| !answer.is_empty())
        .enumerate()
        .map(|(index, text)| UnstablePollAnswer::new(index.to_string(), text))
        .collect();
    let answers = UnstablePollAnswers::try_from(answers).map_err(|error| match error {
        PollAnswersError::TooManyValues => PollBuildError::TooManyAnswers,
        _ => PollBuildError::NoAnswers,
    })?;

    let mut block = UnstablePollStartContentBlock::new(question, answers);
    block.kind = kind;
    // Clamp to at least 1, as the spec requires. The UI already bounds it.
    block.max_selections = u32::from(max_selections.max(1)).into();
    Ok(UnstablePollStartEventContent::New(
        NewUnstablePollStartEventContent::new(block),
    ))
}

/// Without `mention`, the sender is not added to `m.mentions`, so the reply doesn't notify them.
pub(super) async fn reply(
    timeline: &Timeline,
    in_reply_to: OwnedEventId,
    body: ReplyBody,
    mention: bool,
) -> Sent {
    if mention {
        return sent(timeline.send_reply(reply_content(body), in_reply_to).await);
    }
    let reply = quiet_reply(in_reply_to, timeline.is_threaded());
    let content = timeline
        .room()
        .make_reply_event(reply_content(body), reply)
        .await?;
    sent(timeline.send(content.into()).await)
}

// Does not mention the sender. In a thread view the reply stays in the thread.
fn quiet_reply(event_id: OwnedEventId, threaded: bool) -> matrix_sdk::room::reply::Reply {
    use matrix_sdk::room::reply::{EnforceThread, Reply};
    use matrix_sdk::ruma::events::room::message::{AddMentions, ReplyWithinThread};
    Reply {
        event_id,
        enforce_thread: if threaded {
            EnforceThread::Threaded(ReplyWithinThread::Yes)
        } else {
            EnforceThread::MaybeThreaded
        },
        add_mentions: AddMentions::No,
    }
}

/// Re-enables the queue (a recoverable failure stops it) and unwedges this echo, or the failed
/// edit or redaction of a sent one.
pub(super) async fn retry_send(timeline: &Timeline, id: &TimelineEventItemId) -> Sent {
    super::finish_upload::repair_stored(timeline.room()).await;
    timeline.room().send_queue().set_enabled(true);
    for target in [SendTarget::Event, SendTarget::Edit, SendTarget::Redaction] {
        match timeline.retry_send(id, target).await {
            Ok(false) => {}
            // A Discard of the same echo ran first, so nothing is left to send.
            Err(matrix_sdk_ui::timeline::Error::EventNotInTimeline(_)) => return Ok(()),
            result => return sent(result),
        }
    }
    Ok(())
}

/// Aborts via the send handle: a redaction waits behind the same wedge. Use `redact` for a sent
/// echo.
pub(super) async fn discard_send(timeline: &Timeline, id: &TimelineEventItemId) -> Sent {
    // Redaction reason for a message that went out during the abort; `abort_with_reason` keeps it
    // with the pending redaction across a restart.
    let event = event_item(timeline, id).await;
    let unsent = event
        .as_ref()
        .and_then(EventTimelineItem::send_state)
        .is_some_and(|state| !matches!(state, EventSendState::Sent { .. }));
    if !unsent {
        // A sent message keeps its handle. Only its failed edit or deletion is dropped.
        for target in [SendTarget::Edit, SendTarget::Redaction] {
            if timeline.abort_send(id, target).await? {
                break;
            }
        }
        return Ok(());
    }
    discard_with(
        timeline,
        id,
        event.and_then(|event| event.local_echo_send_handle()),
    )
    .await
}

async fn discard_with(
    timeline: &Timeline,
    id: &TimelineEventItemId,
    handle: Option<matrix_sdk::send_queue::SendHandle>,
) -> Sent {
    let reason = discard_reason();
    if let Some(handle) = handle {
        // `false` means the message went in the meantime, so it gets redacted.
        if handle.abort_with_reason(Some(reason.clone())).await? {
            return Ok(());
        }
    }
    sent(timeline.redact(id, Some(&reason)).await)
}

fn discard_reason() -> String {
    gettextrs::gettext("The sender discarded this message before it was sent")
}

pub(super) async fn send_sticker(
    timeline: &Timeline,
    content: matrix_sdk::ruma::events::sticker::StickerEventContent,
) -> Sent {
    sent(
        timeline
            .send(AnyMessageLikeEventContent::Sticker(content))
            .await,
    )
}

/// A stable poll start takes a stable `m.poll.response`. The tally of a stable poll ignores
/// unstable votes.
pub(crate) fn poll_response_content(
    poll_id: OwnedEventId,
    answers: Vec<String>,
    stable: bool,
) -> AnyMessageLikeEventContent {
    if stable {
        AnyMessageLikeEventContent::PollResponse(PollResponseEventContent::new(
            SelectionsContentBlock::from(answers),
            poll_id,
        ))
    } else {
        AnyMessageLikeEventContent::UnstablePollResponse(UnstablePollResponseEventContent::new(
            answers, poll_id,
        ))
    }
}

pub(crate) fn poll_end_content(poll_id: OwnedEventId, stable: bool) -> AnyMessageLikeEventContent {
    let text = gettextrs::gettext("The poll has ended.");
    if stable {
        AnyMessageLikeEventContent::PollEnd(PollEndEventContent::with_plain_text(text, poll_id))
    } else {
        AnyMessageLikeEventContent::UnstablePollEnd(UnstablePollEndEventContent::new(text, poll_id))
    }
}

pub(super) async fn send_poll_response(
    timeline: &Timeline,
    poll_id: String,
    answers: Vec<String>,
    stable: bool,
) -> Sent {
    let poll_id = super::parse_event_id(poll_id, "poll response")?;
    sent(
        timeline
            .send(poll_response_content(poll_id, answers, stable))
            .await,
    )
}

/// Sent through the timeline so the poll gets an immediate local echo.
pub(super) async fn send_poll(
    timeline: &Timeline,
    question: &str,
    answers: &[String],
    kind: PollKind,
    max_selections: u8,
) -> Sent {
    // The UI validates before it dispatches. An error is a second guard.
    let content = build_poll_content(question, answers, kind, max_selections)
        .map_err(|error| Failure::text(format!("the poll is not valid: {error:?}")))?;
    sent(
        timeline
            .send(AnyMessageLikeEventContent::UnstablePollStart(content))
            .await,
    )
}

pub(super) async fn end_poll(timeline: &Timeline, poll_id: String, stable: bool) -> Sent {
    let poll_id = super::parse_event_id(poll_id, "end poll")?;
    sent(timeline.send(poll_end_content(poll_id, stable)).await)
}

/// The body is the fallback for clients without maps and carries the `geo:` URI instead of
/// staying empty.
pub(super) async fn send_location(
    timeline: &Timeline,
    geo_uri: String,
    in_reply_to: Option<OwnedEventId>,
) -> Sent {
    let body = gettextrs::gettext("Location: {uri}").replace("{uri}", &geo_uri);
    sent(
        timeline
            .send_location(body, geo_uri, None, None, None, in_reply_to)
            .await,
    )
}

#[cfg(test)]
mod tests {
    // 500 polls 20 ms apart (ten seconds) keep a loaded machine from failing a correct test.
    const POLLS: usize = 500;

    use matrix_sdk::ruma::events::poll::start::PollKind;
    use matrix_sdk::ruma::events::poll::unstable_start::UnstablePollStartEventContent;

    #[test]
    fn emote_carries_mentions() {
        let content = super::emote_with_mentions(
            "waves at [Alice](https://matrix.to/#/@alice:example.org)".to_owned(),
        );
        assert!(matches!(
            content.msgtype,
            matrix_sdk::ruma::events::room::message::MessageType::Emote(_)
        ));
        let mentions = content.mentions.expect("mentions");
        assert!(mentions
            .user_ids
            .contains(matrix_sdk::ruma::user_id!("@alice:example.org")));
    }

    use super::{
        build_poll_content, caption_content, edit_content, poll_end_content, poll_response_content,
        reply_content, sticker_relation, PollBuildError,
    };
    use crate::matrix::ReplyBody;

    #[test]
    fn caption_takes_markdown_and_mentions() {
        let text = "**hi** [Alice](https://matrix.to/#/@alice:example.org)";
        let (caption, mentions) = caption_content(Some(text.to_owned()));
        let caption = caption.expect("a caption");
        assert_eq!(caption.body, text);
        let html = caption.formatted.expect("an HTML part").body;
        assert!(html.contains("<strong>hi</strong>"), "{html}");
        let mentions = mentions.expect("mentions");
        assert!(mentions
            .user_ids
            .iter()
            .any(|id| id == "@alice:example.org"));
    }

    #[test]
    fn plain_caption_has_no_html() {
        let (caption, _) = caption_content(Some("hello".to_owned()));
        assert!(caption.expect("a caption").formatted.is_none());
        assert!(caption_content(Some(String::new())).0.is_none());
        assert!(caption_content(None).0.is_none());
        assert!(caption_content(None).1.is_none());
    }

    #[test]
    fn quiet_reply_adds_no_mention() {
        use matrix_sdk::room::reply::EnforceThread;
        use matrix_sdk::ruma::events::room::message::{AddMentions, ReplyWithinThread};
        let id = matrix_sdk::ruma::owned_event_id!("$e:h");
        let main = super::quiet_reply(id.clone(), false);
        assert_eq!(main.event_id, id);
        assert!(matches!(main.add_mentions, AddMentions::No));
        assert!(matches!(main.enforce_thread, EnforceThread::MaybeThreaded));
        let thread = super::quiet_reply(id, true);
        assert!(matches!(thread.add_mentions, AddMentions::No));
        assert!(matches!(
            thread.enforce_thread,
            EnforceThread::Threaded(ReplyWithinThread::Yes)
        ));
    }
    use matrix_sdk::ruma::events::room::message::{MessageType, Relation};
    use matrix_sdk::ruma::owned_event_id;

    #[test]
    fn reply_content_follows_body_kind() {
        let emote = reply_content(ReplyBody::Emote("waves at @alice:example.org".to_owned()));
        assert!(matches!(emote.msgtype, MessageType::Emote(_)));
        let plain = reply_content(ReplyBody::Plain("*not bold*".to_owned()));
        assert!(matches!(&plain.msgtype, MessageType::Text(text) if text.formatted.is_none()));
        let html = reply_content(ReplyBody::Html {
            plain: "hi".to_owned(),
            html: "<b>hi</b>".to_owned(),
            emote: false,
        });
        assert!(matches!(&html.msgtype, MessageType::Text(text) if text.formatted.is_some()));
    }

    #[test]
    fn edit_of_action_builds_emote() {
        let action = edit_content("bows at @alice:example.org".to_owned(), true);
        assert!(matches!(action.msgtype, MessageType::Emote(_)));
        assert_eq!(action.msgtype.body(), "bows at @alice:example.org");
        let text = edit_content("**bows**".to_owned(), false);
        assert!(matches!(&text.msgtype, MessageType::Text(text) if text.formatted.is_some()));
    }

    #[test]
    fn sticker_relation_reply_or_thread() {
        let reply = owned_event_id!("$reply:example.org");
        let root = owned_event_id!("$root:example.org");
        assert!(sticker_relation(None, Some(root.clone())).is_none());
        assert!(matches!(
            sticker_relation(Some(reply.clone()), None),
            Some(Relation::Reply(r)) if r.in_reply_to.event_id == reply
        ));
        assert!(matches!(
            sticker_relation(Some(reply.clone()), Some(root.clone())),
            Some(Relation::Thread(t)) if t.event_id == root
                && t.in_reply_to.as_ref().is_some_and(|r| r.event_id == reply)
                && !t.is_falling_back
        ));
    }

    fn sent(
        content: &matrix_sdk::ruma::events::AnyMessageLikeEventContent,
    ) -> (String, serde_json::Value) {
        use matrix_sdk::ruma::events::MessageLikeEventContent;
        (
            content.event_type().to_string(),
            serde_json::to_value(content).unwrap(),
        )
    }

    #[test]
    fn stable_poll_gets_stable_vote() {
        let poll = owned_event_id!("$poll:example.org");
        let (kind, json) = sent(&poll_response_content(
            poll.clone(),
            answers(&["a", "b"]),
            true,
        ));
        assert_eq!(kind, "m.poll.response");
        assert_eq!(json["m.selections"], serde_json::json!(["a", "b"]));
        assert_eq!(json["m.relates_to"]["rel_type"], "m.reference");
        assert_eq!(json["m.relates_to"]["event_id"], "$poll:example.org");
        let (kind, json) = sent(&poll_response_content(poll, answers(&["a"]), false));
        assert_eq!(kind, "org.matrix.msc3381.poll.response");
        assert_eq!(
            json["org.matrix.msc3381.poll.response"]["answers"],
            serde_json::json!(["a"])
        );
    }

    #[test]
    fn stable_poll_gets_stable_end() {
        let poll = owned_event_id!("$poll:example.org");
        let (kind, json) = sent(&poll_end_content(poll.clone(), true));
        assert_eq!(kind, "m.poll.end");
        assert_eq!(json["m.relates_to"]["event_id"], "$poll:example.org");
        assert!(json["m.text"].is_array(), "text fallback present");
        let (kind, _) = sent(&poll_end_content(poll, false));
        assert_eq!(kind, "org.matrix.msc3381.poll.end");
    }

    fn answers(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|t| (*t).to_owned()).collect()
    }

    #[test]
    fn build_poll_rejects_empty_question() {
        assert_eq!(
            build_poll_content("   ", &answers(&["A", "B"]), PollKind::Disclosed, 1).unwrap_err(),
            PollBuildError::EmptyQuestion
        );
    }

    #[test]
    fn poll_rejects_blank_answers() {
        // Blank answers are dropped, leaving fewer than the 1-answer minimum.
        assert_eq!(
            build_poll_content("Q?", &answers(&["  ", "   "]), PollKind::Disclosed, 1).unwrap_err(),
            PollBuildError::NoAnswers
        );
    }

    #[test]
    fn poll_rejects_over_twenty() {
        let many: Vec<String> = (0..21).map(|i| format!("answer {i}")).collect();
        assert_eq!(
            build_poll_content("Q?", &many, PollKind::Disclosed, 1).unwrap_err(),
            PollBuildError::TooManyAnswers
        );
    }

    #[test]
    fn build_poll_accepts_twenty_answers() {
        let many: Vec<String> = (0..20).map(|i| format!("answer {i}")).collect();
        assert!(build_poll_content("Q?", &many, PollKind::Undisclosed, 1).is_ok());
    }

    #[test]
    fn poll_trims_question_answers() {
        let content = build_poll_content(
            "  Lunch?  ",
            &answers(&["Pizza", "  Tacos "]),
            PollKind::Undisclosed,
            2,
        )
        .expect("valid poll");
        let UnstablePollStartEventContent::New(new) = content else {
            panic!("expected a new poll start");
        };
        let block = new.poll_start;
        assert_eq!(block.question.text, "Lunch?");
        assert_eq!(block.kind, PollKind::Undisclosed);
        assert_eq!(u64::from(block.max_selections), 2);
        let listed: Vec<(&str, &str)> = block
            .answers
            .iter()
            .map(|a| (a.id.as_str(), a.text.as_str()))
            .collect();
        assert_eq!(listed, vec![("0", "Pizza"), ("1", "Tacos")]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn notification_reply_sent_to_room() {
        use matrix_sdk::ruma::{event_id, room_id};
        use matrix_sdk::test_utils::mocks::MatrixMockServer;

        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server.mock_room_state_encryption().plain().mount().await;
        server
            .mock_room_send()
            .body_matches_partial_json(serde_json::json!({
                "msgtype": "m.text",
                "body": "on my way",
            }))
            .ok(event_id!("$reply:localhost"))
            .mock_once()
            .mount()
            .await;
        let room = server
            .sync_joined_room(&client, room_id!("!r:localhost"))
            .await;

        super::send_text(&room, "on my way".to_owned())
            .await
            .expect("the reply is queued");

        for _ in 0..POLLS {
            let sent = server
                .server()
                .received_requests()
                .await
                .unwrap_or_default()
                .iter()
                .any(|request| request.url.path().contains("/send/m.room.message/"));
            if sent {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("the queue never sent the reply");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn lost_discard_race_redacts() {
        use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
        use matrix_sdk::ruma::{event_id, room_id};
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use matrix_sdk_ui::timeline::RoomExt as _;

        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server.mock_room_state_encryption().plain().mount().await;
        server
            .mock_room_send()
            .ok(event_id!("$went:localhost"))
            .mock_once()
            .mount()
            .await;
        server
            .mock_room_redact()
            .ok(event_id!("$redaction:localhost"))
            .mount()
            .await;
        let room = server
            .sync_joined_room(&client, room_id!("!d:localhost"))
            .await;
        let timeline = room.timeline().await.expect("a timeline");

        room.send_queue().set_enabled(false);
        timeline
            .send(RoomMessageEventContent::text_plain("oops").into())
            .await
            .expect("the message is queued");
        let echo = || async {
            timeline
                .items()
                .await
                .iter()
                .filter_map(|item| item.as_event().cloned())
                .find(matrix_sdk_ui::timeline::EventTimelineItem::is_local_echo)
        };
        let mut held = None;
        for _ in 0..POLLS {
            held = echo().await;
            if held.is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let held = held.expect("a local echo");
        let id = held.identifier();
        let handle = held.local_echo_send_handle();
        assert!(handle.is_some(), "echo has handle");

        room.send_queue().set_enabled(true);
        let mut went = false;
        for _ in 0..POLLS {
            if echo().await.is_some_and(|event| event.event_id().is_some()) {
                went = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert!(went, "the message went");

        super::discard_with(&timeline, &id, handle)
            .await
            .expect("the discard redacts");
        for _ in 0..POLLS {
            let redacted = server
                .server()
                .received_requests()
                .await
                .unwrap_or_default()
                .iter()
                .any(|request| request.url.path().contains("/redact/"));
            if redacted {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("the sent message was not redacted");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn voice_has_mark_and_waveform() {
        use matrix_sdk::ruma::{event_id, mxc_uri, room_id};
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use matrix_sdk_ui::timeline::RoomExt as _;

        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server.mock_room_state_encryption().plain().mount().await;
        server
            .mock_authenticated_media_config()
            .ok(matrix_sdk::ruma::uint!(10_000_000))
            .mount()
            .await;
        server
            .mock_upload()
            .ok(mxc_uri!("mxc://localhost/voice"))
            .mock_once()
            .mount()
            .await;
        server
            .mock_room_send()
            .ok(event_id!("$voice:localhost"))
            .mock_once()
            .mount()
            .await;
        let room = server
            .sync_joined_room(&client, room_id!("!v:localhost"))
            .await;
        let timeline = room.timeline().await.expect("a timeline");
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("rec.ogg");
        std::fs::write(&path, b"OggS fake").expect("write");

        super::send_voice(
            &timeline,
            path.clone(),
            std::time::Duration::from_secs(3),
            vec![0.0, 0.5, 1.0],
            None,
        )
        .await
        .expect("the voice message goes to the queue");

        assert!(!path.exists(), "file removed");
        for _ in 0..POLLS {
            let requests = server
                .server()
                .received_requests()
                .await
                .unwrap_or_default();
            let sent = requests
                .iter()
                .find(|request| request.url.path().contains("/send/m.room.message/"));
            if let Some(request) = sent {
                let body: serde_json::Value = serde_json::from_slice(&request.body).expect("json");
                assert_eq!(body["msgtype"], "m.audio");
                assert!(body.get("org.matrix.msc3245.voice").is_some(), "{body}");
                assert_eq!(body["org.matrix.msc1767.audio"]["duration"], 3000);
                assert_eq!(
                    body["org.matrix.msc1767.audio"]["waveform"],
                    serde_json::json!([0, 512, 1024])
                );
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let paths: Vec<String> = server
            .server()
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .map(|request| format!("{} {}", request.method, request.url.path()))
            .collect();
        panic!("the queue never sent the voice message: {paths:#?}");
    }
}
