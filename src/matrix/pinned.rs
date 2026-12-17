//! Lists a room's pinned events with a timeline line each, and pins and unpins them. Lines come
//! from an SDK timeline focused on the pinned events, which applies edits and describes media.

use crate::domain::error_text::Failure;
use futures_util::StreamExt;
use matrix_sdk::ruma::events::relation::RelationType;
use matrix_sdk::ruma::events::room::message::MessageType;
use matrix_sdk::ruma::{OwnedEventId, OwnedUserId};
use matrix_sdk::Room;
use matrix_sdk_ui::timeline::{RoomExt, TimelineFocus};
use tokio::sync::mpsc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PinFile {
    Picture,
    Video,
    Audio,
    File,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PinnedMessage {
    pub event_id: String,
    pub sender_id: String,
    pub sender: String,
    pub timestamp_ms: u64,
    pub thread_root: Option<String>,
    pub replies: u32,
    pub file: Option<(String, PinFile)>,
    pub body: String,
    /// Sender's text after the newest edit, for Copy and Quote.
    pub text: String,
    pub has_words: bool,
    pub can_unpin: bool,
    /// The room of a pin from before an upgrade. `None` for a pin of the room itself.
    pub earlier_room: Option<String>,
}

/// The verified earlier room's pins, left out if they don't load, then `room`'s.
pub(crate) async fn pinned_with_earlier(room: &Room) -> Result<Vec<PinnedMessage>, String> {
    let earlier = async {
        let old = super::predecessor_above(room).await?;
        let mut pins = pinned(&old).await.ok()?;
        for pin in &mut pins {
            pin.earlier_room = Some(old.room_id().to_string());
        }
        Some(pins)
    };
    let (earlier, own) = tokio::join!(Box::pin(earlier), pinned(room));
    let mut pins = earlier.unwrap_or_default();
    pins.extend(own?);
    Ok(pins)
}

/// `Err` carries the reason, so a failure doesn't read as no pins.
async fn pinned(room: &Room) -> Result<Vec<PinnedMessage>, String> {
    let timeline = room
        .timeline_builder()
        .with_focus(TimelineFocus::PinnedEvents)
        .build()
        .await
        .map_err(|error| {
            tracing::warn!(%error, "failed to open pinned messages");
            error.to_string()
        })?;
    let items = settled_items(room, &timeline).await;
    let can_unpin = can_change_pins(room).await;
    let pinned: Vec<PinnedMessage> = items
        .iter()
        .filter_map(|item| pinned_message(item.as_event()?))
        .map(|pin| PinnedMessage { can_unpin, ..pin })
        .collect();
    // Drop the timeline so no subscription outlives the answer.
    drop(timeline);
    Ok(pinned)
}

const PIN_LOAD_LIMIT: std::time::Duration = std::time::Duration::from_secs(8);
// A quiet this long ends the wait, so a pin the user can't see doesn't stall the list.
const PIN_LOAD_QUIET: std::time::Duration = std::time::Duration::from_millis(1500);
const PIN_FIRST_QUIET: std::time::Duration = std::time::Duration::from_secs(3);

// The SDK loads pinned events in its own task. Early items can be empty or stale.
async fn settled_items(
    room: &Room,
    timeline: &matrix_sdk_ui::Timeline,
) -> matrix_sdk_ui::eyeball_im::Vector<std::sync::Arc<matrix_sdk_ui::timeline::TimelineItem>> {
    let wanted = pin_order(room);
    let (mut items, stream) = timeline.subscribe().await;
    let mut stream = std::pin::pin!(stream);
    let deadline = tokio::time::Instant::now() + PIN_LOAD_LIMIT;
    let mut changed = false;
    while !covers(&event_ids(&items), &wanted) {
        let now = tokio::time::Instant::now();
        let quiet = quiet_for(changed, !event_ids(&items).is_empty());
        let wait = quiet.min(deadline.saturating_duration_since(now));
        match tokio::time::timeout(wait, stream.next()).await {
            Ok(Some(diffs)) => {
                for diff in diffs {
                    diff.apply(&mut items);
                }
                changed = true;
            }
            Ok(None) | Err(_) => break,
        }
    }
    items
}

// With nothing loaded the wait runs the full limit, even after a change, so a slow load doesn't
// read as no pins.
fn quiet_for(changed: bool, loaded_any: bool) -> std::time::Duration {
    if !loaded_any {
        PIN_LOAD_LIMIT
    } else if changed {
        PIN_LOAD_QUIET
    } else {
        PIN_FIRST_QUIET
    }
}

fn event_ids(
    items: &matrix_sdk_ui::eyeball_im::Vector<
        std::sync::Arc<matrix_sdk_ui::timeline::TimelineItem>,
    >,
) -> Vec<String> {
    items
        .iter()
        .filter_map(|item| Some(item.as_event()?.event_id()?.to_string()))
        .collect()
}

fn covers(have: &[String], wanted: &[String]) -> bool {
    have.len() == wanted.len() && wanted.iter().all(|id| have.contains(id))
}

// `None` for an event with no ID, such as a local echo.
fn pinned_message(event: &matrix_sdk_ui::timeline::EventTimelineItem) -> Option<PinnedMessage> {
    let content = event.content();
    let sender = super::names::sender_name(event);
    Some(PinnedMessage {
        event_id: event.event_id()?.to_string(),
        sender_id: event.sender().to_string(),
        body: super::threads::sender_preview(content, &sender),
        text: content
            .as_message()
            .map(|message| message.body().to_owned())
            .unwrap_or_default(),
        sender,
        timestamp_ms: u64::from(event.timestamp().0),
        thread_root: content.thread_root().map(|root| root.to_string()),
        replies: content
            .thread_summary()
            .map_or(0, |summary| summary.num_replies),
        file: content
            .as_message()
            .and_then(|message| file_of(message.msgtype())),
        has_words: content.as_message().is_some(),
        can_unpin: false,
        earlier_room: None,
    })
}

fn file_of(msgtype: &MessageType) -> Option<(String, PinFile)> {
    let (name, body, kind) = match msgtype {
        MessageType::Image(c) => (c.filename.as_ref(), &c.body, PinFile::Picture),
        MessageType::Video(c) => (c.filename.as_ref(), &c.body, PinFile::Video),
        MessageType::Audio(c) => (c.filename.as_ref(), &c.body, PinFile::Audio),
        MessageType::File(c) => (c.filename.as_ref(), &c.body, PinFile::File),
        _ => return None,
    };
    Some((name.unwrap_or(body).clone(), kind))
}

pub(crate) async fn can_change_pins(room: &Room) -> bool {
    use matrix_sdk::ruma::events::StateEventType;
    let Some(own) = room.client().user_id().map(ToOwned::to_owned) else {
        return false;
    };
    room.power_levels()
        .await
        .is_ok_and(|levels| levels.user_can_send_state(&own, StateEventType::RoomPinnedEvents))
}

pub(crate) fn pin_order(room: &Room) -> Vec<String> {
    room.pinned_event_ids()
        .unwrap_or_default()
        .iter()
        .map(ToString::to_string)
        .collect()
}

/// Puts `event_id` back after the last earlier pin of `before` that is still pinned.
pub(crate) fn restored_order(before: &[String], now: &[String], event_id: &str) -> Vec<String> {
    let mut order: Vec<String> = now.iter().filter(|id| *id != event_id).cloned().collect();
    let earlier = before
        .iter()
        .take_while(|id| *id != event_id)
        .filter_map(|id| order.iter().position(|kept| kept == id))
        .max();
    let at = earlier.map_or(0, |at| at + 1);
    order.insert(at, event_id.to_owned());
    order
}

/// Re-pins at the old place in `before` (the Undo of an unpin) by writing the whole list.
pub(crate) async fn pin(room: &Room, event_id: &str, before: &[String]) -> Result<(), Failure> {
    OwnedEventId::try_from(event_id).map_err(|_| Failure::text("invalid event id"))?;
    let _turn = pins_turn(room).await;
    let order = restored_order(before, &held_pins(room).await?, event_id);
    send_pins(room, &order).await
}

/// Pin changes per room run one at a time. Concurrent pins both apply.
pub(crate) async fn pin_last(room: &Room, event_id: &str) -> Result<(), Failure> {
    OwnedEventId::try_from(event_id).map_err(|_| Failure::text("invalid event id"))?;
    let _turn = pins_turn(room).await;
    let mut held = held_pins(room).await?;
    if held.iter().any(|id| id == event_id) {
        return Ok(());
    }
    held.push(event_id.to_owned());
    send_pins(room, &held).await
}

async fn pins_turn(room: &Room) -> tokio::sync::OwnedMutexGuard<()> {
    super::widgets::lock::hold(format!("pins {}", room.room_id())).await
}

async fn send_pins(room: &Room, pins: &[String]) -> Result<(), Failure> {
    use matrix_sdk::ruma::events::room::pinned_events::RoomPinnedEventsEventContent;
    let ids = pins
        .iter()
        .filter_map(|id| OwnedEventId::try_from(id.as_str()).ok())
        .collect();
    room.send_state_event(RoomPinnedEventsEventContent::new(ids))
        .await?;
    Ok(())
}

/// The list comes from the homeserver, as the store lags a recent unpin and would re-pin it.
pub(crate) async fn unpin(room: &Room, event_id: &str) -> Result<(), Failure> {
    OwnedEventId::try_from(event_id).map_err(|_| Failure::text("invalid event id"))?;
    let _turn = pins_turn(room).await;
    let held = held_pins(room).await?;
    if !held.iter().any(|id| id == event_id) {
        return Ok(());
    }
    let kept: Vec<String> = held.into_iter().filter(|id| id != event_id).collect();
    send_pins(room, &kept).await
}

// A failed read keeps its typed error so the toast can say why.
async fn held_pins(room: &Room) -> Result<Vec<String>, Failure> {
    use matrix_sdk::ruma::events::room::pinned_events::RoomPinnedEventsEventContent;
    use matrix_sdk::ruma::events::StateEventType;
    let raw = super::state_fetch::raw_key(room, StateEventType::RoomPinnedEvents, "").await?;
    let Some(raw) = raw.filter(|raw| !raw.is_empty()) else {
        return Ok(Vec::new());
    };
    // A serde error's text quotes the content. It goes to no log.
    let content: RoomPinnedEventsEventContent =
        serde_json::from_value(serde_json::Value::Object(raw)).map_err(|error| {
            Failure::text(format!("the pins do not parse: {:?}", error.classify()))
        })?;
    Ok(content.pinned.iter().map(ToString::to_string).collect())
}

/// One line for pinned message `event_id`: its plain text after the last edit, or "* name action"
/// for an emote. The name comes from the store and no member is requested. The event cache
/// (decrypted) is read before the homeserver. `None` if the message is gone or unreadable.
pub(crate) async fn preview_of(
    room: &Room,
    event_id: &matrix_sdk::ruma::EventId,
) -> Option<String> {
    let (sender, text, action) = message_line(room, event_id).await?;
    if !action {
        return Some(text);
    }
    let sender = super::names::member_label(room, &sender).await;
    Some(shown_line(&sender, &text, true))
}

fn shown_line(sender: &str, text: &str, action: bool) -> String {
    if action {
        crate::domain::action::action_text(sender, text)
    } else {
        text.to_owned()
    }
}

// The original event carries no edits. They come from the cache or the homeserver.
async fn message_line(
    room: &Room,
    event_id: &matrix_sdk::ruma::EventId,
) -> Option<(OwnedUserId, String, bool)> {
    let (event, relations) = room
        .load_or_fetch_event_with_relations(event_id, Some(vec![RelationType::Replacement]), None)
        .await
        .ok()?;
    let original = super::edited::room_message(event.raw())?;
    let raws: Vec<_> = relations.iter().map(|edit| edit.raw().clone()).collect();
    // A sealed edit by the author gives no line, as the original text no longer applies.
    let edits = super::edited::readable_edits(&original.sender, &raws)?;
    let msgtype = super::edited::current_msgtype(&original, &edits);
    let line = crate::matrix::markdown_to_plain(msgtype.body());
    let action = matches!(msgtype, MessageType::Emote(_));
    (!line.is_empty()).then_some((original.sender, line, action))
}

/// The pins of `room` after those of its verified earlier room, now and on each change.
pub(crate) fn watch_pinned_ids(room: Room) -> mpsc::UnboundedReceiver<Vec<String>> {
    let (tx, rx) = mpsc::unbounded_channel();
    crate::support::runtime::spawn_detached(async move {
        // The lookup of the earlier room can wait for the homeserver.
        let mut last = pin_order(&room);
        if tx.send(last.clone()).is_err() {
            return;
        }
        let earlier = super::predecessor_above(&room).await;
        let rooms: Vec<Room> = earlier.into_iter().chain([room]).collect();
        // Subscribe before reading the current IDs so no change in between is lost.
        let mut changes = futures_util::stream::select_all(
            rooms
                .iter()
                .map(|room| Box::pin(room.pinned_event_ids_stream())),
        );
        let held = || rooms.iter().flat_map(pin_order).collect::<Vec<String>>();
        loop {
            let ids = held();
            if last != ids {
                last.clone_from(&ids);
                if tx.send(ids).is_err() {
                    break;
                }
            }
            if !matches!(
                crate::support::runtime::unless_closed(&tx, changes.next()).await,
                Some(Some(_))
            ) {
                break;
            }
        }
    });
    rx
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod sdk_tests;
