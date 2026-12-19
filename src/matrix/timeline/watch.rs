//! Watches for typing notices and send failures in a room.

use std::time::Duration;

use matrix_sdk::ruma::{OwnedMxcUri, OwnedTransactionId};
use matrix_sdk::Room;
use tokio::sync::broadcast;
use tokio::sync::mpsc::{self, UnboundedReceiver};

use super::finish_upload::{clear_cached, mxc_uri_of, FinishWatch};
use super::{TypingReceiver, Typist};

/// The SDK already excludes our own user. A task holds the handler guard until the receiver drops.
pub(crate) async fn watch_typing(room: Room) -> TypingReceiver {
    let (guard, mut typing_rx) = room.subscribe_to_typing_notifications();
    let (tx, rx) = mpsc::unbounded_channel();
    crate::support::runtime::spawn_detached(async move {
        let _guard = guard; // keep the room event handler registered
        while let Some(next) = crate::support::runtime::unless_closed(&tx, typing_rx.recv()).await {
            match next {
                Ok(user_ids) => {
                    let mut typists = Vec::with_capacity(user_ids.len());
                    for user_id in user_ids {
                        let name = room
                            .get_member_no_sync(&user_id)
                            .await
                            .ok()
                            .flatten()
                            .and_then(|member| member.display_name().map(str::to_owned))
                            .unwrap_or_else(|| user_id.localpart().to_owned());
                        typists.push(Typist {
                            user_id: user_id.to_string(),
                            name,
                        });
                    }
                    if tx.send(typists).is_err() {
                        break;
                    }
                }
                // Lost updates are harmless. The next event holds the full set.
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    });
    rx
}

pub(crate) type SendErrorReceiver = UnboundedReceiver<bool>;

pub(crate) const MAX_RESEND_PAUSE: Duration = Duration::from_mins(5);

/// Backs off with consecutive `failures`. A rate limit supplies its own pause.
pub(crate) fn resend_pause(retry_after: Option<Duration>, failures: u32) -> Duration {
    let doubled = || {
        let exponent = failures.saturating_sub(1).min(16);
        Duration::from_secs(2).saturating_mul(1 << exponent)
    };
    retry_after
        .map_or_else(doubled, |asked| asked.max(Duration::from_secs(1)))
        .min(MAX_RESEND_PAUSE)
}

/// Sends one flag per send failure for a toast, while rows read their own send state. A
/// recoverable error stops the queue until `set_enabled`, which this calls after [`resend_pause`].
pub(crate) async fn watch_send_errors(room: Room) -> SendErrorReceiver {
    let (tx, rx) = mpsc::unbounded_channel();
    // The room queue holds the client weakly. This task keeps no client, only the media store,
    // for repairing a stopped send.
    let queue = room.send_queue();
    let media = room.client().media_store().clone();
    // A send that stopped before this watch, as before a restart.
    if super::finish_upload::repair_stored(&room).await > 0 {
        queue.set_enabled(true);
    }
    drop(room);
    let Ok((_echoes, updates)) = queue.subscribe().await else {
        // With no subscription (storage error), return an inert receiver.
        return rx;
    };
    crate::support::runtime::spawn_detached(follow_sends(queue, media, updates, tx));
    rx
}

async fn next_update(
    updates: &mut broadcast::Receiver<matrix_sdk::send_queue::RoomSendQueueUpdate>,
    due: Option<std::time::Instant>,
) -> Option<Result<matrix_sdk::send_queue::RoomSendQueueUpdate, broadcast::error::RecvError>> {
    let Some(due) = due else {
        return Some(updates.recv().await);
    };
    tokio::select! {
        update = updates.recv() => Some(update),
        () = tokio::time::sleep_until(tokio::time::Instant::from_std(due)) => None,
    }
}

fn earliest(
    first: Option<std::time::Instant>,
    second: Option<std::time::Instant>,
) -> Option<std::time::Instant> {
    match (first, second) {
        (Some(first), Some(second)) => Some(first.min(second)),
        (first, second) => first.or(second),
    }
}

// Returns the repairs due at `now` and whether to re-enable the queue.
fn at_deadline(
    finish: &mut FinishWatch,
    resume_at: &mut Option<std::time::Instant>,
    now: std::time::Instant,
) -> (Vec<(OwnedTransactionId, Vec<OwnedMxcUri>)>, bool) {
    let repairs = finish.due(now);
    let resume = resume_at.is_some_and(|at| at <= now);
    if resume {
        *resume_at = None;
    }
    let enable = !repairs.is_empty() || resume;
    (repairs, enable)
}

async fn follow_sends(
    queue: matrix_sdk::send_queue::RoomSendQueue,
    media: matrix_sdk::media::store::MediaStoreLock,
    mut updates: broadcast::Receiver<matrix_sdk::send_queue::RoomSendQueueUpdate>,
    tx: mpsc::UnboundedSender<bool>,
) {
    use matrix_sdk::send_queue::RoomSendQueueUpdate;
    use std::time::Instant;
    let mut failures = 0_u32;
    let mut finish = FinishWatch::default();
    // When the stopped queue restarts. Tracked as a deadline so repairs still run during the pause.
    let mut resume_at: Option<Instant> = None;
    loop {
        let due = earliest(finish.next_due(), resume_at);
        let Some(next) =
            crate::support::runtime::unless_closed(&tx, next_update(&mut updates, due)).await
        else {
            break;
        };
        let Some(next) = next else {
            let (repairs, enable) = at_deadline(&mut finish, &mut resume_at, Instant::now());
            for (txn, addresses) in &repairs {
                tracing::info!(%txn, "send repair: event did not follow its upload");
                clear_cached(&media, addresses).await;
            }
            if enable {
                queue.set_enabled(true);
            }
            continue;
        };
        match next {
            Ok(RoomSendQueueUpdate::SendError {
                is_recoverable,
                error,
                ..
            }) => {
                if tx.send(is_recoverable).is_err() {
                    break;
                }
                if is_recoverable {
                    failures = failures.saturating_add(1);
                    let retry_after = crate::matrix::media_limiter::rate_limit(&error)
                        .and_then(|limit| limit.retry_after);
                    resume_at = Some(Instant::now() + resend_pause(retry_after, failures));
                }
            }
            Ok(RoomSendQueueUpdate::SentEvent { transaction_id, .. }) => {
                failures = 0;
                finish.finished(&transaction_id);
            }
            Ok(RoomSendQueueUpdate::MediaUpload {
                related_to, file, ..
            }) => match file {
                Some(source) => finish.uploaded(related_to, mxc_uri_of(&source), Instant::now()),
                None => finish.progressed(&related_to, Instant::now()),
            },
            Ok(RoomSendQueueUpdate::RetryEvent { transaction_id }) => {
                finish.retried(&transaction_id, Instant::now());
            }
            Ok(
                RoomSendQueueUpdate::ReplacedLocalEvent { transaction_id, .. }
                | RoomSendQueueUpdate::CancelledLocalEvent { transaction_id },
            ) => finish.finished(&transaction_id),
            Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
            Err(broadcast::error::RecvError::Closed) => break,
        }
    }
    // The view closed during a pause. Nothing else restarts the room's queue.
    if let Some(at) = resume_at {
        tokio::time::sleep_until(tokio::time::Instant::from_std(at)).await;
        queue.set_enabled(true);
    }
}

pub(crate) async fn resume_sending(client: matrix_sdk::Client) {
    client.send_queue().set_enabled(true).await;
}

/// Outcome of a notification reply sent for a room with no open timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Delivery {
    Sent,
    Failed,
    Waiting,
}

/// Queues `body` and waits up to `limit` for the outcome. A recoverable error stops the room's
/// queue. With no open timeline to restart it, this restarts it after [`resend_pause`].
pub(crate) async fn send_text_tracked(room: &Room, body: String, limit: Duration) -> Delivery {
    let queue = room.send_queue();
    // Subscribe before the send to keep the answer from being lost.
    let Ok((_, mut updates)) = queue.subscribe().await else {
        return Delivery::Failed;
    };
    let Ok(handle) = super::send::send_text(room, body.clone()).await else {
        return Delivery::Failed;
    };
    // The handle hides its transaction ID. The local echo posts before the send returns, and a
    // concurrent send can post one too. Ours is the echo with our text among those created at our
    // handle's time.
    let mut early = Vec::new();
    while let Ok(update) = updates.try_recv() {
        early.push(update);
    }
    let echoes = early.iter().filter_map(|update| echo_of(update, &body));
    // With no echo made with our handle, the message may still go out.
    let Some(mine) = own_echo(echoes, handle.created_at) else {
        return Delivery::Waiting;
    };
    tokio::time::timeout(limit, await_delivery(&mut updates, early, &queue, &mine))
        .await
        .unwrap_or(Delivery::Waiting)
}

// An echo that isn't a sent event has no creation time.
fn echo_of(
    update: &matrix_sdk::send_queue::RoomSendQueueUpdate,
    body: &str,
) -> Option<Echo<OwnedTransactionId>> {
    use matrix_sdk::send_queue::{LocalEchoContent, RoomSendQueueUpdate};
    let RoomSendQueueUpdate::NewLocalEvent(echo) = update else {
        return None;
    };
    let id = echo.transaction_id.clone();
    Some(match &echo.content {
        LocalEchoContent::Event {
            send_handle,
            serialized_event,
            ..
        } => Echo {
            id,
            made: Some(send_handle.created_at),
            ours: has_body(serialized_event, body),
        },
        _ => Echo {
            id,
            made: None,
            ours: false,
        },
    })
}

// Waits for `mine`. A recoverable error re-enables `queue` after `resend_pause`, otherwise
// `Failed`.
async fn await_delivery(
    updates: &mut broadcast::Receiver<matrix_sdk::send_queue::RoomSendQueueUpdate>,
    early: Vec<matrix_sdk::send_queue::RoomSendQueueUpdate>,
    queue: &matrix_sdk::send_queue::RoomSendQueue,
    mine: &OwnedTransactionId,
) -> Delivery {
    use matrix_sdk::send_queue::RoomSendQueueUpdate;
    let mut failures = 0_u32;
    let mut early = early.into_iter();
    loop {
        let update = match early.next() {
            Some(update) => update,
            None => match updates.recv().await {
                Ok(update) => update,
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return Delivery::Failed,
            },
        };
        if let Some(fate) = settled(&update, mine) {
            return fate;
        }
        match update {
            RoomSendQueueUpdate::SendError {
                transaction_id,
                error,
                is_recoverable,
            } if transaction_id == *mine => {
                if !is_recoverable {
                    return Delivery::Failed;
                }
                failures = failures.saturating_add(1);
                let asked = crate::matrix::media_limiter::rate_limit(&error)
                    .and_then(|limit| limit.retry_after);
                tokio::time::sleep(resend_pause(asked, failures)).await;
                queue.set_enabled(true);
            }
            _ => {}
        }
    }
}

fn settled(
    update: &matrix_sdk::send_queue::RoomSendQueueUpdate,
    mine: &matrix_sdk::ruma::TransactionId,
) -> Option<Delivery> {
    use matrix_sdk::send_queue::RoomSendQueueUpdate as U;
    match update {
        U::SentEvent { transaction_id, .. } if transaction_id == mine => Some(Delivery::Sent),
        U::CancelledLocalEvent { transaction_id } if transaction_id == mine => {
            Some(Delivery::Failed)
        }
        _ => None,
    }
}

struct Echo<T> {
    id: T,
    made: Option<matrix_sdk::ruma::MilliSecondsSinceUnixEpoch>,
    ours: bool,
}

fn has_body(event: &matrix_sdk::store::SerializableEventContent, body: &str) -> bool {
    matches!(
        event.deserialize(),
        Ok(matrix_sdk::ruma::events::AnyMessageLikeEventContent::RoomMessage(message))
            if message.body() == body
    )
}

// Our echo's transaction: the newest echo created at `created_at` that holds our text, else the
// newest created then. Echoes from other times are not ours.
fn own_echo<T>(
    echoes: impl Iterator<Item = Echo<T>>,
    created_at: matrix_sdk::ruma::MilliSecondsSinceUnixEpoch,
) -> Option<T> {
    let mut best: Option<(u8, T)> = None;
    for echo in echoes {
        let Some(made) = echo.made else {
            continue;
        };
        if made != created_at {
            continue;
        }
        let rank = u8::from(echo.ours);
        if best.as_ref().is_none_or(|(top, _)| rank >= *top) {
            best = Some((rank, echo.id));
        }
    }
    best.map(|(_, id)| id)
}

#[cfg(test)]
mod tests {
    // A repair due during the resend pause still runs.
    #[test]
    fn loop_wakes_at_sooner_deadline() {
        let now = std::time::Instant::now();
        let later = now + Duration::from_secs(300);
        assert_eq!(super::earliest(Some(later), Some(now)), Some(now));
        assert_eq!(super::earliest(None, Some(later)), Some(later));
        assert_eq!(super::earliest(Some(now), None), Some(now));
        assert_eq!(super::earliest(None, None), None);
    }

    #[test]
    fn pause_deadline_starts_queue() {
        let now = std::time::Instant::now();
        let mut finish = super::FinishWatch::default();
        let mut resume_at = Some(now + Duration::from_secs(5));
        let (repairs, enable) = super::at_deadline(&mut finish, &mut resume_at, now);
        assert!(repairs.is_empty() && !enable);
        assert!(resume_at.is_some(), "the pause still runs");
        let later = now + Duration::from_secs(5);
        let (_, enable) = super::at_deadline(&mut finish, &mut resume_at, later);
        assert!(enable);
        assert_eq!(resume_at, None);
        let (_, enable) = super::at_deadline(&mut finish, &mut resume_at, later);
        assert!(!enable, "queue starts once");
    }

    use std::time::Duration;

    fn echoes<'a>(
        list: &'a [(&'static str, Option<u32>, bool)],
    ) -> impl Iterator<Item = super::Echo<&'static str>> + 'a {
        use matrix_sdk::ruma::{MilliSecondsSinceUnixEpoch, UInt};
        list.iter().copied().map(|(id, ms, ours)| super::Echo {
            id,
            made: ms.map(|ms| MilliSecondsSinceUnixEpoch(UInt::from(ms))),
            ours,
        })
    }

    fn at(ms: u32) -> matrix_sdk::ruma::MilliSecondsSinceUnixEpoch {
        matrix_sdk::ruma::MilliSecondsSinceUnixEpoch(matrix_sdk::ruma::UInt::from(ms))
    }

    #[test]
    fn reply_follows_its_own_echo() {
        let list = [
            ("mine", Some(100), false),
            ("other", Some(101), false),
            ("reaction", None, false),
        ];
        assert_eq!(super::own_echo(echoes(&list), at(100)), Some("mine"));
        assert_eq!(super::own_echo(echoes(&[]), at(100)), None);
    }

    #[test]
    fn only_own_echo_counts() {
        use matrix_sdk::send_queue::RoomSendQueueUpdate as U;
        let none_match = [("a", Some(90), false), ("b", Some(95), false)];
        assert_eq!(super::own_echo(echoes(&none_match), at(100)), None);
        let mine = matrix_sdk::ruma::OwnedTransactionId::from("mine");
        let cancel = |id: &str| U::CancelledLocalEvent {
            transaction_id: id.into(),
        };
        assert_eq!(
            super::settled(&cancel("mine"), &mine),
            Some(super::Delivery::Failed)
        );
        assert_eq!(super::settled(&cancel("other"), &mine), None);
    }

    #[test]
    fn only_new_events_are_echoes() {
        use matrix_sdk::send_queue::RoomSendQueueUpdate as U;
        let cancel = U::CancelledLocalEvent {
            transaction_id: "t".into(),
        };
        assert!(super::echo_of(&cancel, "hi").is_none());
    }

    // With same-millisecond sends, the echo with our text wins even if the other send's echo
    // is newer.
    #[test]
    fn own_echo_wins_millisecond_tie() {
        let list = [("mine", Some(100), true), ("other", Some(100), false)];
        assert_eq!(super::own_echo(echoes(&list), at(100)), Some("mine"));
        let list = [("other", Some(100), false), ("mine", Some(100), true)];
        assert_eq!(super::own_echo(echoes(&list), at(100)), Some("mine"));
    }

    #[test]
    fn queued_message_holds_its_text() {
        let content = matrix_sdk::ruma::events::AnyMessageLikeEventContent::RoomMessage(
            super::super::send::markdown_with_mentions("on **my** way".to_owned()),
        );
        let queued =
            matrix_sdk::store::SerializableEventContent::new(&content).expect("it serializes");
        assert!(super::has_body(&queued, "on **my** way"));
        assert!(!super::has_body(&queued, "on my way"));
    }

    use super::{resend_pause, MAX_RESEND_PAUSE};

    mod delivery {
        use std::time::Duration;

        use matrix_sdk::ruma::{event_id, room_id};
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use matrix_sdk_test::async_test;
        use wiremock::ResponseTemplate;

        use super::super::{await_delivery, send_text_tracked, Delivery};
        use matrix_sdk::ruma::OwnedTransactionId;
        use matrix_sdk::send_queue::RoomSendQueueUpdate;
        use tokio::sync::broadcast;

        async fn room(server: &MatrixMockServer) -> matrix_sdk::Room {
            crate::test_support::mock_plain_room(server, room_id!("!r:localhost")).await
        }

        #[async_test]
        async fn test_reply_that_goes_is_sent() {
            let server = MatrixMockServer::new().await;
            let room = room(&server).await;
            server
                .mock_room_send()
                .ok(event_id!("$sent"))
                .mock_once()
                .mount()
                .await;
            let delivery = send_text_tracked(&room, "hi".into(), Duration::from_secs(10)).await;
            assert_eq!(delivery, Delivery::Sent);
        }

        #[async_test]
        async fn test_early_cancel_fails_delivery() {
            let server = MatrixMockServer::new().await;
            let room = room(&server).await;
            let queue = room.send_queue();
            let (_feed, mut updates) = broadcast::channel(4);
            let mine = OwnedTransactionId::from("mine");
            let early = vec![RoomSendQueueUpdate::CancelledLocalEvent {
                transaction_id: mine.clone(),
            }];
            let fate = await_delivery(&mut updates, early, &queue, &mine).await;
            assert_eq!(fate, Delivery::Failed);
        }

        #[async_test]
        async fn test_closed_feed_fails_delivery() {
            let server = MatrixMockServer::new().await;
            let room = room(&server).await;
            let queue = room.send_queue();
            let (feed, mut updates) = broadcast::channel::<RoomSendQueueUpdate>(4);
            drop(feed);
            let mine = OwnedTransactionId::from("mine");
            let fate = await_delivery(&mut updates, Vec::new(), &queue, &mine).await;
            assert_eq!(fate, Delivery::Failed);
        }

        #[async_test]
        async fn test_refused_reply_fails() {
            let server = MatrixMockServer::new().await;
            let room = room(&server).await;
            server
                .mock_room_send()
                .respond_with(ResponseTemplate::new(403).set_body_json(serde_json::json!({
                    "errcode": "M_FORBIDDEN",
                    "error": "No"
                })))
                .mount()
                .await;
            let delivery = send_text_tracked(&room, "hi".into(), Duration::from_secs(10)).await;
            assert_eq!(delivery, Delivery::Failed);
        }

        #[async_test]
        async fn test_send_past_limit_reports_waiting() {
            let server = MatrixMockServer::new().await;
            let room = room(&server).await;
            server
                .mock_room_send()
                .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(5)))
                .mount()
                .await;
            let delivery = send_text_tracked(&room, "hi".into(), Duration::from_millis(200)).await;
            assert_eq!(delivery, Delivery::Waiting);
        }
    }

    #[test]
    fn resend_pause_doubles_per_failure() {
        assert_eq!(resend_pause(None, 1), Duration::from_secs(2));
        assert_eq!(resend_pause(None, 2), Duration::from_secs(4));
        assert_eq!(resend_pause(None, 4), Duration::from_secs(16));
    }

    #[test]
    fn pause_has_ceiling() {
        assert_eq!(resend_pause(None, 30), MAX_RESEND_PAUSE);
        assert_eq!(resend_pause(None, u32::MAX), MAX_RESEND_PAUSE);
    }

    #[test]
    fn rate_limit_sets_pause() {
        let asked = Duration::from_secs(9);
        assert_eq!(resend_pause(Some(asked), 1), asked);
        assert_eq!(
            resend_pause(Some(Duration::from_hours(2)), 1),
            MAX_RESEND_PAUSE
        );
        // A zero pause spins on a server that answers at once.
        assert_eq!(
            resend_pause(Some(Duration::ZERO), 1),
            Duration::from_secs(1)
        );
    }

    #[test]
    fn no_failure_counts_as_first() {
        assert_eq!(resend_pause(None, 0), Duration::from_secs(2));
    }
}
