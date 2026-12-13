//! Password change form. Change stays disabled until valid, and a mistake never clears the fields.

use adw::prelude::*;
use matrix_sdk::ruma::api::error::ErrorCode;

use super::AccountPages;
use crate::domain::error_text;

impl AccountPages {
    pub(super) fn prompt_change_password(&self) {
        let (form, ..) = self.change_password_dialog();
        form.dialog.present(Some(self));
    }

    fn change_password_dialog(&self) -> (crate::support::dialog::Form, [adw::PasswordEntryRow; 3]) {
        use crate::support::password_dialog as fields_of;
        let fields = [
            gettextrs::gettext("Current password"),
            gettextrs::gettext("New password"),
            gettextrs::gettext("New password again"),
        ]
        .map(|title| fields_of::password_row(&title));
        let problem = fields_of::problem_label();
        let hint = gtk::Label::builder()
            // The SDK sends logout_devices = true and the homeserver signs out the other devices.
            .label(gettextrs::gettext(
                "Enter the new password twice. Changing your password signs out your other devices.",
            ))
            .wrap(true)
            .xalign(0.0)
            .build();
        let group = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_top(12)
            .margin_bottom(24)
            .margin_start(12)
            .margin_end(12)
            .build();
        group.append(&hint);
        group.append(&fields_of::field_list(
            &fields.each_ref().map(Cast::upcast_ref::<gtk::Widget>),
        ));
        group.append(&problem);
        let [current, new, again] = fields.clone();
        let form = crate::support::dialog::Form::new(
            &gettextrs::gettext("Change Password"),
            "",
            &gettextrs::gettext("_Change"),
        );
        form.set_body(&group);
        let dialog = form.dialog.downgrade();
        form.action.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[weak]
            current,
            #[weak]
            new,
            move |_| {
                if let Some(dialog) = dialog.upgrade() {
                    dialog.close();
                }
                window.do_change_password(current.text().as_str(), new.text().as_str());
            }
        ));
        let action = form.action.clone();
        let check = glib::clone!(
            #[weak]
            action,
            #[weak]
            current,
            #[weak]
            new,
            #[weak]
            again,
            #[weak]
            problem,
            move || {
                let ready = form_is_ready(&current.text(), &new.text(), &again.text());
                action.set_sensitive(ready);
                let why = fields_of::PairProblem::of(&new.text(), &again.text(), 1);
                fields_of::show_pair_problem(&problem, &new, &again, why);
            }
        );
        check();
        for entry in &fields {
            let check = check.clone();
            entry.connect_changed(move |_| check());
        }
        (form, fields)
    }

    fn do_change_password(&self, current: &str, new_password: &str) {
        let Some(client) = self.client() else {
            return;
        };
        let (current, new_password) = (current.to_owned(), new_password.to_owned());
        // The change completes even if the window closes mid-request, so the result always shows.
        crate::support::widgets::after_request(
            self,
            crate::support::runtime::spawn_tokio_try(async move {
                crate::matrix::change_password(&client, current, &new_password).await
            }),
            |window, result| {
                let (title, body) = result_words(&result);
                let alert = adw::AlertDialog::new(Some(&title), Some(&body));
                alert.add_response("ok", &gettextrs::gettext("OK"));
                crate::support::dialog::close_on_ctrl_w(&alert);
                alert.present(Some(window));
            },
            |result| {
                let (title, body) = result_words(&result);
                crate::security::show_apart(&title, &body, None);
            },
        );
    }
}

fn form_is_ready(current: &str, new: &str, again: &str) -> bool {
    !current.is_empty() && !new.is_empty() && new == again
}

fn result_words<E: std::fmt::Display>(result: &Result<(), E>) -> (String, String) {
    match result {
        Ok(()) => (
            gettextrs::gettext("Password Changed"),
            gettextrs::gettext("Your password has been updated."),
        ),
        Err(error) => {
            tracing::warn!(%error, "failed to change password");
            let text = error.to_string();
            (
                gettextrs::gettext("Breve couldn't change your password"),
                failure_words(error_text::code_in(&text).as_ref(), || {
                    error_text::reason(&text)
                }),
            )
        }
    }
}

// Own text for a wrong current password or a weak new one, and `other` supplies the rest.
fn failure_words(code: Option<&ErrorCode>, other: impl FnOnce() -> String) -> String {
    match code {
        Some(ErrorCode::Forbidden) => gettextrs::gettext("Incorrect current password. Try again."),
        Some(ErrorCode::WeakPassword) => gettextrs::gettext(
            "The homeserver says the new password is too weak. Use a longer password.",
        ),
        _ => other(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_needs_matching_new_pair() {
        assert!(form_is_ready("old", "new", "new"));
        assert!(!form_is_ready("", "new", "new"), "no current password");
        assert!(!form_is_ready("old", "", ""), "no new password");
        assert!(!form_is_ready("old", "new", "other"), "the fields differ");
        assert!(!form_is_ready("old", "new", ""), "the second is empty");
    }

    #[test]
    fn each_refusal_has_own_text() {
        let rest = || "the rest".to_owned();
        let wrong = failure_words(Some(&ErrorCode::Forbidden), rest);
        let weak = failure_words(Some(&ErrorCode::WeakPassword), rest);
        assert!(wrong.contains("current password"), "{wrong}");
        assert!(weak.contains("too weak"), "{weak}");
        assert_eq!(
            failure_words(Some(&ErrorCode::LimitExceeded), rest),
            "the rest"
        );
        assert_eq!(failure_words(None, rest), "the rest");
    }

    #[test]
    fn result_reads_code_of_error() {
        let words = |error: &str| result_words::<String>(&Err(error.to_owned())).1;
        assert!(words("[403 / M_FORBIDDEN] Invalid password").contains("current password"));
        assert!(words("[400 / M_WEAK_PASSWORD] Password too short").contains("too weak"));
        assert!(words("[429 / M_LIMIT_EXCEEDED] Slow down").contains("Try again"));
        assert_eq!(result_words::<String>(&Ok(())).0, "Password Changed");
    }

    #[test]
    fn change_waits_for_valid_form() {
        skip_without_gtk!();
        let window = AccountPages::default();
        let (form, [current, new, again]) = window.change_password_dialog();
        assert!(!form.action.is_sensitive());
        current.set_text("old");
        new.set_text("new");
        again.set_text("nev");
        assert!(!form.action.is_sensitive(), "the fields differ");
        assert!(again.has_css_class("error"), "the dialog says why");
        again.set_text("new");
        assert!(!again.has_css_class("error"));
        assert!(form.action.is_sensitive());
        again.set_text("nex");
        assert!(!form.action.is_sensitive());
        assert_eq!(current.text(), "old", "other fields kept");
    }
}
