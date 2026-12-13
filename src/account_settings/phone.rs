//! Add a phone number. The homeserver texts a code, the code goes to its `submit_url`, and then
//! the add asks for the password.

use crate::matrix::threepid::{self, ContactCheck};

impl super::AccountPages {
    pub(super) fn ask_for_phone(&self) {
        self.ask_text(
            &gettextrs::gettext("Add a Phone Number"),
            &gettextrs::gettext(
                "Your homeserver sends a code in a text message to this number. Start the number with + and the country code.",
            ),
            gtk::InputPurpose::Phone,
            &gettextrs::gettext("Send"),
            |window, text| match threepid::phone_number(&text) {
                Some(number) => window.send_phone_check(number),
                None => window.toast(&gettextrs::gettext(
                    "That isn't a phone number. Start the number with + and the country code.",
                )),
            },
        );
    }

    fn send_phone_check(&self, number: String) {
        let Some(client) = self.client() else {
            return;
        };
        let country = country_hint();
        let address = number.clone();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { threepid::send_phone_check(&client, &country, &number).await },
            move |window, result| match result {
                Ok(check) if check.takes_code() => window.ask_for_code(address, check),
                Ok(check) => window.wait_for_text(address, check),
                Err(failure) => window.toast(&failure.after(&gettextrs::gettext(
                    "The homeserver couldn't send the text message",
                ))),
            },
        );
    }

    fn ask_for_code(&self, address: String, check: ContactCheck) {
        let body = gettextrs::gettext("Enter the code from the text message sent to {number}.")
            .replace("{number}", &address);
        self.ask_text(
            &gettextrs::gettext("Enter Verification Code"),
            &body,
            gtk::InputPurpose::Digits,
            &gettextrs::gettext("Continue"),
            move |window, code| window.submit_code(address.clone(), check.clone(), code),
        );
    }

    /// Without a `submit_url` the homeserver confirms the number itself.
    pub(super) fn wait_for_text(&self, address: String, check: ContactCheck) {
        let body = gettextrs::gettext(
            "Your homeserver sent a text message to {number}. Follow the steps in it, then select Continue.",
        )
        .replace("{number}", &address);
        self.wait_then_add(
            &gettextrs::gettext("Check Your Text Messages"),
            &body,
            address,
            check,
        );
    }

    fn submit_code(&self, address: String, check: ContactCheck, code: String) {
        let Some(client) = self.client() else {
            return;
        };
        let step = check.clone();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { threepid::submit_phone_code(&client, &step, &code).await },
            move |window, result| match result {
                Ok(true) => window.begin_add(address, check),
                Ok(false) => {
                    window.toast(&gettextrs::gettext("The code isn't correct."));
                    window.ask_for_code(address, check);
                }
                Err(failure) => window.toast(
                    &failure.after(&gettextrs::gettext("The homeserver didn't accept the code")),
                ),
            },
        );
    }
}

// Takes the country from the desktop locale for the homeserver. With a `+` number it's only a hint.
fn country_hint() -> String {
    crate::gif::locale_parts(&glib::language_names())
        .1
        .map_or_else(|| "US".to_owned(), |country| country.to_ascii_uppercase())
}
