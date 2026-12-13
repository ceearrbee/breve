//! Ends a session that the homeserver expired and explains why on the sign-in page.

use super::*;

impl MatrixClientApplication {
    pub(super) fn watch_session_expiry(&self, client: &Client) {
        let mut expired = crate::matrix::listen_session_expired(client);
        self.spawn_session_future(weak!(self as app, async move {
            let Some(soft_logout) = expired.recv().await else {
                return;
            };
            tracing::warn!(soft_logout, "session expired, returning to sign-in");
            let account = app.imp().session.borrow().as_ref().map(|client| {
                (
                    client.user_id().map(ToString::to_string),
                    client.homeserver().to_string(),
                )
            });
            app.imp().session.replace(None);
            // With no window open (a background run), the next window opens on the sign-in
            // page.
            let window = app.roster_window();
            let sync_service = app.end_session(window.as_ref(), super::teardown::Ending::Expired);
            let ended = crate::matrix::current_session_generation();
            let window = window.map(|window| window.downgrade());
            // `end_session` aborts this future and an aborted source isn't polled again.
            // The rest runs in a separate future.
            glib::spawn_future_local(async move {
                if let Some(service) = sync_service {
                    crate::support::runtime::spawn_tokio(async move {
                        crate::matrix::stop(&service).await;
                    })
                    .await
                    .unwrap_or_default();
                }
                // A sign-in during the stop owns the window now.
                if !crate::matrix::no_session_since(ended) {
                    return;
                }
                let (user_id, homeserver) = account.unzip();
                let account = (user_id.flatten(), homeserver);
                let Some(window) = window.and_then(|window| window.upgrade()) else {
                    // Keep the account so the next window can explain.
                    app.imp().expired_unseen.replace(Some(account));
                    return;
                };
                show_expired(&window, &account);
            });
        }));
    }

    /// Explains an expiry that happened with no window open and returns false if there was none.
    pub(super) fn explain_unseen_expiry(&self, window: &MatrixClientWindow) -> bool {
        let Some(account) = self.imp().expired_unseen.take() else {
            return false;
        };
        show_expired(window, &account);
        true
    }
}

fn show_expired(window: &MatrixClientWindow, account: &(Option<String>, Option<String>)) {
    window.roster_view().clear();
    window.show_login();
    window.login_view().explain_return(
        crate::shell::login::Return::Expired,
        account.0.as_deref(),
        account.1.as_deref(),
    );
}
