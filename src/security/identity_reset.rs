//! Identity reset on the Security page: confirmation, the homeserver's proof step and result.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::SecurityPage;
use crate::matrix::{Confirm, IdentityReset, Proof, RecoveryAffordance};

/// True when a backup exists that this device can't open. The user may have lost
/// the key and every other device.
pub(super) fn reset_offered(affordance: RecoveryAffordance) -> bool {
    matches!(
        affordance,
        RecoveryAffordance::Unlock | RecoveryAffordance::Reset
    )
}

// Never promise that no history is lost. The backup can hold keys for rooms this
// device never saw.
fn reset_body(has_encrypted_rooms: bool) -> String {
    if has_encrypted_rooms {
        gettextrs::gettext("Deletes your key backup and creates new encryption keys. You won't be able to read your encrypted history again, and your other devices will need to be verified again.")
    } else {
        gettextrs::gettext("Deletes your key backup and creates new encryption keys. This device has no encrypted rooms, but your backup may hold keys from other devices. You'll need to verify your other devices again.")
    }
}

impl SecurityPage {
    pub(super) fn reset_identity(&self) {
        let Some(client) = self.client() else {
            return;
        };
        // The answer can take seconds, and a second click meanwhile would open a second dialog.
        self.imp().reset_identity_button.set_sensitive(false);
        crate::support::widgets::on_tokio(
            self,
            async move { crate::matrix::has_encrypted_rooms(&client).await },
            |page, encrypted| {
                page.imp().reset_identity_button.set_sensitive(true);
                let Ok(encrypted) = encrypted else { return };
                page.confirm(
                    &gettextrs::gettext("Reset Identity?"),
                    &reset_body(encrypted),
                    &gettextrs::gettext("Reset"),
                    SecurityPage::begin_reset,
                );
            },
        );
    }

    fn begin_reset(&self) {
        let Some(client) = self.client() else {
            return;
        };
        crate::support::widgets::after_request(
            self,
            crate::support::runtime::spawn_tokio_try(async move {
                crate::matrix::begin_identity_reset(&client).await
            }),
            |window, result| match result {
                Ok((None, _)) => window.reset_done(Ok(())),
                Ok((Some(reset), confirm)) => window.prove_reset(reset, confirm),
                Err(error) => window.reset_done(Err(error.to_string())),
            },
            // Nobody is left to give the proof, so the reset stops.
            |result| match result {
                Ok((None, _)) => reset_apart(Ok(())),
                Ok((Some(reset), _)) => crate::support::runtime::spawn_detached(
                    crate::matrix::cancel_identity_reset(reset),
                ),
                Err(error) => reset_apart(Err(error.to_string())),
            },
        );
    }

    fn prove_reset(&self, reset: IdentityReset, confirm: Confirm) {
        match confirm {
            Confirm::Done => self.finish_reset(reset, None),
            Confirm::Password { session } => self.ask(
                reset,
                &gettextrs::gettext("Enter your account password to confirm."),
                true,
                move |password| {
                    Some(Proof::Password {
                        session: session.clone(),
                        password,
                    })
                },
            ),
            Confirm::Browser { session, url } => {
                crate::support::uri::open_server_page_from(self, &url);
                self.ask(
                    reset,
                    &gettextrs::gettext("Confirm the reset in your browser, then select Continue."),
                    false,
                    move |_| {
                        Some(Proof::Browser {
                            session: session.clone(),
                        })
                    },
                );
            }
            Confirm::Approve { url } => {
                crate::support::uri::open_server_page_from(self, &url);
                crate::support::widgets::toast_near(
                    self,
                    &gettextrs::gettext("Approve the reset in your browser to continue…"),
                );
                self.finish_reset(reset, None);
            }
            Confirm::Unsupported => {
                crate::support::runtime::spawn_detached(crate::matrix::cancel_identity_reset(
                    reset,
                ));
                self.reset_done(Err(gettextrs::gettext(
                    "Your homeserver sent a request that Breve doesn't support.",
                )));
            }
        }
    }

    fn ask(
        &self,
        reset: IdentityReset,
        body: &str,
        password: bool,
        proof: impl Fn(String) -> Option<Proof> + 'static,
    ) {
        let (heading, verb) = (
            gettextrs::gettext("Reset Identity?"),
            gettextrs::gettext("Continue"),
        );
        let appearance = adw::ResponseAppearance::Destructive;
        let (window, held) = (self.downgrade(), reset.clone());
        let go = move |text: String| match window.upgrade() {
            Some(window) => window.finish_reset(held.clone(), proof(text)),
            None => cancel(held.clone()),
        };
        let dialog = if password {
            crate::support::password_dialog::password_dialog(&heading, body, &verb, appearance, go)
        } else {
            crate::support::widgets::confirm_dialog(&heading, body, &verb, appearance, move || {
                go(String::new());
            })
        };
        dialog.connect_response(None, move |_, response| {
            if response != "confirm" {
                cancel(reset.clone());
            }
        });
        dialog.present(Some(self));
    }

    fn finish_reset(&self, reset: IdentityReset, proof: Option<Proof>) {
        let Some(client) = self.client() else {
            return;
        };
        crate::support::widgets::after_request(
            self,
            crate::support::runtime::spawn_tokio_try(async move {
                crate::matrix::finish_identity_reset(&client, reset, proof).await
            }),
            |window, result| window.reset_done(result.map_err(|error| error.to_string())),
            |result| reset_apart(result.map_err(|error| error.to_string())),
        );
    }

    fn reset_done(&self, result: Result<(), String>) {
        crate::support::widgets::toast_near(self, &reset_message(result));
        self.refresh_status();
    }
}

fn reset_message(result: Result<(), String>) -> String {
    match result {
        Ok(()) => gettextrs::gettext("Identity reset. Turn on recovery to back up your new keys."),
        Err(error) => {
            tracing::warn!(%error, "identity reset failed");
            let reason = crate::domain::error_text::known_reason(&error)
                .unwrap_or_else(|| gettextrs::gettext("See the log for details."));
            format!(
                "{} {reason}",
                gettextrs::gettext("The reset didn't complete.")
            )
        }
    }
}

fn cancel(reset: IdentityReset) {
    crate::support::runtime::spawn_detached(crate::matrix::cancel_identity_reset(reset));
}

fn reset_apart(result: Result<(), String>) {
    super::show_apart(
        &gettextrs::gettext("Identity Reset"),
        &reset_message(result),
        None,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_reset_names_reason() {
        let text = reset_message(Err("[403 / M_FORBIDDEN] Invalid password".into()));
        assert!(text.ends_with(&crate::domain::error_text::reason("M_FORBIDDEN")));
    }

    #[test]
    fn reset_offered_when_backup_unopenable() {
        assert!(reset_offered(RecoveryAffordance::Unlock));
        assert!(reset_offered(RecoveryAffordance::Reset));
    }

    #[test]
    fn reset_text_never_claims_history() {
        let encrypted = reset_body(true);
        let plain = reset_body(false);
        assert_ne!(encrypted, plain);
        assert!(encrypted.contains("won't be able to read"));
        assert!(!plain.contains("no history is lost"));
        assert!(plain.contains("backup may hold keys"));
        assert!(encrypted.contains("verified") && plain.contains("verify"));
    }

    #[test]
    fn reset_hidden_without_lost_key() {
        assert!(!reset_offered(RecoveryAffordance::None));
        assert!(!reset_offered(RecoveryAffordance::Create));
        assert!(!reset_offered(RecoveryAffordance::Checking));
    }
}
