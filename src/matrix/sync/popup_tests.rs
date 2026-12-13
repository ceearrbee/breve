//! Pop-up switches don't affect the sound cue.

use matrix_sdk::ruma::room_id;
use matrix_sdk_test::async_test;

use super::*;
use crate::matrix::notifications::NoticeKind;

fn notification(is_call: bool) -> Notification {
    Notification {
        room_id: room_id!("!room:localhost").to_owned(),
        title: String::new(),
        room_name: String::new(),
        body: String::new(),
        kind: if is_call {
            NoticeKind::Call { ring: false }
        } else {
            NoticeKind::Message { mention: true }
        },
        sender_avatar: None,
        message_image: None,
        room_avatar: None,
        event_id: None,
        sender: String::new(),
        sender_id: String::new(),
        timestamp_ms: 0,
        content: String::new(),
        emote: false,
    }
}

#[test]
fn popup_wanted_follows_switches() {
    assert!(popup_wanted(&notification(false), true, true, 0));
    assert!(!popup_wanted(&notification(false), false, true, 0));
    assert!(popup_wanted(&notification(true), true, true, 0));
    assert!(!popup_wanted(&notification(true), true, false, 0));
}

#[test]
fn popup_wanted_sheds_plain_backlog() {
    let mut plain = notification(false);
    plain.kind = NoticeKind::Message { mention: false };
    assert!(popup_wanted(&plain, true, true, NOTICE_BACKLOG));
    assert!(!popup_wanted(&plain, true, true, NOTICE_BACKLOG + 1));
    let mention = notification(false);
    assert!(popup_wanted(&mention, true, true, NOTICE_BACKLOG + 1));
}

async fn cues_of(commands: Vec<NotifCommand>, enabled: bool, call_notices: bool) -> Vec<SoundPing> {
    let (command_tx, command_rx) = mpsc::unbounded_channel();
    let (open_tx, _open_rx) = mpsc::unbounded_channel();
    let (sound_tx, mut sound_rx) = mpsc::unbounded_channel();
    for command in commands {
        command_tx.send(command).expect("the task listens");
    }
    drop(command_tx);
    let switches = PopupSwitches {
        enabled: Arc::new(AtomicBool::new(enabled)),
        call_notices: Arc::new(AtomicBool::new(call_notices)),
    };
    tokio::time::timeout(
        Duration::from_secs(10),
        run_notifications(command_rx, open_tx, switches, sound_tx),
    )
    .await
    .expect("the task ends with its channel");
    let mut cues = Vec::new();
    while let Ok(cue) = sound_rx.try_recv() {
        cues.push(cue);
    }
    cues
}

#[async_test]
async fn test_popups_off_emits_cue() {
    let cues = cues_of(
        vec![NotifCommand::Show(Box::new(notification(false)))],
        false,
        true,
    )
    .await;
    assert_eq!(cues.len(), 1);
    assert_eq!(cues[0].kind, NoticeKind::Message { mention: true });
}

#[async_test]
async fn test_call_notice_off_sends_cue() {
    let cues = cues_of(
        vec![NotifCommand::Show(Box::new(notification(true)))],
        false,
        false,
    )
    .await;
    assert_eq!(cues.len(), 1);
    assert_eq!(cues[0].kind, NoticeKind::Call { ring: false });
}

#[async_test]
async fn test_clearing_sends_no_cue() {
    let cues = cues_of(
        vec![NotifCommand::Clear(room_id!("!room:localhost").to_owned())],
        false,
        true,
    )
    .await;
    assert!(cues.is_empty());
}

#[async_test]
async fn test_ending_session_stops_notification_task() {
    let (command_tx, command_rx) = mpsc::unbounded_channel();
    let (open_tx, _open_rx) = mpsc::unbounded_channel();
    let (sound_tx, mut sound_rx) = mpsc::unbounded_channel();
    command_tx
        .send(NotifCommand::ClearAll)
        .expect("the task listens");
    command_tx
        .send(NotifCommand::Show(Box::new(notification(false))))
        .expect("the task listens");
    let switches = PopupSwitches {
        enabled: Arc::new(AtomicBool::new(true)),
        call_notices: Arc::new(AtomicBool::new(true)),
    };
    tokio::time::timeout(
        Duration::from_secs(10),
        run_notifications(command_rx, open_tx, switches, sound_tx),
    )
    .await
    .expect("the task ends at the end of the session, with a sender alive");
    assert!(sound_rx.try_recv().is_err(), "no cue");
    drop(command_tx);
}

#[test]
fn test_withdrawing_reaches_task_once() {
    let (queue, mut commands) = mpsc::unbounded_channel();
    *crate::support::locks::lock(&NOTICE_QUEUE) = Some(queue);
    withdraw_notifications();
    assert!(matches!(commands.try_recv(), Ok(NotifCommand::ClearAll)));
    withdraw_notifications();
    assert!(commands.try_recv().is_err());
    withdraw_notifications();
}

// A sign-out between the generation read and the start must not take the next session's notice
// queue or sync the old client.
#[async_test]
async fn test_starting_ended_session_does_nothing() {
    let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    crate::matrix::set_session_active(true);
    let generation = crate::matrix::current_session_generation();
    crate::matrix::retire_session_generation();
    let (next, mut next_rx) = mpsc::unbounded_channel();
    *crate::support::locks::lock(&NOTICE_QUEUE) = Some(next);
    let switch = || Arc::new(AtomicBool::new(true));
    let started = start(
        client,
        "online".to_owned(),
        switch(),
        switch(),
        switch(),
        generation,
    )
    .await;
    crate::matrix::set_session_active(false);
    assert!(matches!(started, Err(SyncError::Ended)));
    withdraw_notifications();
    assert!(
        matches!(next_rx.try_recv(), Ok(NotifCommand::ClearAll)),
        "next queue stays"
    );
}
