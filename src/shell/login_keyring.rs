//! The sign-in form's error line, with a Set Up a Keyring button when no keyring is available.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::login::LoginView;

impl LoginView {
    pub(super) fn hide_error(&self) {
        self.imp().error_label.set_visible(false);
        self.imp().keyring_button.set_visible(false);
    }

    /// A missing keyring also shows a button with steps for setting one up.
    pub(super) fn show_failure(&self, message: &str, kind: crate::matrix::FailureKind) {
        self.show_error(message);
        self.imp()
            .keyring_button
            .set_visible(kind == crate::matrix::FailureKind::NoKeyring);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Editing a field hides the button along with the error.
    #[test]
    fn missing_keyring_offers_steps() {
        use crate::matrix::FailureKind as K;
        skip_without_gtk!();
        let view = LoginView::default();
        let imp = view.imp();
        view.show_failure("x", K::Keyring);
        assert!(!imp.keyring_button.get_visible(), "no steps when locked");
        view.show_failure("x", K::NoKeyring);
        assert!(imp.keyring_button.get_visible());
        assert_eq!(
            imp.keyring_button.action_name().as_deref(),
            Some("app.keyring-setup")
        );
        imp.username_row.set_text("bob");
        assert!(!imp.keyring_button.get_visible());
        view.explain_return(
            crate::shell::login::Return::RestoreFailed(K::NoKeyring),
            None,
            None,
        );
        assert!(
            imp.keyring_button.get_visible(),
            "failed restore offers steps"
        );
        view.explain_return(crate::shell::login::Return::Expired, None, None);
        assert!(imp.error_label.is_visible());
    }
}
