//! Detects that someone else removed or banned the user from a room, with who and the reason.
//! It reads stored member events only and never fetches the member list.

use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::{OwnedEventId, UserId};
use matrix_sdk::{Room, RoomState};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;

use super::notifications::{NoticeKind, Notification};
use super::sync::NotifCommand;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OwnRemoval {
    pub banned: bool,
    pub by: Option<String>,
    pub reason: Option<String>,
    /// ID of the member event, which tells one removal from the next.
    pub event_id: Option<OwnedEventId>,
    pub timestamp_ms: u64,
}

impl OwnRemoval {
    pub(crate) fn sentence(&self) -> String {
        crate::domain::membership_line::own_removal(
            self.banned,
            self.by.as_deref(),
            self.reason.as_deref(),
        )
    }
}

/// `Some(true)` is a ban and `Some(false)` is a removal. `None` covers leaving, a canceled invite
/// or a declined knock.
pub(crate) fn removal_kind(
    own: &UserId,
    sender: &UserId,
    membership: &MembershipState,
    before: Option<&MembershipState>,
) -> Option<bool> {
    if own == sender {
        return None;
    }
    match (membership, before) {
        (MembershipState::Ban, _) => Some(true),
        (MembershipState::Leave, None | Some(MembershipState::Join)) => Some(false),
        _ => None,
    }
}

pub(crate) async fn removal_of(room: &Room) -> Option<OwnRemoval> {
    if !matches!(room.state(), RoomState::Left | RoomState::Banned) {
        return None;
    }
    let own = room.own_user_id();
    let member = room.get_member_no_sync(own).await.ok().flatten()?;
    let event = member.event();
    let original = event.as_sync().and_then(|sync| sync.as_original());
    let before = original
        .and_then(|original| original.unsigned.prev_content.as_ref())
        .map(|prev| &prev.membership);
    let banned = removal_kind(own, event.sender(), event.membership(), before)?;
    let sender = event.sender().to_owned();
    let moderator = room.get_member_no_sync(&sender).await.ok().flatten();
    // Use the roster's name for the moderator, so a look-alike name reads apart.
    let by = Some(super::notifications::roster_user_name(room, &sender, moderator.as_ref()).await);
    let reason = match (original, event.as_stripped()) {
        (Some(original), _) => original.content.reason.clone(),
        (None, Some(stripped)) => stripped.content.reason.clone(),
        (None, None) => None,
    };
    Some(OwnRemoval {
        banned,
        by,
        reason,
        event_id: event.event_id().map(ToOwned::to_owned),
        timestamp_ms: event.origin_server_ts().map_or(0, |ts| u64::from(ts.0)),
    })
}

pub(crate) fn watch_removal(room: Room) -> mpsc::UnboundedReceiver<Option<OwnRemoval>> {
    let (tx, rx) = mpsc::unbounded_channel();
    crate::support::runtime::spawn_detached(async move {
        let mut last = removal_of(&room).await;
        if tx.send(last.clone()).is_err() {
            return;
        }
        let mut stream = room.subscribe_info();
        while let Some(Some(_)) = crate::support::runtime::unless_closed(&tx, stream.next()).await {
            let now = removal_of(&room).await;
            if now != last {
                last.clone_from(&now);
                if tx.send(now).is_err() {
                    break;
                }
            }
        }
    });
    rx
}

/// False for a removal before `start_ms` (a restart can sync it again) or with an unknown time.
pub(crate) fn is_news(timestamp_ms: u64, start_ms: u64) -> bool {
    timestamp_ms > 0 && !super::notifications::before_start(timestamp_ms, start_ms)
}

/// Rooms in `before` but not in `now`, for a lagged receiver that lost updates.
pub(crate) fn rooms_gone<T: Clone + Eq + std::hash::Hash>(
    before: &std::collections::HashSet<T>,
    now: &std::collections::HashSet<T>,
) -> Vec<T> {
    before.difference(now).cloned().collect()
}

pub(super) fn start_notices(
    client: &matrix_sdk::Client,
    notif_tx: mpsc::UnboundedSender<NotifCommand>,
    show_content: std::sync::Arc<std::sync::atomic::AtomicBool>,
    session_start: std::time::SystemTime,
) {
    let start_ms = session_start
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        });
    let mut updates = client.subscribe_to_all_room_updates();
    let client = client.clone();
    crate::support::runtime::spawn_detached(async move {
        let mut told = std::collections::HashSet::new();
        // Only a joined room can remove the user. A canceled invite or declined knock isn't a
        // removal.
        let joined_now = || -> std::collections::HashSet<_> {
            client
                .joined_rooms()
                .iter()
                .map(|room| room.room_id().to_owned())
                .collect()
        };
        let mut joined = joined_now();
        loop {
            // The client lives as long as the session, and a sign-out closes the queue.
            let Some(next) =
                crate::support::runtime::unless_closed(&notif_tx, updates.recv()).await
            else {
                break;
            };
            let left: Vec<_> = match next {
                Ok(updates) => {
                    joined.extend(updates.joined.keys().cloned());
                    updates.left.into_keys().collect()
                }
                Err(RecvError::Lagged(_)) => {
                    let now = joined_now();
                    let gone = rooms_gone(&joined, &now);
                    joined.extend(now);
                    gone
                }
                Err(RecvError::Closed) => break,
            };
            for room_id in left {
                if !joined.remove(&room_id) {
                    continue;
                }
                let Some(room) = client.get_room(&room_id) else {
                    continue;
                };
                let Some(removal) = removal_of(&room).await else {
                    continue;
                };
                let key = removal.event_id.clone();
                if !is_news(removal.timestamp_ms, start_ms) || !told.insert(key) {
                    continue;
                }
                let content = show_content.load(std::sync::atomic::Ordering::Relaxed);
                let built = removal_notification(&room, &removal, content).await;
                if notif_tx.send(NotifCommand::Show(Box::new(built))).is_err() {
                    return;
                }
            }
        }
    });
}

async fn removal_notification(room: &Room, removal: &OwnRemoval, content: bool) -> Notification {
    let body = if content {
        removal.sentence()
    } else {
        crate::domain::membership_line::own_removal(removal.banned, None, None)
    };
    let layout = super::notifications::layout::Layout::current();
    let (title, room_name, room_avatar) = super::notifications::room_notice(room, layout).await;
    Notification {
        room_id: room.room_id().to_owned(),
        room_name,
        title,
        body: glib::markup_escape_text(&body).into(),
        kind: NoticeKind::Removal,
        sender_avatar: None,
        message_image: None,
        room_avatar,
        event_id: removal.event_id.clone(),
        sender_id: String::new(),
        sender: if content {
            removal.by.clone().unwrap_or_default()
        } else {
            String::new()
        },
        timestamp_ms: removal.timestamp_ms,
        content: String::new(),
        emote: false,
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::user_id;

    use super::*;

    #[test]
    fn other_change_removal_or_ban() {
        let me = user_id!("@me:example.org");
        let mod_ = user_id!("@mod:example.org");
        let join = MembershipState::Join;
        assert_eq!(
            removal_kind(me, mod_, &MembershipState::Leave, Some(&join)),
            Some(false)
        );
        assert_eq!(
            removal_kind(me, mod_, &MembershipState::Leave, None),
            Some(false)
        );
        assert_eq!(
            removal_kind(me, mod_, &MembershipState::Ban, Some(&join)),
            Some(true)
        );
        let invite = MembershipState::Invite;
        assert_eq!(
            removal_kind(me, mod_, &MembershipState::Ban, Some(&invite)),
            Some(true)
        );
    }

    #[test]
    fn self_leave_join_not_removal() {
        let me = user_id!("@me:example.org");
        let mod_ = user_id!("@mod:example.org");
        let join = MembershipState::Join;
        assert_eq!(
            removal_kind(me, me, &MembershipState::Leave, Some(&join)),
            None
        );
        assert_eq!(removal_kind(me, mod_, &MembershipState::Join, None), None);
        assert_eq!(removal_kind(me, mod_, &MembershipState::Invite, None), None);
    }

    #[test]
    fn hidden_notice_names_no_moderator() {
        assert_eq!(
            crate::domain::membership_line::own_removal(true, None, None),
            "You were banned from this room"
        );
    }

    #[test]
    fn only_session_removal_is_news() {
        let start = 1_000_000;
        assert!(is_news(start + 1000, start));
        assert!(is_news(start, start));
        assert!(!is_news(start - 600_000, start), "old removal not news");
        assert!(is_news(start - 30_000, start), "clock skew tolerated");
        assert!(!is_news(0, start), "zero is old");
    }

    #[test]
    fn lagged_receiver_finds_left_rooms() {
        let before: std::collections::HashSet<_> = ["!a", "!b", "!c"].into_iter().collect();
        let now: std::collections::HashSet<_> = ["!a", "!d"].into_iter().collect();
        let mut gone = rooms_gone(&before, &now);
        gone.sort_unstable();
        assert_eq!(gone, ["!b", "!c"]);
        assert!(rooms_gone(&now, &now).is_empty());
    }

    #[test]
    fn canceled_invite_knock_no_removal() {
        let me = user_id!("@me:example.org");
        let mod_ = user_id!("@mod:example.org");
        let invite = MembershipState::Invite;
        let knock = MembershipState::Knock;
        assert_eq!(
            removal_kind(me, mod_, &MembershipState::Leave, Some(&invite)),
            None
        );
        assert_eq!(
            removal_kind(me, mod_, &MembershipState::Leave, Some(&knock)),
            None
        );
    }
}
