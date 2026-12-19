//! Signed-out messages group of the Security page has a switch for a dehydrated device (MSC3814)
//! and a renew button. The page asks for the recovery key, uses it once and doesn't keep it.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::SecurityPage;
use crate::domain::dehydrated::{offered, standing, started_message};
use crate::matrix::EncryptionError;

impl SecurityPage {
    pub(super) fn connect_dehydrated(&self) {
        let imp = self.imp();
        imp.dehydrated_row
            .connect_active_notify(weak!(self as page, move |row| page
                .dehydrated_toggled(row.is_active())));
        imp.dehydrated_renew_button
            .connect_clicked(weak!(self as page, move |_| page.ask_dehydration_key()));
    }

    /// Shown only when recovery is unlocked here and the homeserver supports dehydrated devices.
    pub(super) fn show_dehydrated(&self, recovery_ready: bool) {
        let client = self.client().filter(|_| recovery_ready);
        let Some(client) = client else {
            self.imp().dehydrated_group.set_visible(false);
            return;
        };
        crate::support::widgets::on_tokio(
            self,
            async move { crate::matrix::dehydration_supported(&client).await },
            move |page, supported| {
                let shown = offered(recovery_ready, supported.unwrap_or_default());
                page.imp().dehydrated_group.set_visible(shown);
                if shown {
                    page.fill_dehydrated();
                }
            },
        );
    }

    fn fill_dehydrated(&self) {
        let Some(client) = self.client() else {
            return;
        };
        let user = client
            .user_id()
            .map(ToString::to_string)
            .unwrap_or_default();
        let state = standing(
            &crate::settings::DEHYDRATED_DEVICE_USER.get(),
            &user,
            crate::matrix::dehydrated_renewing(&client),
        );
        let imp = self.imp();
        imp.dehydrated_busy.set(true);
        imp.dehydrated_row.set_active(state.on());
        imp.dehydrated_busy.set(false);
        imp.dehydrated_row
            .set_subtitle(&glib::markup_escape_text(&state.subtitle()));
        imp.dehydrated_renew_row.set_visible(state.offers_renew());
    }

    fn dehydrated_toggled(&self, active: bool) {
        if self.imp().dehydrated_busy.get() {
            return;
        }
        if active {
            self.ask_dehydration_key();
        } else {
            self.ask_dehydration_off();
        }
    }

    fn lock_dehydrated(&self, locked: bool) {
        let imp = self.imp();
        imp.dehydrated_row.set_sensitive(!locked);
        imp.dehydrated_renew_button.set_sensitive(!locked);
    }

    fn ask_dehydration_key(&self) {
        use crate::support::password_dialog as fields_of;
        let entry = fields_of::password_row(&gettextrs::gettext("Recovery key"));
        let field = entry.clone();
        let page = self.downgrade();
        let dialog = crate::support::widgets::confirm_dialog(
            &gettextrs::gettext("Receive Messages While Signed Out?"),
            &gettextrs::gettext(
                "Breve uses your recovery key once and doesn't store it. Your homeserver then receives message keys for you while you're signed out.",
            ),
            &gettextrs::gettext("Turn On"),
            adw::ResponseAppearance::Suggested,
            move || {
                if let Some(page) = page.upgrade() {
                    page.begin_dehydration(field.text().trim().to_owned());
                }
            },
        );
        dialog.set_extra_child(Some(&fields_of::field_list(&[entry.upcast_ref()])));
        dialog.set_default_response(Some("confirm"));
        dialog.set_response_enabled("confirm", false);
        entry.connect_changed(weak!(dialog, move |row| dialog
            .set_response_enabled("confirm", !row.text().trim().is_empty())));
        self.restore_on_cancel(&dialog);
        dialog.present(Some(self));
    }

    fn ask_dehydration_off(&self) {
        let page = self.downgrade();
        let dialog = crate::support::widgets::confirm_dialog(
            &gettextrs::gettext("Stop Receiving Messages While Signed Out?"),
            &gettextrs::gettext(
                "Deletes the offline device on your homeserver. Any unread message keys stored only there will be lost.",
            ),
            &gettextrs::gettext("Turn Off"),
            adw::ResponseAppearance::Destructive,
            move || {
                if let Some(page) = page.upgrade() {
                    page.end_dehydration();
                }
            },
        );
        self.restore_on_cancel(&dialog);
        dialog.present(Some(self));
    }

    fn restore_on_cancel(&self, dialog: &adw::AlertDialog) {
        let page = self.downgrade();
        dialog.connect_response(None, move |_, response| {
            if response != "confirm" {
                if let Some(page) = page.upgrade() {
                    page.fill_dehydrated();
                }
            }
        });
    }

    fn begin_dehydration(&self, key: String) {
        let Some(client) = self.client() else {
            return;
        };
        let user = client
            .user_id()
            .map(ToString::to_string)
            .unwrap_or_default();
        self.lock_dehydrated(true);
        let kept = user.clone();
        crate::support::widgets::after_request(
            self,
            crate::support::runtime::spawn_tokio_try(async move {
                crate::matrix::start_dehydration(&client, key).await
            }),
            move |page, result| {
                remember(&user, &result);
                page.dehydration_started(result);
            },
            // The device is on the homeserver, and the record stays valid here too.
            move |result| remember(&kept, &result),
        );
    }

    fn dehydration_started(&self, result: Result<usize, EncryptionError>) {
        self.lock_dehydrated(false);
        let message = match result {
            Ok(imported) => started_message(imported),
            Err(error) => {
                tracing::warn!(%error, "dehydrated device failed to start");
                error.message()
            }
        };
        crate::support::widgets::toast_near(self, &message);
        self.fill_dehydrated();
    }

    fn end_dehydration(&self) {
        let Some(client) = self.client() else {
            return;
        };
        self.lock_dehydrated(true);
        crate::support::widgets::after_request(
            self,
            crate::support::runtime::spawn_tokio_try(async move {
                crate::matrix::stop_dehydration(&client).await
            }),
            Self::dehydration_stopped,
            |result| {
                if result.is_ok() {
                    crate::settings::DEHYDRATED_DEVICE_USER.set("");
                }
            },
        );
    }

    fn dehydration_stopped(&self, result: Result<(), EncryptionError>) {
        self.lock_dehydrated(false);
        let message = match result {
            Ok(()) => {
                crate::settings::DEHYDRATED_DEVICE_USER.set("");
                gettextrs::gettext("Offline device removed from your homeserver.")
            }
            Err(error) => {
                tracing::warn!(%error, "failed to delete dehydrated device");
                error.message()
            }
        };
        crate::support::widgets::toast_near(self, &message);
        self.fill_dehydrated();
    }
}

fn remember(user: &str, result: &Result<usize, EncryptionError>) {
    if result.is_ok() {
        crate::settings::DEHYDRATED_DEVICE_USER.set(user);
    }
}

#[cfg(test)]
mod tests {
    use adw::prelude::*;
    use adw::subclass::prelude::*;

    use super::SecurityPage;

    #[test]
    fn dehydrated_group_hidden_without_session() {
        skip_without_gtk!();
        let page = SecurityPage::default();
        let imp = page.imp();
        assert!(!imp.dehydrated_group.is_visible(), "hidden by default");
        imp.dehydrated_group.set_visible(true);
        page.show_dehydrated(false);
        assert!(!imp.dehydrated_group.is_visible());
        imp.dehydrated_group.set_visible(true);
        page.show_dehydrated(true);
        assert!(!imp.dehydrated_group.is_visible(), "no session, no group");
    }

    #[test]
    fn cleared_busy_flag_leaves_row_sensitive() {
        skip_without_gtk!();
        let page = SecurityPage::default();
        let imp = page.imp();
        imp.dehydrated_busy.set(true);
        imp.dehydrated_row.set_active(true);
        imp.dehydrated_busy.set(false);
        assert!(imp.dehydrated_row.is_active());
        assert!(imp.dehydrated_row.is_sensitive(), "nothing locked it");
    }
}
