//! Email and Phone rows of the account page, with Add and Remove.
//! The homeserver emails a link or texts a code (`phone.rs`), then the add asks for the password.

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::domain::error_text::Failure;
use crate::matrix::threepid::{self, ContactCheck, Threepid};
use crate::matrix::{Confirm, Proof};

impl super::AccountPages {
    pub(super) fn connect_add_buttons(&self) {
        let window = self.downgrade();
        self.imp().add_email_button.connect_clicked(move |_| {
            if let Some(window) = window.upgrade() {
                window.ask_for_email();
            }
        });
        let window = self.downgrade();
        self.imp().add_phone_button.connect_clicked(move |_| {
            if let Some(window) = window.upgrade() {
                window.ask_for_phone();
            }
        });
    }

    pub(super) fn refresh_contacts(&self) {
        if self.imp().contacts_oauth.get() {
            return;
        }
        let Some(client) = self.client() else {
            return;
        };
        let stamp = self.imp().contacts_load.bump();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { threepid::list_threepids(&client).await },
            move |window, found| window.take_contacts(stamp, found),
        );
    }

    fn take_contacts(
        &self,
        stamp: u64,
        found: Result<Vec<Threepid>, crate::domain::error_text::Failure>,
    ) {
        if self.imp().contacts_load.is_current(stamp) {
            self.show_contacts(found);
        }
    }

    fn show_contacts(&self, found: Result<Vec<Threepid>, crate::domain::error_text::Failure>) {
        let imp = self.imp();
        for list in [&*imp.email_list, &*imp.phone_list] {
            list.remove_all();
        }
        let contacts = match found {
            Ok(contacts) => contacts,
            Err(failure) => {
                let window = self.downgrade();
                let row = crate::support::widgets::retry_row(
                    &gettextrs::gettext("Couldn't Load the Addresses"),
                    move || {
                        if let Some(window) = window.upgrade() {
                            window.refresh_contacts();
                        }
                    },
                );
                row.set_subtitle(&failure.words().unwrap_or_default());
                imp.email_list.append(&row);
                imp.phone_group.set_visible(false);
                return;
            }
        };
        let (emails, phones): (Vec<_>, Vec<_>) = contacts.into_iter().partition(Threepid::is_email);
        if emails.is_empty() {
            imp.email_list
                .append(&empty_row(&gettextrs::gettext("No email address")));
        }
        for contact in emails {
            imp.email_list.append(&self.contact_row(contact));
        }
        imp.phone_group.set_visible(true);
        if phones.is_empty() {
            imp.phone_list
                .append(&empty_row(&gettextrs::gettext("No phone number")));
        }
        for contact in phones {
            imp.phone_list.append(&self.contact_row(contact));
        }
    }

    pub(super) fn show_contacts_elsewhere(&self) {
        let imp = self.imp();
        imp.email_list.remove_all();
        imp.phone_list.remove_all();
        imp.phone_group.set_visible(false);
        imp.email_list.append(&empty_row(&gettextrs::gettext(
            "Manage your addresses on your homeserver's account page.",
        )));
    }

    fn contact_row(&self, contact: Threepid) -> adw::ActionRow {
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&shown_address(&contact)))
            .build();
        let remove = gtk::Button::from_icon_name("user-trash-symbolic");
        remove.set_valign(gtk::Align::Center);
        remove.add_css_class("flat");
        crate::support::widgets::name_control(&remove, &gettextrs::gettext("Remove"));
        let window = self.downgrade();
        remove.connect_clicked(move |_| {
            if let Some(window) = window.upgrade() {
                window.confirm_remove(contact.clone());
            }
        });
        row.add_suffix(&remove);
        row
    }

    fn confirm_remove(&self, contact: Threepid) {
        let heading = gettextrs::gettext("Remove This Address?");
        let body = shown_address(&contact);
        let window = self.downgrade();
        crate::support::widgets::confirm_dialog(
            &heading,
            &body,
            &gettextrs::gettext("Remove"),
            adw::ResponseAppearance::Destructive,
            move || {
                let (Some(window), contact) = (window.upgrade(), contact.clone()) else {
                    return;
                };
                let Some(client) = window.client() else {
                    return;
                };
                crate::support::widgets::on_tokio_ok(
                    &window,
                    async move { threepid::remove_threepid(&client, &contact).await },
                    |window, result| {
                        if let Err(failure) = result {
                            window.toast(
                                &failure.after(&gettextrs::gettext("Couldn't remove the address")),
                            );
                        }
                        window.refresh_contacts();
                    },
                );
            },
        )
        .present(Some(self));
    }

    fn ask_for_email(&self) {
        self.ask_text(
            &gettextrs::gettext("Add an Email Address"),
            &gettextrs::gettext("Your homeserver will send a confirmation link to this address."),
            gtk::InputPurpose::Email,
            &gettextrs::gettext("Send"),
            |window, text| {
                let email = text.trim().to_owned();
                if email.contains('@') {
                    window.send_check(email);
                } else {
                    window.toast(&gettextrs::gettext("That isn't an email address."));
                }
            },
        );
    }

    /// Dialog with one text field. `answer` gets the text when the user selects `action`.
    pub(super) fn ask_text(
        &self,
        title: &str,
        body: &str,
        purpose: gtk::InputPurpose,
        action: &str,
        answer: impl Fn(&Self, String) + 'static,
    ) {
        let entry = gtk::Entry::builder()
            .input_purpose(purpose)
            .activates_default(true)
            .build();
        let dialog = adw::AlertDialog::new(Some(title), Some(body));
        dialog.set_extra_child(Some(&entry));
        dialog.add_responses(&[("cancel", &gettextrs::gettext("Cancel")), ("go", action)]);
        dialog.set_response_appearance("go", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("go"));
        let window = self.downgrade();
        dialog.connect_response(Some("go"), move |_, _| {
            if let Some(window) = window.upgrade() {
                answer(&window, entry.text().to_string());
            }
        });
        dialog.present(Some(self));
    }

    pub(super) fn wait_then_add(
        &self,
        title: &str,
        body: &str,
        address: String,
        check: ContactCheck,
    ) {
        let window = self.downgrade();
        crate::support::widgets::confirm_dialog(
            title,
            body,
            &gettextrs::gettext("Continue"),
            adw::ResponseAppearance::Suggested,
            move || {
                if let Some(window) = window.upgrade() {
                    window.begin_add(address.clone(), check.clone());
                }
            },
        )
        .present(Some(self));
    }

    fn send_check(&self, email: String) {
        let Some(client) = self.client() else {
            return;
        };
        let address = email.clone();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { threepid::send_email_check(&client, &email).await },
            move |window, result| match result {
                Ok(check) => window.wait_for_link(address, check),
                Err(failure) => window.toast(&failure.after(&gettextrs::gettext(
                    "The homeserver couldn't send the email",
                ))),
            },
        );
    }

    fn wait_for_link(&self, address: String, check: ContactCheck) {
        let body = gettextrs::gettext(
            "Confirmation email sent to {address}. Open the link in it, then select Continue.",
        )
        .replace("{address}", &address);
        self.wait_then_add(
            &gettextrs::gettext("Confirm Email Address"),
            &body,
            address,
            check,
        );
    }

    pub(super) fn begin_add(&self, address: String, check: ContactCheck) {
        let Some(client) = self.client() else {
            return;
        };
        let step = check.clone();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { threepid::begin_add(&client, &step).await },
            move |window, result| match result {
                Ok(Confirm::Done) => window.added(),
                Ok(Confirm::Password { session }) => window.prove_add(address, check, session),
                Ok(Confirm::Browser { session, url }) => {
                    crate::support::uri::open_server_page_from(window, &url);
                    window.confirm_in_browser(address, check, session);
                }
                Ok(Confirm::Approve { .. } | Confirm::Unsupported) => {
                    window.toast(&gettextrs::gettext(
                        "Your homeserver requires a verification step Breve doesn't support.",
                    ));
                }
                Err(failure) if threepid::wait_again(&check, &failure).is_some() => {
                    window.wait_again(address, check, &failure);
                }
                Err(failure) => {
                    window.toast(&failure.after(&gettextrs::gettext("Couldn't add the address")));
                }
            },
        );
    }

    fn confirm_in_browser(&self, address: String, check: ContactCheck, session: String) {
        let window = self.downgrade();
        crate::support::widgets::confirm_dialog(
            &gettextrs::gettext("Confirm in Your Browser"),
            &gettextrs::gettext(
                "Confirm the address in the browser page that opened, then select Continue.",
            ),
            &gettextrs::gettext("Continue"),
            adw::ResponseAppearance::Suggested,
            move || {
                if let Some(window) = window.upgrade() {
                    let proof = Proof::Browser {
                        session: session.clone(),
                    };
                    window.finish_add(address.clone(), check.clone(), proof);
                }
            },
        )
        .present(Some(self));
    }

    fn prove_add(&self, address: String, check: ContactCheck, session: Option<String>) {
        let window = self.downgrade();
        crate::support::password_dialog::password_dialog(
            &gettextrs::gettext("Add Email Address"),
            &gettextrs::gettext("Enter your account password to confirm."),
            &gettextrs::gettext("Add"),
            adw::ResponseAppearance::Suggested,
            move |password| {
                if let Some(window) = window.upgrade() {
                    let proof = Proof::Password {
                        session: session.clone(),
                        password,
                    };
                    window.finish_add(address.clone(), check.clone(), proof);
                }
            },
        )
        .present(Some(self));
    }

    fn finish_add(&self, address: String, check: ContactCheck, proof: Proof) {
        let Some(client) = self.client() else {
            return;
        };
        let step = check.clone();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { threepid::finish_add(&client, &step, proof).await },
            move |window, result| match result {
                Ok(()) => window.added(),
                // The homeserver can ask for the password before it checks the link. The same
                // check then runs again once the link is opened.
                Err(failure) if threepid::wait_again(&check, &failure).is_some() => {
                    window.wait_again(address, check, &failure);
                }
                Err(failure) => {
                    window.toast(&failure.after(&gettextrs::gettext("Couldn't add the address")));
                }
            },
        );
    }

    fn wait_again(&self, address: String, check: ContactCheck, failure: &Failure) {
        match threepid::wait_again(&check, failure) {
            Some(threepid::WaitAgain::Link) => {
                self.toast(&gettextrs::gettext(
                    "Email verification isn't complete yet. Open the link in the email, then select Continue.",
                ));
                self.wait_for_link(address, check);
            }
            Some(threepid::WaitAgain::Text) => {
                self.toast(&gettextrs::gettext(
                    "Phone verification isn't complete yet. Follow the steps in the text message, then select Continue.",
                ));
                self.wait_for_text(address, check);
            }
            None => {}
        }
    }

    pub(super) fn added(&self) {
        self.toast(&gettextrs::gettext("Address added"));
        self.refresh_contacts();
    }
}

pub(super) fn empty_row(text: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder().title(text).build();
    row.add_css_class("dim-label");
    row
}

// The Matrix API stores phone numbers without `+`. This shows them in international form.
fn shown_address(contact: &Threepid) -> String {
    if contact.medium == matrix_sdk::ruma::thirdparty::Medium::Msisdn
        && !contact.address.starts_with('+')
    {
        format!("+{}", contact.address)
    } else {
        contact.address.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::ruma::thirdparty::Medium;

    fn contact(medium: Medium, address: &str) -> Threepid {
        Threepid {
            medium,
            address: address.to_owned(),
        }
    }

    fn rows(list: &gtk::ListBox) -> Vec<String> {
        let mut out = Vec::new();
        let mut next = list.first_child();
        while let Some(row) = next {
            next = row.next_sibling();
            if let Some(row) = row.downcast_ref::<adw::PreferencesRow>() {
                out.push(row.title().to_string());
            }
        }
        out
    }

    #[test]
    fn older_address_read_shows_nothing() {
        skip_without_gtk!();
        let window = super::super::AccountPages::default();
        let old = window.imp().contacts_load.bump();
        let new = window.imp().contacts_load.bump();
        window.take_contacts(new, Ok(vec![contact(Medium::Email, "new@example.org")]));
        window.take_contacts(old, Ok(vec![contact(Medium::Email, "old@example.org")]));
        assert_eq!(rows(&window.imp().email_list), ["new@example.org"]);
    }

    #[test]
    fn emails_and_phones_list_separately() {
        skip_without_gtk!();
        let window = super::super::AccountPages::default();
        window.show_contacts(Ok(vec![
            contact(Medium::Email, "me@example.org"),
            contact(Medium::Msisdn, "14035550100"),
        ]));
        let imp = window.imp();
        assert_eq!(rows(&imp.email_list), ["me@example.org"]);
        assert_eq!(rows(&imp.phone_list), ["+14035550100"]);
        assert!(imp.phone_group.property::<bool>("visible"));
    }

    #[test]
    fn phone_gets_plus_email_unchanged() {
        let shown = |medium, address| shown_address(&contact(medium, address));
        assert_eq!(shown(Medium::Msisdn, "14035550100"), "+14035550100");
        assert_eq!(shown(Medium::Msisdn, "+14035550100"), "+14035550100");
        assert_eq!(shown(Medium::Email, "a@example.org"), "a@example.org");
    }

    #[test]
    fn empty_contacts_show_placeholders() {
        skip_without_gtk!();
        let window = super::super::AccountPages::default();
        window.show_contacts(Ok(Vec::new()));
        let imp = window.imp();
        assert_eq!(rows(&imp.email_list), ["No email address"]);
        assert_eq!(rows(&imp.phone_list), ["No phone number"]);
        assert!(
            imp.phone_group.property::<bool>("visible"),
            "Add stays reachable"
        );
    }

    #[test]
    fn failed_contacts_show_error_row() {
        skip_without_gtk!();
        let window = super::super::AccountPages::default();
        window.show_contacts(Err(crate::domain::error_text::Failure::text("x")));
        assert_eq!(
            rows(&window.imp().email_list),
            [glib::markup_escape_text("Couldn't Load the Addresses").to_string()]
        );
    }

    #[test]
    fn oauth_contacts_point_to_account() {
        skip_without_gtk!();
        let window = super::super::AccountPages::default();
        window.imp().contacts_oauth.set(true);
        window.show_contacts_elsewhere();
        assert_eq!(rows(&window.imp().email_list).len(), 1);
        assert!(!window.imp().phone_group.property::<bool>("visible"));
        window.refresh_contacts();
        assert_eq!(rows(&window.imp().email_list).len(), 1, "no read for OAuth");
    }
}
