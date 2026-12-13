//! A call that rings in a direct message (MSC4075 `m.rtc.notification`) and its decline (MSC4310
//! `m.rtc.decline`). Rings that are our own, expired, or in a non-DM room give no notification.

use std::collections::HashMap;

use matrix_sdk::ruma::events::rtc::decline::RtcDeclineEventContent;
use matrix_sdk::ruma::events::rtc::notification::{
    NotificationType, OriginalSyncRtcNotificationEvent,
};
use matrix_sdk::ruma::{EventId, OwnedEventId, OwnedRoomId, RoomId};
use matrix_sdk::{Client, Room};
use tokio::sync::mpsc::UnboundedSender;

use super::notifications::{NoticeKind, Notification};
use super::sync::NotifCommand;

const LONGEST_RING_MS: u64 = 120_000;

// Newest ring per room (event and time), kept for Decline and cleared with the session.
static RINGS: crate::support::session_scope::Scoped<HashMap<OwnedRoomId, (OwnedEventId, u64)>> =
    crate::support::session_scope::Scoped::new(HashMap::new);

/// Within [`LONGEST_RING_MS`] the call-membership notice stays away, and the ring keeps its
/// Decline.
pub(crate) fn rang_lately(room: &matrix_sdk::ruma::RoomId, now_ms: u64) -> bool {
    RINGS
        .lock()
        .get(room)
        .is_some_and(|(_, at)| now_ms.saturating_sub(*at) <= LONGEST_RING_MS)
}

/// The end is `expiration_ts` on the homeserver's clock, capped at [`LONGEST_RING_MS`].
pub(crate) fn rings(
    ring_type: bool,
    from_other: bool,
    direct: bool,
    (received_ms, end_ms): (u64, u64),
    now_ms: u64,
) -> bool {
    let end = end_ms.min(received_ms.saturating_add(LONGEST_RING_MS));
    ring_type && from_other && direct && now_ms <= end
}

// `false` once the session of `generation` ended. A client can outlive its session briefly.
fn note_ring(generation: u64, room: &RoomId, event: &EventId, now_ms: u64) -> bool {
    let Some(mut rings) = RINGS.lock_in(generation) else {
        return false;
    };
    rings.insert(room.to_owned(), (event.to_owned(), now_ms));
    true
}

pub(super) fn watch(client: &Client, notif_tx: UnboundedSender<NotifCommand>) {
    let generation = crate::support::session_scope::generation();
    client.add_event_handler(move |event: OriginalSyncRtcNotificationEvent, room: Room| {
        let notif_tx = notif_tx.clone();
        async move {
            let received = u64::from(event.origin_server_ts.0);
            let end = u64::from(event.content.expiration_ts(event.origin_server_ts, None).0);
            let ringing = rings(
                event.content.notification_type == NotificationType::Ring,
                event.sender != room.own_user_id(),
                room.is_direct().await.unwrap_or(false),
                (received, end),
                crate::support::time::now_ms(),
            );
            let now = crate::support::time::now_ms();
            if !ringing || !note_ring(generation, room.room_id(), &event.event_id, now) {
                return;
            }
            crate::support::runtime::spawn_detached(async move {
                if let Some(notification) = ring_notification(&room, &event).await {
                    let _ = notif_tx.send(NotifCommand::Show(Box::new(notification)));
                }
            });
        }
    });
}

async fn ring_notification(
    room: &Room,
    event: &OriginalSyncRtcNotificationEvent,
) -> Option<Notification> {
    let layout = super::notifications::layout::Layout::current();
    let mut notification = super::notifications::call_notification(room, layout).await?;
    let member = room.get_member_no_sync(&event.sender).await.ok().flatten();
    let caller = super::notifications::roster_user_name(room, &event.sender, member.as_ref()).await;
    notification.body = glib::markup_escape_text(
        &gettextrs::gettext("{name} is calling you").replace("{name}", &caller),
    )
    .into();
    notification.sender = caller;
    notification.event_id = Some(event.event_id.clone());
    notification.kind = NoticeKind::Call { ring: true };
    Some(notification)
}

pub(crate) async fn decline(room: &Room) -> Result<(), matrix_sdk::Error> {
    let generation = crate::support::session_scope::generation();
    let ring = RINGS.lock().get(room.room_id()).cloned();
    let Some((event_id, at)) = ring else {
        return Ok(());
    };
    if crate::support::time::now_ms().saturating_sub(at) > LONGEST_RING_MS {
        return Ok(());
    }
    room.send(RtcDeclineEventContent::new(event_id.clone()))
        .await?;
    // A newer ring that arrived during the send stays, and so does the next session.
    let Some(mut rings) = RINGS.lock_in(generation) else {
        return Ok(());
    };
    if rings
        .get(room.room_id())
        .is_some_and(|(id, _)| *id == event_id)
    {
        rings.remove(room.room_id());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::rings;

    #[test]
    fn ended_session_ring_not_kept() {
        let room = matrix_sdk::ruma::owned_room_id!("!dm:example.org");
        let event = matrix_sdk::ruma::owned_event_id!("$ring:example.org");
        let old = crate::support::session_scope::generation();
        crate::support::session_scope::end();
        assert!(!super::note_ring(old, &room, &event, 5_000));
        assert!(!super::rang_lately(&room, 5_000));
        let now = crate::support::session_scope::generation();
        assert!(super::note_ring(now, &room, &event, 5_000));
        assert!(super::rang_lately(&room, 5_000));
    }

    #[test]
    fn dm_ring_caller_in_window() {
        let window = (1_000, 31_000);
        assert!(rings(true, true, true, window, 20_000));
        assert!(!rings(false, true, true, window, 20_000), "a notice only");
        assert!(!rings(true, false, true, window, 20_000), "our own call");
        assert!(!rings(true, true, false, window, 20_000), "a group room");
        assert!(!rings(true, true, true, window, 40_000), "past its end");
        assert!(
            !rings(true, true, true, (0, u64::MAX), 200_000),
            "ring expires after two minutes"
        );
    }
}
