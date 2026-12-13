//! Deactivates the account, except under OAuth, where the homeserver's own account page does it.

use adw::prelude::*;
use gtk::gio;

use super::AccountPages;
use crate::matrix::{AccountPage, Confirm, Proof};

impl AccountPages {
    pub(super) fn confirm_deactivate(&self) {
        let oauth = self
            .client()
            .is_some_and(|client| crate::matrix::uses_oauth(&client));
        self.deactivate_dialog(oauth).present(Some(self));
    }

    // With `oauth` set, the dialog omits options the homeserver's account page would ignore.
    fn deactivate_dialog(&self, oauth: bool) -> adw::AlertDialog {
        let copy = DeactivateCopy::new(oauth);
        let erase = gtk::CheckButton::with_label(&gettextrs::gettext(
            "Ask your homeserver to delete all your messages",
        ));
        let dialog = crate::support::widgets::confirm_dialog(
            &gettextrs::gettext("Deactivate your account?"),
            &copy.body,
            &copy.verb,
            adw::ResponseAppearance::Destructive,
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                #[strong]
                erase,
                move || window.begin_deactivate(erase.is_active())
            ),
        );
        if !oauth {
            dialog.set_extra_child(Some(&erase));
        }
        dialog
    }

    fn begin_deactivate(&self, erase: bool) {
        let Some(client) = self.client() else {
            return;
        };
        if crate::matrix::uses_oauth(&client) {
            self.open_account_page(AccountPage::Deactivate);
            return;
        }
        self.after_request(
            crate::support::runtime::spawn_tokio_try(async move {
                crate::matrix::begin_deactivate(&client, erase).await
            }),
            |result| matches!(result, Ok(Confirm::Done)),
            move |window, result| match result {
                Ok(Confirm::Done) => window.deactivated(),
                Ok(Confirm::Password { session }) => {
                    window.prove(erase, true, move |password| Proof::Password {
                        session: session.clone(),
                        password,
                    });
                }
                Ok(Confirm::Browser { session, url }) => {
                    crate::support::uri::open_server_page_from(window, &url);
                    window.prove(erase, false, move |_| Proof::Browser {
                        session: session.clone(),
                    });
                }
                Ok(Confirm::Unsupported | Confirm::Approve { .. }) => {
                    window.toast(&gettextrs::gettext(
                        "Your homeserver sent a request that Breve doesn't support.",
                    ));
                }
                Err(error) => window.deactivate_failed(&error.to_string()),
            },
        );
    }

    fn prove(&self, erase: bool, password: bool, proof: impl Fn(String) -> Proof + 'static) {
        let body = if password {
            gettextrs::gettext("Enter your account password to confirm.")
        } else {
            gettextrs::gettext("Confirm in your browser, then select Continue.")
        };
        let window = self.downgrade();
        let go = move |text: String| {
            if let Some(window) = window.upgrade() {
                window.finish_deactivate(erase, proof(text));
            }
        };
        let (heading, verb) = (
            gettextrs::gettext("Deactivate Account?"),
            gettextrs::gettext("Deactivate"),
        );
        let appearance = adw::ResponseAppearance::Destructive;
        if password {
            crate::support::password_dialog::password_dialog(&heading, &body, &verb, appearance, go)
        } else {
            crate::support::widgets::confirm_dialog(&heading, &body, &verb, appearance, move || {
                go(String::new());
            })
        }
        .present(Some(self));
    }

    fn finish_deactivate(&self, erase: bool, proof: Proof) {
        let Some(client) = self.client() else {
            return;
        };
        self.after_request(
            crate::support::runtime::spawn_tokio_try(async move {
                crate::matrix::finish_deactivate(&client, erase, proof).await
            }),
            Result::is_ok,
            |window, result| match result {
                Ok(()) => window.deactivated(),
                Err(error) => window.deactivate_failed(&error.to_string()),
            },
        );
    }

    // Awaits `work` and passes the value to `then` if the window is still open. If it closed and
    // `gone` holds for the value, the account is already gone, so this removes the session.
    fn after_request<T: 'static>(
        &self,
        work: impl std::future::Future<Output = T> + 'static,
        gone: impl FnOnce(&T) -> bool + 'static,
        then: impl FnOnce(&Self, T) + 'static,
    ) {
        let app = self.app();
        crate::support::widgets::after_request(self, work, then, move |value| {
            if gone(&value) {
                if let Some(app) = app {
                    app.activate_action("logout", None);
                }
            }
        });
    }

    fn deactivated(&self) {
        let window = self.root().and_downcast::<gtk::Window>();
        if let Some(app) = self.app() {
            app.activate_action("logout", None);
        }
        if let Some(window) = window {
            window.close();
        }
    }

    fn app(&self) -> Option<gio::Application> {
        self.root()
            .and_downcast::<gtk::Window>()
            .and_then(|window| window.application())
            .map(Cast::upcast)
            .or_else(gio::Application::default)
    }

    fn deactivate_failed(&self, error: &str) {
        crate::moderation::report_failure(
            self,
            &gettextrs::gettext("Couldn't deactivate account."),
            error,
        );
    }
}

#[derive(Debug, PartialEq, Eq)]
struct DeactivateCopy {
    body: String,
    verb: String,
}

impl DeactivateCopy {
    fn new(oauth: bool) -> Self {
        if oauth {
            return Self {
                body: gettextrs::gettext(
                    "Breve will open your homeserver's account page to deactivate your account. This can't be undone.",
                ),
                verb: gettextrs::gettext("Open Page"),
            };
        }
        Self {
            body: gettextrs::gettext(
                "You'll leave every room and all your devices will be signed out. This can't be undone.",
            ),
            verb: gettextrs::gettext("Deactivate"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oauth_deactivate_no_extra_choice() {
        skip_without_gtk!();
        let window = AccountPages::default();
        assert!(window.deactivate_dialog(true).extra_child().is_none());
        assert!(window.deactivate_dialog(false).extra_child().is_some());
    }

    #[test]
    fn text_follows_sign_in_method() {
        let page = DeactivateCopy::new(true);
        let here = DeactivateCopy::new(false);
        assert_ne!(page, here);
        assert!(page.body.contains("page"), "{}", page.body);
        assert!(here.body.contains("can't be undone"), "{}", here.body);
    }
}
