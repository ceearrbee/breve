//! Connection state for the buddy list banner, from [`SyncService::state`]. A short failure waits
//! out a grace period so an offline-mode flap doesn't flicker the banner. `sync.rs` recovers sync.

use std::time::Duration;

use matrix_sdk_ui::sync_service::{State, SyncService};
use tokio::sync::mpsc;

const GRACE: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Connection {
    Online,
    /// The network or homeserver is unreachable. Offline mode reconnects by itself.
    Offline,
    Lost,
    /// An admin locked the account (`M_USER_LOCKED`). The watcher retries with a growing
    /// pause, up to five minutes.
    Locked,
}

/// Data that couldn't load at a start with no network loads when this turns true.
pub(crate) fn reconnected(before: Connection, now: Connection) -> bool {
    before != Connection::Online && now == Connection::Online
}

/// Only a running sync shows the homeserver is reachable. Requests wait for it.
/// `None` means no sync report yet.
pub(crate) fn reachable(connection: Option<Connection>) -> bool {
    connection == Some(Connection::Online)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Update {
    Seen(Connection),
    Banner(Connection),
}

// `Idle` maps to `None` (a flap pause, logout or restart). The banner keeps what it shows.
fn connection_of(state: &State) -> Option<Connection> {
    match state {
        State::Running => Some(Connection::Online),
        State::Offline => Some(Connection::Offline),
        State::Error(error) if is_locked(error) => Some(Connection::Locked),
        State::Error(_) | State::Terminated => Some(Connection::Lost),
        State::Idle => None,
    }
}

fn is_locked(error: &matrix_sdk_ui::sync_service::Error) -> bool {
    use matrix_sdk::ruma::api::error::ErrorKind;
    use matrix_sdk_ui::encryption_sync_service::Error as Encryption;
    use matrix_sdk_ui::room_list_service::Error as RoomList;
    use matrix_sdk_ui::sync_service::Error;
    let (Error::RoomList(RoomList::SlidingSync(sdk))
    | Error::EncryptionSync(
        Encryption::SlidingSync(sdk) | Encryption::LockError(sdk) | Encryption::ClientError(sdk),
    )) = error
    else {
        return false;
    };
    matches!(sdk.client_api_error_kind(), Some(ErrorKind::UserLocked))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Show,
    // Start the grace period, and tell the banner at its end.
    Hold,
    // Nothing changes, and a running grace period is canceled.
    Keep,
}

// A locked account comes back online between two refusals, and its recovery waits for a check too.
fn step(shown: Connection, seen: Connection) -> Step {
    if seen == shown {
        Step::Keep
    } else if seen == Connection::Online && shown != Connection::Locked {
        Step::Show
    } else {
        Step::Hold
    }
}

// Whether to ask the homeserver who the account is at the end of a grace period. A failure
// can be a locked account (offline mode shows it as lost), and so can a recovery.
fn checks_lock(shown: Connection, pending: Connection) -> bool {
    pending != Connection::Online || shown == Connection::Locked
}

const LOCK_CHECK: Duration = Duration::from_secs(10);

async fn locked_now(client: &matrix_sdk::Client) -> bool {
    use matrix_sdk::ruma::api::error::ErrorKind;
    matches!(
        tokio::time::timeout(LOCK_CHECK, client.whoami()).await,
        Ok(Err(error)) if matches!(error.client_api_error_kind(), Some(ErrorKind::UserLocked))
    )
}

fn react(shown: Connection, seen: Connection) -> (Update, Step) {
    (Update::Seen(seen), step(shown, seen))
}

fn first_hold(state: &State) -> Option<Connection> {
    connection_of(state).filter(|seen| step(Connection::Online, *seen) == Step::Hold)
}

// The stream only delivers changes. A state that already holds is read here.
fn first_update(state: &State) -> Option<Update> {
    connection_of(state).map(Update::Seen)
}

pub(crate) fn banner_copy(connection: Connection) -> Option<(String, String)> {
    match connection {
        Connection::Online => None,
        Connection::Offline => Some((
            gettextrs::gettext("No connection. Breve reconnects when the network is available."),
            gettextrs::gettext("Try Now"),
        )),
        Connection::Lost => Some((
            gettextrs::gettext("The homeserver connection stopped. Breve will try again."),
            gettextrs::gettext("Try Now"),
        )),
        Connection::Locked => Some((
            gettextrs::gettext(
                "A homeserver admin locked your account. Breve tries again every few minutes.",
            ),
            gettextrs::gettext("Try Now"),
        )),
    }
}

pub(crate) fn status_word(connection: Connection) -> Option<String> {
    match connection {
        Connection::Online => None,
        Connection::Offline => Some(gettextrs::gettext("Offline")),
        Connection::Lost => Some(gettextrs::gettext("No Connection")),
        Connection::Locked => Some(gettextrs::gettext("Account Locked")),
    }
}

pub(crate) fn start_failed_word() -> String {
    gettextrs::gettext("Not Syncing")
}

pub(crate) fn start_failed_copy() -> (String, String) {
    (
        gettextrs::gettext("Breve can't start syncing, so the list of conversations stays empty."),
        gettextrs::gettext("Try Again"),
    )
}

/// Resolves at the first room-list load from the homeserver. Until then an empty list means
/// the rooms haven't arrived yet.
pub(crate) fn list_loaded(service: &SyncService) -> tokio::sync::oneshot::Receiver<()> {
    use matrix_sdk_ui::room_list_service::RoomListLoadingState;
    let (mut tx, rx) = tokio::sync::oneshot::channel();
    let rooms = service.room_list_service();
    crate::support::runtime::spawn_detached(async move {
        let Ok(list) = rooms.all_rooms().await else {
            return;
        };
        let mut states = list.loading_state();
        let loaded = async {
            if !matches!(states.get(), RoomListLoadingState::Loaded { .. }) {
                while let Some(state) = states.next().await {
                    if matches!(state, RoomListLoadingState::Loaded { .. }) {
                        break;
                    }
                }
            }
        };
        // A list that never loads mustn't hold the service after its window goes.
        tokio::select! {
            () = tx.closed() => {}
            () = loaded => {
                tx.send(()).ok();
            }
        }
    });
    rx
}

/// Sends each state at once as [`Update::Seen`], then the banner state after the grace period as
/// [`Update::Banner`], for the life of `service`'s state stream.
pub(crate) fn watch(service: &SyncService) -> mpsc::UnboundedReceiver<Update> {
    let (tx, rx) = mpsc::unbounded_channel();
    let mut states = service.state();
    let first_state = states.get();
    let first = first_update(&first_state);
    let first_held = first_hold(&first_state);
    let client = service.room_list_service().client().clone();
    crate::support::runtime::spawn_detached(async move {
        if let Some(first) = first {
            if tx.send(first).is_err() {
                return;
            }
        }
        let mut shown = Connection::Online;
        let mut held: Option<Connection> = first_held;
        loop {
            let state = match held {
                Some(pending) => tokio::select! {
                    state = states.next() => state,
                    () = tokio::time::sleep(GRACE) => {
                        held = None;
                        shown = if checks_lock(shown, pending) && locked_now(&client).await {
                            Connection::Locked
                        } else {
                            pending
                        };
                        if tx.send(Update::Banner(shown)).is_err() {
                            break;
                        }
                        continue;
                    }
                },
                None => states.next().await,
            };
            let Some(state) = state else { break };
            let Some(seen) = connection_of(&state) else {
                continue;
            };
            let (update, next) = react(shown, seen);
            if tx.send(update).is_err() {
                break;
            }
            match next {
                Step::Keep => held = None,
                Step::Hold => held = Some(seen),
                Step::Show => {
                    held = None;
                    shown = seen;
                    if tx.send(Update::Banner(shown)).is_err() {
                        break;
                    }
                }
            }
        }
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::{
        banner_copy, checks_lock, connection_of, first_hold, first_update, reachable, react,
        reconnected, step, Connection, Step, Update,
    };
    use matrix_sdk_ui::sync_service::State;

    #[test]
    fn startup_failure_waits_for_banner() {
        assert_eq!(first_hold(&State::Offline), Some(Connection::Offline));
        assert_eq!(first_hold(&State::Terminated), Some(Connection::Lost));
        assert_eq!(first_hold(&State::Running), None);
        assert_eq!(first_hold(&State::Idle), None);
    }

    #[test]
    fn idle_leaves_banner_alone() {
        assert_eq!(connection_of(&State::Idle), None);
        assert_eq!(connection_of(&State::Running), Some(Connection::Online));
        assert_eq!(connection_of(&State::Offline), Some(Connection::Offline));
        assert_eq!(connection_of(&State::Terminated), Some(Connection::Lost));
    }

    #[test]
    fn recovery_shows_now_failure_holds() {
        assert_eq!(step(Connection::Offline, Connection::Online), Step::Show);
        assert_eq!(step(Connection::Lost, Connection::Online), Step::Show);
        assert_eq!(step(Connection::Online, Connection::Offline), Step::Hold);
        assert_eq!(step(Connection::Offline, Connection::Lost), Step::Hold);
    }

    #[test]
    fn locked_account_checked_before_banner() {
        assert_eq!(step(Connection::Locked, Connection::Online), Step::Hold);
        assert!(checks_lock(Connection::Locked, Connection::Online));
        assert!(checks_lock(Connection::Online, Connection::Offline));
        assert!(!checks_lock(Connection::Offline, Connection::Online));
    }

    #[matrix_sdk_test::async_test]
    async fn test_whoami_locked_is_locked_account() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        assert!(!super::locked_now(&client).await, "no answer");
        wiremock::Mock::given(wiremock::matchers::path(
            "/_matrix/client/v3/account/whoami",
        ))
        .respond_with(wiremock::ResponseTemplate::new(401).set_body_json(
            serde_json::json!({"errcode": "M_USER_LOCKED", "error": "locked", "soft_logout": true}),
        ))
        .mount(server.server())
        .await;
        assert!(super::locked_now(&client).await);
    }

    #[test]
    fn same_connection_returns_keep() {
        for connection in [Connection::Online, Connection::Offline, Connection::Lost] {
            assert_eq!(step(connection, connection), Step::Keep);
        }
    }

    #[test]
    fn only_failure_has_banner() {
        assert!(banner_copy(Connection::Online).is_none());
        assert!(reconnected(Connection::Offline, Connection::Online));
        assert!(reconnected(Connection::Lost, Connection::Online));
        assert!(!reconnected(Connection::Online, Connection::Online));
        assert!(!reconnected(Connection::Online, Connection::Offline));
        let offline = banner_copy(Connection::Offline).expect("offline banner");
        let lost = banner_copy(Connection::Lost).expect("lost banner");
        let locked = banner_copy(Connection::Locked).expect("locked banner");
        assert_ne!(offline.0, lost.0);
        assert!(locked.0.contains("locked") && locked.0 != lost.0);
    }

    #[test]
    fn only_running_sync_reaches_homeserver() {
        assert!(!reachable(Some(Connection::Locked)));
        assert!(reachable(Some(Connection::Online)));
        assert!(!reachable(Some(Connection::Offline)));
        assert!(!reachable(Some(Connection::Lost)));
        assert!(!reachable(None), "no report yet");
    }

    #[test]
    fn locked_account_not_lost() {
        use crate::matrix::media_limiter::fixtures::api_error;
        use matrix_sdk::ruma::api::error::ErrorKind;
        use matrix_sdk::ruma::exports::http::StatusCode;
        use std::sync::Arc;
        let refused = |kind: ErrorKind| {
            State::Error(Arc::new(matrix_sdk_ui::sync_service::Error::RoomList(
                matrix_sdk_ui::room_list_service::Error::SlidingSync(api_error(
                    StatusCode::UNAUTHORIZED,
                    kind,
                    "no",
                )),
            )))
        };
        assert_eq!(
            connection_of(&refused(ErrorKind::UserLocked)),
            Some(Connection::Locked)
        );
        assert_eq!(
            connection_of(&refused(ErrorKind::Forbidden)),
            Some(Connection::Lost)
        );
    }

    #[test]
    fn failure_seen_banner_waits() {
        for failure in [Connection::Offline, Connection::Lost] {
            assert_eq!(
                react(Connection::Online, failure),
                (Update::Seen(failure), Step::Hold)
            );
        }
        assert_eq!(
            react(Connection::Offline, Connection::Online),
            (Update::Seen(Connection::Online), Step::Show)
        );
        assert_eq!(
            react(Connection::Offline, Connection::Offline),
            (Update::Seen(Connection::Offline), Step::Keep),
            "repeat keeps banner"
        );
    }

    #[test]
    fn state_at_watch_start_seen() {
        assert_eq!(
            first_update(&State::Running),
            Some(Update::Seen(Connection::Online))
        );
        assert_eq!(
            first_update(&State::Offline),
            Some(Update::Seen(Connection::Offline))
        );
        assert_eq!(first_update(&State::Idle), None);
    }
}
