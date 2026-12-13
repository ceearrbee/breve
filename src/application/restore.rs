//! Startup: opens the saved session or explains why it didn't open.
//! A failed open shows Try Again, as a new sign-in can delete the saved session.

use super::*;
use crate::matrix::{FailureKind, SessionError};
use crate::support::generation::Generation;

// A saved session whose stores are gone isn't opened. The sign-in form shows, the keyring item
// stays, and a sign-in replaces it only after asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RestoreRoute {
    Session,
    Login,
    Failed(FailureKind),
}

/// True only when a saved session was read.
pub(super) fn should_show_opening_session<T>(read: &Result<Option<T>, SessionError>) -> bool {
    matches!(read, Ok(Some(_)))
}

thread_local! {
    // The number of the newest start attempt. Try Again on a slow start begins a second attempt
    // while the first can still finish.
    static ATTEMPT: Generation = Generation::default();
}

thread_local! {
    // The task that opens the newest attempt. Two clients on one store would write its crypto
    // state at the same time.
    static OPENING: std::cell::RefCell<Option<tokio::task::AbortHandle>> =
        const { std::cell::RefCell::new(None) };
}

// Runs `open` for `attempt` and stops the task of an older attempt. Returns `None` if `attempt`
// isn't the newest, or if a newer attempt stopped it.
async fn open_alone<T: Send + 'static>(
    attempt: u64,
    open: impl std::future::Future<Output = T> + Send + 'static,
) -> Option<T> {
    if !is_newest(attempt) {
        return None;
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    let task = crate::support::runtime::spawn_abortable(async move {
        let _ = tx.send(open.await);
    });
    if let Some(older) = OPENING.with(|opening| opening.replace(Some(task))) {
        older.abort();
    }
    rx.await.ok()
}

fn begin_attempt() -> u64 {
    ATTEMPT.with(Generation::bump)
}

fn is_newest(attempt: u64) -> bool {
    ATTEMPT.with(|attempts| attempts.is_current(attempt))
}

// Runs `keep` on an opened session. Returns `None` if `attempt` is no longer the newest. Such an
// attempt keeps nothing, takes no session generation and installs no token persistence.
fn settle<O, T>(
    attempt: u64,
    result: Result<Option<O>, SessionError>,
    keep: impl FnOnce(O) -> T,
) -> Option<Result<Option<T>, SessionError>> {
    is_newest(attempt).then(|| result.map(|opened| opened.map(keep)))
}

pub(super) fn restore_route<T>(result: &Result<Option<T>, SessionError>) -> RestoreRoute {
    match result {
        Ok(Some(_)) => RestoreRoute::Session,
        Ok(None) => RestoreRoute::Login,
        Err(error) => RestoreRoute::Failed(error.kind()),
    }
}

impl MatrixClientApplication {
    pub(super) fn setup_restore_actions(&self, window: &MatrixClientWindow) {
        let retry = gio::SimpleAction::new("retry-restore", None);
        retry.connect_activate(glib::clone!(
            #[weak(rename_to = app)]
            self,
            #[weak]
            window,
            move |_, _| app.restore_session(&window)
        ));
        self.add_action(&retry);

        let sign_in = gio::SimpleAction::new("sign-in-again", None);
        sign_in.connect_activate(weak!(window, move |_, _| window.show_login()));
        self.add_action(&sign_in);

        let keyring = gio::SimpleAction::new("keyring-setup", None);
        keyring.connect_activate(weak!(self as app, move |_, _| {
            if let Some(window) = app.active_window() {
                crate::shell::keyring_setup::present(&window);
            }
        }));
        self.add_action(&keyring);
    }

    pub(super) fn restore_session(&self, window: &MatrixClientWindow) {
        let attempt = begin_attempt();
        window.show_loading();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = app)]
            self,
            #[weak]
            window,
            async move {
                let read =
                    crate::support::runtime::spawn_tokio_try(crate::matrix::read_saved_session())
                        .await;
                if should_show_opening_session(&read) && is_newest(attempt) {
                    window.show_opening_session();
                }
                let result = match read {
                    Ok(Some(saved)) => {
                        let Some(opened) =
                            open_alone(attempt, crate::matrix::open_saved_session(saved)).await
                        else {
                            tracing::info!("start attempt ended without result");
                            return;
                        };
                        opened.map(Some)
                    }
                    Ok(None) => Ok(None),
                    Err(error) => Err(error),
                };
                let Some(result) = settle(attempt, result, crate::matrix::OpenedSession::keep)
                else {
                    tracing::info!("dropped result of older start attempt");
                    return;
                };
                match (restore_route(&result), result) {
                    (RestoreRoute::Session, Ok(Some(client))) => {
                        crate::support::metrics::reach(
                            crate::support::metrics::Mark::SessionRestored,
                        );
                        tracing::info!(
                            user = ?client.user_id().map(crate::logging::scoped),
                            "restored session"
                        );
                        app.start_session(&window, client);
                    }
                    (RestoreRoute::Failed(kind), Err(error)) => {
                        tracing::warn!(%error, "failed to restore session");
                        // The sign-in form explains it too, for a user who goes on to sign in.
                        window.login_view().explain_return(
                            crate::shell::login::Return::RestoreFailed(kind),
                            None,
                            None,
                        );
                        window.show_restore_failed(
                            &crate::shell::login::failure_message(kind),
                            kind == crate::matrix::FailureKind::NoKeyring,
                        );
                    }
                    _ => {
                        tracing::info!("no saved session");
                        window.show_login();
                    }
                }
            }
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::{begin_attempt, is_newest, restore_route, settle, RestoreRoute};

    #[test]
    fn late_attempt_is_discarded() {
        let first = begin_attempt();
        let second = begin_attempt();
        let kept = std::cell::Cell::new(0);
        let keep = |session: u8| {
            kept.set(kept.get() + 1);
            session
        };
        assert!(settle(first, Ok(Some(1_u8)), keep).is_none());
        assert_eq!(kept.get(), 0, "late attempt keeps nothing");
        let newest = settle(second, Ok(Some(2_u8)), keep).expect("the newest settles");
        assert_eq!(newest.ok().flatten(), Some(2));
        assert_eq!(kept.get(), 1);
    }

    #[test]
    fn newer_open_stops_older_one() {
        struct Dropped(std::sync::Arc<std::sync::atomic::AtomicBool>);
        impl Drop for Dropped {
            fn drop(&mut self) {
                self.0.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        let rt = crate::test_support::current_runtime();
        rt.block_on(async {
            let stopped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let guard = Dropped(stopped.clone());
            let first = super::begin_attempt();
            let older = super::open_alone(first, async move {
                let _guard = guard;
                std::future::pending::<u8>().await
            });
            // The newer attempt begins only after the older open starts running.
            let newer = async {
                tokio::task::yield_now().await;
                let second = super::begin_attempt();
                super::open_alone(second, async { 2_u8 }).await
            };
            let older = tokio::time::timeout(std::time::Duration::from_secs(5), older);
            let (older, newer) = tokio::join!(older, newer);
            assert_eq!(older, Ok(None), "older open stopped");
            assert_eq!(newer, Some(2));
            // The worker can close the channel before it drops the rest of the aborted future.
            let dropped = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                while !stopped.load(std::sync::atomic::Ordering::SeqCst) {
                    tokio::task::yield_now().await;
                }
            });
            assert!(dropped.await.is_ok(), "older future dropped");
        });
    }

    #[test]
    fn late_older_attempt_opens_nothing() {
        let rt = crate::test_support::current_runtime();
        rt.block_on(async {
            let older = super::begin_attempt();
            let newest = super::begin_attempt();
            let (tx, rx) = tokio::sync::oneshot::channel::<u8>();
            let open = super::open_alone(newest, async move { rx.await.unwrap_or(0) });
            let late = async {
                let ran = super::open_alone(older, async { 1_u8 }).await;
                tx.send(2).ok();
                ran
            };
            let (open, late) = tokio::join!(open, late);
            assert_eq!(late, None);
            assert_eq!(open, Some(2), "the newest open continues");
        });
    }

    #[test]
    fn only_newest_attempt_routes() {
        let first = begin_attempt();
        assert!(is_newest(first));
        let second = begin_attempt();
        assert!(!is_newest(first));
        assert!(is_newest(second));
    }
    use crate::matrix::{FailureKind, SessionError};

    #[test]
    fn failed_restore_skips_sign_in() {
        let failures = [
            SessionError::Io(std::io::Error::other("locked")),
            SessionError::NoSession,
            SessionError::Cancelled,
        ];
        for error in failures {
            let result: Result<Option<()>, SessionError> = Err(error);
            assert!(matches!(restore_route(&result), RestoreRoute::Failed(_)));
        }
        let io: Result<Option<()>, SessionError> =
            Err(SessionError::Io(std::io::Error::other("gone")));
        assert_eq!(
            restore_route(&io),
            RestoreRoute::Failed(FailureKind::StoredSession)
        );
    }

    #[test]
    fn saved_session_gets_opening_page() {
        use super::should_show_opening_session;
        assert!(should_show_opening_session(&Ok::<_, SessionError>(
            Some(())
        )));
        assert!(!should_show_opening_session(&Ok::<_, SessionError>(
            None::<()>
        )));
        assert!(!should_show_opening_session(&Err::<Option<()>, _>(
            SessionError::NoSession
        )));
    }

    #[test]
    fn saved_session_decides_login_route() {
        assert_eq!(
            restore_route(&Ok::<_, SessionError>(None::<()>)),
            RestoreRoute::Login
        );
        assert_eq!(
            restore_route(&Ok::<_, SessionError>(Some(()))),
            RestoreRoute::Session
        );
    }
}
