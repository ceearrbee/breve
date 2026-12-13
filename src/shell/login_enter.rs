//! Enter in a sign-in field starts the form's current sign-in method. In the password form, an
//! empty field gets focus first.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Enter {
    Nothing,
    Browser,
    FocusUsername,
    FocusPassword,
    Password,
}

/// `homeserver` is false when the field is empty or a sign-in is running. `account_shown` means
/// the password form is visible. `browser_offered` means the browser button is visible.
pub(super) fn enter_step(
    homeserver: bool,
    account_shown: bool,
    browser_offered: bool,
    username: &str,
    password: &str,
) -> Enter {
    if !homeserver {
        return Enter::Nothing;
    }
    if !account_shown {
        return if browser_offered {
            Enter::Browser
        } else {
            Enter::Nothing
        };
    }
    if username.trim().is_empty() {
        Enter::FocusUsername
    } else if password.is_empty() {
        Enter::FocusPassword
    } else {
        Enter::Password
    }
}

#[cfg(test)]
mod tests {
    use super::{enter_step, Enter};

    #[test]
    fn incomplete_form_enter_moves_focus() {
        assert_eq!(enter_step(true, true, true, "", ""), Enter::FocusUsername);
        assert_eq!(
            enter_step(true, true, true, "bob", ""),
            Enter::FocusPassword
        );
        assert_eq!(enter_step(true, true, true, "bob", "x"), Enter::Password);
        assert_eq!(enter_step(true, false, true, "", ""), Enter::Browser);
        assert_eq!(enter_step(false, true, true, "bob", "x"), Enter::Nothing);
        assert_eq!(enter_step(true, false, false, "", ""), Enter::Nothing);
    }
}
