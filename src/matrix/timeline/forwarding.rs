use matrix_sdk::room::{IncludeRelations, RelationsOptions};
use matrix_sdk::ruma::events::relation::RelationType;
use matrix_sdk::ruma::events::room::message::{
    FormattedBody, MessageFormat, MessageType, OriginalSyncRoomMessageEvent, Relation,
    RoomMessageEventContent, TextMessageEventContent,
};
use matrix_sdk::ruma::events::Mentions;
use matrix_sdk::ruma::{uint, EventId, OwnedTransactionId, RoomId};
use matrix_sdk::{Client, Room, RoomState};
use ruma_html::{HtmlSanitizerMode, RemoveReplyFallback};

use crate::matrix::bulk::{paced_outcomes, Retry, PACING};
use crate::matrix::edited::{current_msgtype, room_message};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Unreadable;

/// Sends the text after the last edit to each target room as a new message with no relation and no
/// mention. Media keeps its mxc URI. An emote goes as text naming its author. Sends run one at a
/// time and retry after a rate limit.
///
/// `sends` pairs each target with its transaction ID. The caller keeps an ID until its target
/// got the message. A retry after a lost response reuses it, so the homeserver keeps one event.
/// Returns one flag per target, in order. [`Unreadable`] if the message can't be read.
pub(crate) async fn forward_message(
    client: &Client,
    source_room_id: &str,
    event_id: &str,
    sends: &[(String, OwnedTransactionId)],
) -> Result<Vec<bool>, Unreadable> {
    let content = forward_source(client, source_room_id, event_id)
        .await
        .ok_or(Unreadable)?;
    let content = &content;
    Ok(paced_outcomes(
        sends.to_vec(),
        PACING,
        |(target_room_id, txn_id)| async move {
            send_to(client, &target_room_id, txn_id, content.clone()).await
        },
    )
    .await)
}

/// `None` if the room, the event or its edits can't be read.
pub(super) async fn forward_source(
    client: &Client,
    source_room_id: &str,
    event_id: &str,
) -> Option<RoomMessageEventContent> {
    let (src, eid) = (
        RoomId::parse(source_room_id).ok()?,
        EventId::parse(event_id).ok()?,
    );
    let source = client.get_room(&src)?;
    let event = match source.event(&eid, None).await {
        Ok(event) => event,
        Err(error) => {
            tracing::warn!(%error, "forward: failed to fetch source event");
            return None;
        }
    };
    let original = room_message(event.raw())?;
    // The event content has no edits applied. Failing to read the edits must abort
    // rather than forward the pre-edit text.
    let edits = edits_of(&source, &eid, &original.sender).await?;
    let author = crate::matrix::names::member_label(&source, &original.sender).await;
    let mut content = forward_content(&original, &edits);
    content.msgtype = named_action(content.msgtype, &author);
    Some(content)
}

// A missing or unjoined room fails with `Retry::Never`. Other errors say whether a retry can work.
async fn send_to(
    client: &Client,
    target_room_id: &str,
    txn_id: OwnedTransactionId,
    content: RoomMessageEventContent,
) -> Result<(), Retry> {
    let Some(target) = crate::matrix::room_by_id(client, target_room_id) else {
        return Err(Retry::Never);
    };
    // The room was left after the list was read, and the SDK always refuses locally.
    if target.state() != RoomState::Joined {
        return Err(Retry::Never);
    }
    match target.send(content).with_transaction_id(txn_id).await {
        Ok(_) => Ok(()),
        Err(error) => {
            tracing::warn!(%error, "forward: failed to send to target room");
            Err(Retry::of(&error))
        }
    }
}

// `None` if the read fails. The SDK decrypts edits when it has the key.
async fn edits_of(
    room: &Room,
    event_id: &EventId,
    sender: &matrix_sdk::ruma::UserId,
) -> Option<Vec<OriginalSyncRoomMessageEvent>> {
    let options = RelationsOptions {
        include_relations: IncludeRelations::RelationsOfType(RelationType::Replacement),
        limit: Some(uint!(50)),
        ..Default::default()
    };
    match room.relations(event_id.to_owned(), options).await {
        Ok(relations) => {
            let raws: Vec<_> = relations
                .chunk
                .iter()
                .map(|event| event.raw().clone())
                .collect();
            crate::matrix::edited::readable_edits(sender, &raws)
        }
        Err(error) => {
            tracing::warn!(%error, "forward: failed to read message edits");
            None
        }
    }
}

// Text after the last valid edit in `edits`, with no relation. An empty `m.mentions` stops legacy
// push rules from pinging users the text names. A reply drops the quoted fallback lines.
fn forward_content(
    original: &OriginalSyncRoomMessageEvent,
    edits: &[OriginalSyncRoomMessageEvent],
) -> RoomMessageEventContent {
    let mut msgtype = current_msgtype(original, edits);
    if is_reply(original.content.relates_to.as_ref()) {
        msgtype.sanitize(HtmlSanitizerMode::Compat, RemoveReplyFallback::Yes);
    }
    let mut content = RoomMessageEventContent::new(msgtype);
    content.mentions = Some(Mentions::new());
    content
}

// Turns an `m.emote` into `m.text` "* name action". Forwarded as is, it would read as the
// forwarder's own action. The formatted body gets the same prefix. Other types pass through.
fn named_action(msgtype: MessageType, author: &str) -> MessageType {
    let MessageType::Emote(emote) = msgtype else {
        return msgtype;
    };
    let lead = crate::domain::action::action_lead(author);
    let mut text = TextMessageEventContent::plain(format!("{lead}{}", emote.body));
    text.formatted = emote
        .formatted
        .filter(|formatted| formatted.format == MessageFormat::Html)
        .map(|formatted| {
            FormattedBody::html(format!(
                "{}{}",
                glib::markup_escape_text(&lead),
                formatted.body
            ))
        });
    MessageType::Text(text)
}

fn is_reply<C>(relation: Option<&Relation<C>>) -> bool {
    match relation {
        Some(Relation::Reply(_)) => true,
        Some(Relation::Thread(thread)) => thread.in_reply_to.is_some(),
        _ => false,
    }
}

#[cfg(test)]
mod tests;
