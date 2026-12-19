#[test]
fn only_possible_names_probed() {
    for partial in ["", "m", "matrix", "matrix.", "https://", "https://matrix"] {
        assert!(!super::worth_probing(partial), "{partial:?}");
    }
    for whole in [
        "matrix.org",
        " matrix.org ",
        "https://matrix.example.org/",
        "localhost",
        "localhost:8008",
        "http://127.0.0.1:8008",
        "[::1]:8448",
    ] {
        assert!(super::worth_probing(whole), "{whole:?}");
    }
}

#[test]
fn replace_question_names_loss() {
    let (heading, body, confirm) = super::replace_copy();
    assert!(heading.contains("Delete"));
    assert!(body.contains("recovery key"));
    assert!(confirm.contains("Delete"));
}

#[test]
fn failure_kinds_have_distinct_messages() {
    use crate::matrix::FailureKind as K;
    let kinds = [
        K::WrongCredentials,
        K::Deactivated,
        K::Locked,
        K::Suspended,
        K::UnknownServer,
        K::Network,
        K::RateLimited,
        K::Unsupported,
        K::Keyring,
        K::NoKeyring,
        K::StoredSession,
        K::Cancelled,
        K::NoBrowser,
        K::Proxy,
        K::Other,
    ];
    let messages: std::collections::HashSet<String> = kinds
        .iter()
        .map(|kind| super::failure_message(*kind))
        .collect();
    assert_eq!(messages.len(), kinds.len());
    assert!(messages.iter().all(|m| !m.contains("error:")));
}

#[test]
fn failed_restore_says_why() {
    let message = super::return_message(super::Return::RestoreFailed(
        crate::matrix::FailureKind::Keyring,
    ));
    assert!(message.starts_with("Breve can't open your saved session."));
    assert!(message.contains("keyring"));
    assert_ne!(super::return_message(super::Return::Expired), message);
}

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::{password_ready, require, validate_credentials, CredentialError, LoginView};

// Neither the homeserver nor the username field autocorrects or capitalizes, and the
// homeserver field uses the URL input purpose.
#[test]
fn sign_in_fields_disable_autocorrect() {
    skip_without_gtk!();
    let view = LoginView::default();
    let imp = view.imp();
    let purpose = |row: &adw::EntryRow| row.property::<gtk::InputPurpose>("input-purpose");
    let hints = |row: &adw::EntryRow| row.property::<gtk::InputHints>("input-hints");
    assert_eq!(purpose(&imp.homeserver_row), gtk::InputPurpose::Url);
    assert_eq!(
        hints(&imp.homeserver_row),
        crate::support::widgets::IDENTIFIER
    );
    assert_eq!(
        hints(&imp.username_row),
        crate::support::widgets::IDENTIFIER
    );
}

#[test]
fn sign_in_waits_for_homeserver() {
    skip_without_gtk!();
    let view = LoginView::default();
    let imp = view.imp();
    imp.username_row.set_text("alice");
    imp.password_row.set_text("secret");
    imp.homeserver_row.set_text("");
    assert!(!imp.login_button.is_sensitive());
    assert!(!imp.sso_button.is_sensitive());
    imp.homeserver_row.set_text("example.org");
    assert!(imp.login_button.is_sensitive());
    assert!(imp.sso_button.is_sensitive());
    imp.homeserver_row.set_text("   ");
    assert!(!imp.login_button.is_sensitive());
}

#[test]
fn sign_in_needs_username_password() {
    assert!(password_ready(true, "alice", "secret"));
    assert!(password_ready(true, "alice", "  "), "spaces are a password");
    assert!(!password_ready(true, "  ", "secret"));
    assert!(!password_ready(true, "alice", ""));
    assert!(!password_ready(false, "alice", "secret"));
}

#[test]
fn edit_clears_old_error() {
    skip_without_gtk!();
    let view = LoginView::default();
    let imp = view.imp();
    view.show_error("refused");
    assert!(imp.error_label.is_visible());
    imp.username_row.set_text("bob");
    assert!(!imp.error_label.is_visible());
}

// A failed attempt keeps the password for a retry. Success clears it, so the form starts empty
// for the next sign-in after a sign-out.
#[test]
fn password_clears_after_sign_in() {
    skip_without_gtk!();
    let view = LoginView::default();
    let imp = view.imp();
    imp.password_row.set_text("hunter2");

    view.finish(
        Err(crate::matrix::SessionError::NoSession),
        super::Way::Password,
    );
    assert_eq!(imp.password_row.text(), "hunter2", "kept for a retry");

    view.finish(
        Ok(crate::test_support::offline_client()),
        super::Way::Password,
    );
    assert_eq!(imp.password_row.text(), "");
}

// The login page can reopen without a sign-in in between, such as after a session expires.
// A password typed for a canceled attempt must not stay.
#[test]
fn clear_password_empties_field() {
    skip_without_gtk!();
    let view = LoginView::default();
    view.imp().password_row.set_text("hunter2");
    view.clear_password();
    assert_eq!(view.imp().password_row.text(), "");
}

#[test]
fn form_starts_with_last_homeserver() {
    skip_without_gtk!();
    let view = LoginView::default();
    view.seed_homeserver("example.org");
    assert_eq!(view.imp().homeserver_row.text(), "example.org");
    assert!(view.imp().sso_button.is_sensitive());
}

#[test]
fn login_view_loads_its_template() {
    skip_without_gtk!();
    let view = LoginView::default();
    let imp = view.imp();
    assert!(!imp.error_label.is_visible());
    assert!(imp
        .sso_button
        .child()
        .and_downcast::<gtk::Label>()
        .unwrap()
        .label()
        .contains("Browser"));
    // The text is its own label and can wrap.
    assert!(imp
        .homeserver_link
        .child()
        .and_downcast::<gtk::Label>()
        .expect("the link holds a label")
        .text()
        .contains("Find a homeserver"));
}

#[test]
fn validate_reports_missing_in_order() {
    assert_eq!(
        validate_credentials("", "u", "p"),
        Err(CredentialError::Homeserver)
    );
    assert_eq!(
        validate_credentials("   ", "u", "p"),
        Err(CredentialError::Homeserver)
    );
    assert_eq!(
        validate_credentials("h", "", "p"),
        Err(CredentialError::Username)
    );
    assert_eq!(
        validate_credentials("h", "  ", "p"),
        Err(CredentialError::Username)
    );
    assert_eq!(
        validate_credentials("h", "u", ""),
        Err(CredentialError::Password)
    );
    assert!(validate_credentials("h", "u", "p").is_ok());
}

#[test]
fn password_may_contain_only_spaces() {
    assert!(validate_credentials("h", "u", "   ").is_ok());
}

#[test]
fn full_user_id_names_homeserver() {
    assert_eq!(
        super::homeserver_for("https://matrix.org", "@alice:example.org"),
        "example.org"
    );
    assert_eq!(
        super::homeserver_for("", " @alice:example.org "),
        "example.org"
    );
}

#[test]
fn user_id_field_names_server() {
    let field = "@alice:example.org";
    assert!(super::is_user_id(field));
    assert_eq!(super::homeserver_for(field, field), "example.org");
    assert!(!super::is_user_id("https://matrix.org"));
    assert_eq!(
        super::homeserver_for("https://matrix.org", "https://matrix.org"),
        "https://matrix.org"
    );
}

#[test]
fn bare_username_returns_trimmed_field() {
    assert_eq!(
        super::homeserver_for(" https://matrix.org ", "alice"),
        "https://matrix.org"
    );
}

#[test]
fn malformed_id_falls_back_to_field() {
    assert_eq!(
        super::homeserver_for("https://matrix.org", "@alice"),
        "https://matrix.org"
    );
    assert_eq!(
        super::homeserver_for("https://matrix.org", "@:"),
        "https://matrix.org"
    );
}

#[test]
fn field_on_id_server_kept() {
    assert_eq!(
        super::homeserver_for("https://matrix.example.org/", "@alice:example.org"),
        "https://matrix.example.org/"
    );
    assert_eq!(
        super::homeserver_for("example.org", "@alice:example.org"),
        "example.org"
    );
    assert_eq!(
        super::homeserver_for("https://example.org:8448", "@alice:example.org"),
        "https://example.org:8448"
    );
    // A suffix that isn't a label boundary is another host.
    assert_eq!(
        super::homeserver_for("https://badexample.org", "@alice:example.org"),
        "example.org"
    );
}

// The SDK parses the field as a URL, so a `#`, `?`, `\` or userinfo that ends in the
// server name must not pass as that server.
#[test]
fn spoofed_homeserver_field_is_replaced() {
    for field in [
        "https://evil.com#.example.org",
        "evil.com#.example.org",
        "https://evil.com?.example.org",
        "https://evil.com\\.example.org",
        "https://example.org@evil.com",
        "https://a.example.org@evil.com/",
        "https://evil.com/.example.org",
        "https://notexample.org",
        "https://example.org.evil.com",
    ] {
        assert_eq!(
            super::homeserver_for(field, "@alice:example.org"),
            "example.org",
            "{field}"
        );
    }
}

#[test]
fn homeserver_keeps_case_port_path() {
    for field in [
        "https://Matrix.Example.ORG",
        "matrix.example.org:8448",
        "http://example.org:8008/",
        "https://matrix.example.org/_matrix/",
    ] {
        assert_eq!(super::homeserver_for(field, "@alice:example.org"), field);
    }
}

#[test]
fn server_name_keeps_its_port() {
    assert_eq!(
        super::homeserver_for("https://matrix.org", "@alice:example.org:8448"),
        "example.org:8448"
    );
}

#[test]
fn ip_server_matches_only_itself() {
    assert_eq!(
        super::homeserver_for("https://[::1]:8448", "@alice:[::1]"),
        "https://[::1]:8448"
    );
    assert_eq!(
        super::homeserver_for("https://10.0.0.1", "@alice:[::1]"),
        "[::1]"
    );
    assert_eq!(
        super::homeserver_for("http://127.0.0.1:8008", "@alice:127.0.0.1:8008"),
        "http://127.0.0.1:8008"
    );
}

#[test]
fn require_trims_and_reports_missing() {
    assert!(require("  x ", CredentialError::Homeserver).is_ok());
    assert_eq!(
        require("   ", CredentialError::Username),
        Err(CredentialError::Username)
    );
}

#[test]
fn create_hidden_unless_server_allows() {
    skip_without_gtk!();
    let view = super::LoginView::default();
    let imp = view.imp();
    view.show_methods(crate::matrix::SignInMethods::UNKNOWN);
    assert!(!imp.create_button.property::<bool>("visible"));
    let oauth = crate::matrix::SignInMethods {
        password: false,
        browser: true,
        register: true,
        sync: true,
    };
    view.show_methods(oauth);
    assert!(imp.create_button.property::<bool>("visible"));
}

#[test]
fn server_without_sync_offers_nothing() {
    skip_without_gtk!();
    let view = super::LoginView::default();
    let imp = view.imp();
    let old = crate::matrix::SignInMethods {
        sync: false,
        ..crate::matrix::SignInMethods::UNKNOWN
    };
    view.show_methods(old);
    assert!(!imp.login_button.property::<bool>("visible"));
    assert!(!imp.sso_button.property::<bool>("visible"));
    assert!(imp.error_label.is_visible());
    view.show_methods(crate::matrix::SignInMethods::UNKNOWN);
    assert!(imp.login_button.property::<bool>("visible"));
    assert!(!imp.error_label.is_visible());
}
