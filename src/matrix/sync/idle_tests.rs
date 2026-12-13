use super::{idle_action, IdleAction};

#[test]
fn ended_session_retires_watcher() {
    assert_eq!(idle_action(false, true), IdleAction::Retire);
    assert_eq!(idle_action(false, false), IdleAction::Retire);
}

#[test]
fn missing_server_retried_after_gap() {
    use super::{portal_retry_due, Duration, PORTAL_RETRY_GAP};
    assert!(portal_retry_due(false, false, PORTAL_RETRY_GAP));
    assert!(!portal_retry_due(false, false, Duration::from_secs(5)));
    assert!(!portal_retry_due(false, true, PORTAL_RETRY_GAP));
    assert!(!portal_retry_due(true, false, PORTAL_RETRY_GAP));
}

#[test]
fn requested_idle_state_is_kept() {
    assert_eq!(idle_action(true, true), IdleAction::Keep);
}

#[test]
fn unrequested_idle_state_restarts_sync() {
    assert_eq!(idle_action(true, false), IdleAction::Restart);
}
