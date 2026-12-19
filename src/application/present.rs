//! Dialogs over a window, such as About, Settings and incoming SAS verification requests.
//! Settings and the account page reuse one window each and raise it on reopen.

use super::*;

/// About is also the help hub.
pub(super) fn present_about(parent: &MatrixClientWindow) {
    crate::dialogs::about::present(parent);
}

pub(super) fn present_preferences(
    parent: &MatrixClientWindow,
    client: Option<Client>,
    page: Option<&str>,
) -> crate::preferences::Preferences {
    use crate::support::one_window;
    let raised = one_window::raise::<crate::preferences::Preferences>("settings");
    let dialog = if let Some(dialog) = raised {
        // A window opened before sign-in takes the session now. A window for an account
        // that signed out closes, and a new one opens for this session.
        match client {
            Some(client) if !dialog.has_client() => {
                dialog.set_client(client);
                dialog
            }
            Some(client) if !dialog.has_session_of(&client) => {
                dialog.close();
                let fresh = crate::preferences::Preferences::default();
                fresh.set_client(client);
                fresh.present_for(parent);
                one_window::remember("settings", &fresh);
                fresh
            }
            _ => dialog,
        }
    } else {
        let dialog = crate::preferences::Preferences::default();
        if let Some(client) = client {
            dialog.set_client(client);
        }
        dialog.present_for(parent);
        one_window::remember("settings", &dialog);
        dialog
    };
    if let Some(page) = page {
        dialog.show_page(page);
    }
    dialog
}

/// Opens Settings at an account page: `account`, `devices` or `encryption`.
pub(super) fn present_account(
    parent: &MatrixClientWindow,
    client: Client,
    page: &str,
) -> crate::preferences::Preferences {
    present_preferences(parent, Some(client), Some(page))
}

/// Accepts an incoming SAS verification request and shows it over `window`. The window may be
/// hidden, which is why it also sends a desktop notification.
pub(super) fn present_incoming_verification(
    window: &MatrixClientWindow,
    client: Client,
    request: crate::matrix::IncomingVerification,
    closed: impl Fn() + 'static,
) {
    let requester = (!request.own).then(|| {
        let name = request
            .name
            .clone()
            .or_else(|| crate::matrix::user_display_name(request.user_id.as_str()));
        crate::dialogs::verification::requester_label(name.as_deref(), request.user_id.as_str())
    });
    if !(window.is_visible() && window.is_active()) {
        notify_verification(window, requester.as_deref());
    }
    let session = crate::matrix::current_session_generation();
    // The gate opens again on every path, a closed window included.
    let closed = std::rc::Rc::new(closed);
    let when_gone = std::rc::Rc::clone(&closed);
    crate::support::widgets::after_request(
        window,
        crate::support::runtime::spawn_tokio_try(async move {
            crate::matrix::accept_incoming(client, request.user_id, request.flow_id).await
        }),
        move |window, accepted| {
            // A sign-out during the accept leaves no dialog of the old account.
            if !crate::matrix::session_is(session) {
                (*closed)();
                return;
            }
            match accepted {
                Ok((updates, control)) => {
                    let dialog = crate::dialogs::verification::VerificationDialog::default();
                    dialog.set_requester(requester);
                    dialog.start(updates, control);
                    dialog.connect_closed(move |_| (*closed)());
                    dialog.present(Some(window));
                }
                Err(error) => {
                    (*closed)();
                    tracing::warn!(%error, "failed to accept verification");
                    window.toast(&gettextrs::gettext(
                        "Breve can't accept the verification request. Try again from the other device.",
                    ));
                }
            }
        },
        move |_| (*when_gone)(),
    );
}

// The button shows the window, where the dialog waits.
fn notify_verification(window: &MatrixClientWindow, requester: Option<&str>) {
    let (title, body) = crate::dialogs::verification::request_copy(requester);
    let button = gettextrs::gettext("Show");
    let (pressed, mut press) = tokio::sync::mpsc::unbounded_channel();
    crate::support::runtime::spawn_detached(async move {
        if let Err(error) = crate::matrix::show_action_notice(title, body, button, pressed).await {
            tracing::debug!(%error, "failed to show verification notification");
        }
    });
    crate::support::widgets::when_ready(
        window,
        async move { press.recv().await },
        |window, pressed| {
            if pressed.is_some() {
                window.set_visible(true);
                window.present();
            }
        },
    );
}
