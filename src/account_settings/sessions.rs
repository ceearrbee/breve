//! Devices page: each device with its verified state and last-seen time.
//! Sign-out uses the OAuth account page, a password or the SSO page, as the homeserver offers.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::AccountPages;
use crate::matrix::{AccountPage, Confirm, DeviceInfo, Proof};

impl AccountPages {
    pub(super) fn refresh_sessions(&self) {
        let Some(client) = self.client() else {
            return;
        };
        self.offer_link_device(&client);
        let list = &self.imp().sessions_list;
        if list.first_child().is_none() {
            list.append(&crate::support::widgets::loading_row());
        }
        let stamp = self.imp().sessions_load.bump();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::devices(&client).await },
            move |window, result| match result {
                _ if !window.imp().sessions_load.is_current(stamp) => {}
                Ok(devices) => window.populate_sessions(devices),
                Err(error) => {
                    tracing::warn!(%error, "failed to list devices");
                    window.show_sessions_failure();
                }
            },
        );
    }

    fn show_sessions_failure(&self) {
        let list = &self.imp().sessions_list;
        list.remove_all();
        let weak = self.downgrade();
        list.append(&crate::support::widgets::retry_row(
            &gettextrs::gettext("Couldn't Load Devices"),
            move || {
                if let Some(window) = weak.upgrade() {
                    window.imp().sessions_list.remove_all();
                    window.refresh_sessions();
                }
            },
        ));
    }

    /// Hides the password group on an OAuth homeserver, which takes no password.
    pub(super) fn refresh_account_page(&self) {
        let Some(client) = self.client() else {
            return;
        };
        let oauth = crate::matrix::uses_oauth(&client);
        self.imp().password_row.set_visible(!oauth);
        // The OAuth server owns email and phone too, on its account page.
        self.imp().add_email_button.set_visible(!oauth);
        self.imp().add_phone_button.set_visible(!oauth);
        self.imp().contacts_oauth.set(oauth);
        if oauth {
            self.show_contacts_elsewhere();
        }
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::account_page_url(&client, AccountPage::Profile).await },
            |window, url| window.imp().account_page_row.set_visible(url.is_some()),
        );
    }

    pub(super) fn open_account_page(&self, page: AccountPage) {
        let Some(client) = self.client() else {
            return;
        };
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::account_page_url(&client, page).await },
            |window, url| match url {
                Some(url) => crate::support::uri::open_server_page_from(window, &url),
                None => window.toast(&gettextrs::gettext(
                    "Your homeserver doesn't provide an account page",
                )),
            },
        );
    }

    pub(super) fn populate_sessions(&self, devices: Vec<DeviceInfo>) {
        let list: &gtk::ListBox = &self.imp().sessions_list;
        list.remove_all();
        let weak = self.downgrade();
        crate::support::paged::append_paged(
            list,
            std::rc::Rc::new(devices),
            &gettextrs::gettext("Show More Devices"),
            std::rc::Rc::new(move |device: &DeviceInfo| {
                weak.upgrade().map_or_else(
                    || adw::ActionRow::new().upcast(),
                    // Read the clock per page so later pages don't show stale ages.
                    |window| {
                        let now = glib::DateTime::now_local().ok();
                        window.session_row(device, now.as_ref()).upcast()
                    },
                )
            }),
        );
    }

    fn session_row(&self, device: &DeviceInfo, now: Option<&glib::DateTime>) -> adw::ActionRow {
        let id = device.id.clone();
        let current_name = device.display_name.clone();
        let row = adw::ActionRow::new();
        let title = if device.display_name.is_empty() {
            id.clone()
        } else {
            device.display_name.clone()
        };
        row.set_title(&glib::markup_escape_text(&title));
        let seen = device
            .last_seen_ms
            .and_then(crate::support::time::datetime_from_ms)
            .zip(now)
            .map(|(seen, now)| crate::support::time::relative_stamp(now, &seen));
        let subtitle =
            session_subtitle(device.is_current, &id, device.verified, seen, device.stale);
        row.set_subtitle(&glib::markup_escape_text(&subtitle));

        let rename = gtk::Button::from_icon_name("document-edit-symbolic");
        crate::support::widgets::name_control(&rename, &gettextrs::gettext("Rename"));
        rename.set_valign(gtk::Align::Center);
        rename.add_css_class("flat");
        rename.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[strong]
            id,
            move |_| window
                .rename_dialog(&id, &current_name)
                .present(Some(&window))
        ));
        row.add_suffix(&rename);

        if device.is_current {
            return row;
        }
        if !device.verified {
            let verify = gtk::Button::from_icon_name("channel-secure-symbolic");
            crate::support::widgets::name_control(&verify, &verify_other_label(&title));
            verify.set_valign(gtk::Align::Center);
            verify.add_css_class("flat");
            verify.connect_clicked(glib::clone!(
                #[weak(rename_to = window)]
                self,
                #[strong]
                id,
                move |_| window.verify_device(&id)
            ));
            row.add_suffix(&verify);
        }
        let delete = gtk::Button::from_icon_name("system-log-out-symbolic");
        crate::support::widgets::name_control(&delete, &gettextrs::gettext("Sign out"));
        delete.set_valign(gtk::Align::Center);
        delete.add_css_class("flat");
        let name = title;
        delete.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[strong]
            id,
            move |_| window.confirm_sign_out(&id, &name)
        ));
        row.add_suffix(&delete);
        row
    }

    // Marks `device_id` busy. It returns `false`, with a toast, if a request for it already runs.
    fn claim_device(&self, device_id: &str) -> bool {
        let claimed = self
            .imp()
            .device_busy
            .borrow_mut()
            .insert(device_id.to_owned());
        if !claimed {
            self.toast(&gettextrs::gettext(
                "A change to this device is still in progress. Try again when it ends.",
            ));
        }
        claimed
    }

    fn release_device(&self, device_id: &str) {
        self.imp().device_busy.borrow_mut().remove(device_id);
    }

    // Does nothing without a client, or while a request for the device runs.
    fn on_device<T, Fut>(
        &self,
        device_id: &str,
        op: impl FnOnce(matrix_sdk::Client, String) -> Fut,
        done: impl FnOnce(&Self, Result<T, crate::support::runtime::Panicked>) + 'static,
    ) where
        Fut: std::future::Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        let Some(client) = self.client() else {
            return;
        };
        if !self.claim_device(device_id) {
            return;
        }
        let asked = device_id.to_owned();
        crate::support::widgets::on_tokio(
            self,
            op(client, device_id.to_owned()),
            move |window, result| {
                window.release_device(&asked);
                done(window, result);
            },
        );
    }

    fn verify_device(&self, device_id: &str) {
        self.on_device(
            device_id,
            crate::matrix::start_device_verification,
            |window, result| {
                let Ok(result) = result else {
                    return;
                };
                match result {
                    Ok((updates, control)) => {
                        let dialog = crate::dialogs::verification::VerificationDialog::default();
                        dialog.start(updates, control);
                        dialog.present(Some(window));
                    }
                    Err(error) => {
                        tracing::warn!(%error, "failed to start device verification");
                        window.toast(&gettextrs::gettext("Couldn't start verification"));
                    }
                }
            },
        );
    }

    // Some homeservers need no password, so without this prompt one click signs the device out.
    fn confirm_sign_out(&self, device_id: &str, name: &str) {
        let dialog = adw::AlertDialog::builder()
            .heading(sign_out_heading(name))
            .body(sign_out_body(name))
            .build();
        dialog.add_response("cancel", &gettextrs::gettext("Cancel"));
        dialog.add_response("sign-out", &gettextrs::gettext("Sign Out"));
        dialog.set_response_appearance("sign-out", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let (device_id, name) = (device_id.to_owned(), name.to_owned());
        dialog.connect_response(
            Some("sign-out"),
            weak!(self as window, move |_, _| window
                .sign_out(&device_id, &name)),
        );
        crate::support::dialog::close_on_ctrl_w(&dialog);
        dialog.present(Some(self));
    }

    fn sign_out(&self, device_id: &str, name: &str) {
        let Some(client) = self.client() else {
            return;
        };
        if crate::matrix::uses_oauth(&client) {
            self.imp().awaiting_browser.set(true);
            self.open_account_page(AccountPage::DeleteDevice(device_id.to_owned()));
            self.toast(&gettextrs::gettext(
                "Sign out of this device on your account page, then return here.",
            ));
            return;
        }
        if !self.claim_device(device_id) {
            return;
        }
        let id = device_id.to_owned();
        crate::support::widgets::on_tokio(
            self,
            async move { crate::matrix::begin_delete(&client, &id).await },
            glib::clone!(
                #[to_owned]
                device_id,
                #[to_owned]
                name,
                move |window, result| {
                    window.release_device(&device_id);
                    let Ok(result) = result else {
                        return;
                    };
                    match result {
                    Ok(Confirm::Done) => window.refresh_sessions(),
                    Ok(Confirm::Password { session }) => window.ask_password(&device_id, &name, session),
                    Ok(Confirm::Browser { session, url }) => {
                        crate::support::uri::open_server_page_from(window, &url);
                        window.ask_browser_done(&device_id, session);
                    }
                    Ok(Confirm::Unsupported | Confirm::Approve { .. }) => window.toast(&gettextrs::gettext(
                        "Your homeserver asks for a confirmation that Breve can't give. Sign out that device from another app.",
                    )),
                    Err(error) => {
                        tracing::warn!(%error, "failed to sign out a device");
                        window.toast(&gettextrs::gettext("Couldn't sign out the device"));
                    }
                }
                }
            ),
        );
    }

    fn ask_password(&self, device_id: &str, name: &str, session: Option<String>) {
        let id = device_id.to_owned();
        let window = self.downgrade();
        crate::support::password_dialog::password_dialog(
            &sign_out_heading(name),
            &gettextrs::gettext("Enter your account password to confirm."),
            &gettextrs::gettext("Sign Out"),
            adw::ResponseAppearance::Destructive,
            move |password| {
                let Some(window) = window.upgrade() else {
                    return;
                };
                let proof = Proof::Password {
                    session: session.clone(),
                    password,
                };
                window.finish_sign_out(&id, proof);
            },
        )
        .present(Some(self));
    }

    fn ask_browser_done(&self, device_id: &str, session: String) {
        let id = device_id.to_owned();
        crate::support::widgets::confirm_dialog(
            &gettextrs::gettext("Confirm in Your Browser"),
            &gettextrs::gettext("Confirm the sign-out in your browser, then select Continue."),
            &gettextrs::gettext("Continue"),
            adw::ResponseAppearance::Suggested,
            weak!(self as window, move || {
                let proof = Proof::Browser {
                    session: session.clone(),
                };
                window.finish_sign_out(&id, proof);
            }),
        )
        .present(Some(self));
    }

    fn finish_sign_out(&self, device_id: &str, proof: Proof) {
        self.on_device(
            device_id,
            |client, id| async move { crate::matrix::finish_delete(&client, &id, proof).await },
            |window, result| {
                if let Ok(Err(error)) = result {
                    tracing::warn!(%error, "failed to delete device");
                    window.toast(&gettextrs::gettext("Couldn't sign out the device"));
                }
                window.refresh_sessions();
            },
        );
    }

    fn rename_dialog(&self, device_id: &str, current: &str) -> adw::AlertDialog {
        let entry = adw::EntryRow::new();
        entry.set_title(&gettextrs::gettext("Device name"));
        entry.set_text(current);
        entry.set_activates_default(true);
        let id = device_id.to_owned();
        let dialog = crate::support::widgets::confirm_dialog(
            &gettextrs::gettext("Rename Device"),
            &gettextrs::gettext("Other people can see a device's name."),
            &gettextrs::gettext("Rename"),
            adw::ResponseAppearance::Suggested,
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                #[strong]
                entry,
                move || window.do_rename(&id, entry.text().trim())
            ),
        );
        dialog.set_extra_child(Some(&crate::support::password_dialog::field_list(&[
            entry.upcast_ref()
        ])));
        dialog.set_default_response(Some("confirm"));
        dialog.set_response_enabled("confirm", false);
        let current = current.to_owned();
        entry.connect_changed(weak!(dialog, move |entry| {
            dialog.set_response_enabled("confirm", rename_ready(&current, &entry.text()));
        }));
        dialog
    }

    fn do_rename(&self, device_id: &str, name: &str) {
        let name = name.to_owned();
        self.on_device(
            device_id,
            |client, id| async move { crate::matrix::rename_device(&client, &id, &name).await },
            |window, result| {
                if let Ok(Err(error)) = result {
                    // The list reloads either way. A silent failure would look like a change that
                    // didn't stick.
                    tracing::warn!(%error, "failed to rename device");
                    window.toast(&gettextrs::gettext("Couldn't rename the device"));
                }
                window.refresh_sessions();
            },
        );
    }
}

fn session_subtitle(
    is_current: bool,
    id: &str,
    verified: bool,
    seen: Option<String>,
    stale: bool,
) -> String {
    let mut parts = vec![if is_current {
        gettextrs::gettext("This device")
    } else {
        id.to_owned()
    }];
    parts.push(if verified {
        gettextrs::gettext("Verified")
    } else {
        gettextrs::gettext("Not verified")
    });
    if let Some(seen) = seen.filter(|seen| !seen.is_empty()) {
        parts.push(gettextrs::gettext("Seen {when}").replace("{when}", &seen));
    }
    if stale {
        parts.push(gettextrs::gettext("Not seen in 90 days"));
    }
    parts.join(" · ")
}

fn verify_other_label(name: &str) -> String {
    gettextrs::gettext("Verify “{device}”").replace("{device}", name)
}

fn rename_ready(current: &str, typed: &str) -> bool {
    let typed = typed.trim();
    !typed.is_empty() && typed != current.trim()
}

fn sign_out_heading(name: &str) -> String {
    gettextrs::gettext("Sign Out of “{device}”?").replace("{device}", name)
}

fn sign_out_body(name: &str) -> String {
    gettextrs::gettext(
        "“{device}” will be signed out. Messages that only that device can decrypt can't be read again.",
    )
    .replace("{device}", name)
}

#[cfg(test)]
mod tests {
    use super::{
        rename_ready, session_subtitle, sign_out_body, sign_out_heading, verify_other_label,
    };
    use crate::account_settings::AccountPages;
    use adw::prelude::*;
    use adw::subclass::prelude::*;

    #[test]
    fn one_request_per_device() {
        skip_without_gtk!();
        let window = AccountPages::default();
        assert!(window.claim_device("DEV"));
        assert!(!window.claim_device("DEV"));
        assert!(window.claim_device("OTHER"));
        window.release_device("DEV");
        assert!(window.claim_device("DEV"));
    }

    #[test]
    fn rename_waits_for_new_name() {
        assert!(rename_ready("Laptop", "Desk"));
        assert!(!rename_ready("Laptop", ""), "empty");
        assert!(!rename_ready("Laptop", "   "), "only spaces");
        assert!(!rename_ready("Laptop", "Laptop "), "the same name");
        assert!(rename_ready("", "Laptop"), "unnamed device");
    }

    #[test]
    fn rename_field_starts_with_name() {
        skip_without_gtk!();
        let window = AccountPages::default();
        let dialog = window.rename_dialog("ABCDEF", "Laptop");
        let entry = dialog
            .extra_child()
            .and_then(|child| crate::support::widgets::descendant::<adw::EntryRow>(&child))
            .expect("a name field");
        assert_eq!(entry.text(), "Laptop");
        assert!(!dialog.is_response_enabled("confirm"));
        entry.set_text("Desk");
        assert!(dialog.is_response_enabled("confirm"));
    }

    #[test]
    fn failed_load_offers_try_again() {
        skip_without_gtk!();
        let window = AccountPages::default();
        window.show_sessions_failure();
        let list = &window.imp().sessions_list;
        let row = list
            .row_at_index(0)
            .and_downcast::<adw::ActionRow>()
            .expect("a failure row");
        assert!(row.title().contains("Devices"));
        assert!(list.row_at_index(1).is_none());
    }

    #[test]
    fn confirmation_names_device() {
        assert!(sign_out_body("Old laptop").contains("“Old laptop”"));
        assert_eq!(sign_out_heading("Old laptop"), "Sign Out of “Old laptop”?");
    }

    #[test]
    fn verify_label_names_other_device() {
        let label = verify_other_label("Old laptop");
        assert_eq!(label, "Verify “Old laptop”");
        assert!(!label.contains("this device"), "{label}");
    }

    #[test]
    fn confirmation_is_in_future_tense() {
        let body = sign_out_body("Old laptop");
        assert!(body.contains("will be signed out"), "{body}");
        assert!(!body.contains(" is signed out"), "{body}");
    }

    #[test]
    fn session_subtitle_id_verification() {
        assert_eq!(
            session_subtitle(false, "ABCDEF", false, Some("Mon".into()), false),
            "ABCDEF · Not verified · Seen Mon"
        );
        assert_eq!(
            session_subtitle(true, "ABCDEF", true, None, false),
            "This device · Verified"
        );
        assert_eq!(
            session_subtitle(false, "X", true, Some(String::new()), false),
            "X · Verified"
        );
    }

    #[test]
    fn stale_device_says_so() {
        assert_eq!(
            session_subtitle(false, "X", true, Some("2025".into()), true),
            "X · Verified · Seen 2025 · Not seen in 90 days"
        );
    }
}
