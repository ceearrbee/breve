use super::key_files::{passphrase_ok, Passphrase};
use super::*;

#[test]
fn checking_page_asks_again() {
    skip_without_gtk!();
    let page = SecurityPage::default();
    let checking = EncryptionStatus {
        session_verified: true,
        recovery: crate::matrix::RecoveryStatus::Disabled,
        backup: crate::matrix::BackupBlock::Unknown,
    };
    page.populate(checking);
    assert_eq!(page.imp().affordance.get(), RecoveryAffordance::Checking);
    assert!(page.imp().recheck_due.get());
    assert!(!page.imp().setup_group.get_visible());
    assert!(!page.imp().reset_group.get_visible());
    let settled = EncryptionStatus {
        backup: crate::matrix::BackupBlock::Clear,
        ..checking
    };
    page.imp().recheck_due.set(false);
    page.populate(settled);
    assert!(!page.imp().recheck_due.get(), "no recheck due");
}

// The key must not reappear on return, in screen sharing or in the primary selection.
#[test]
fn key_hidden_when_page_closes() {
    skip_without_gtk!();
    let page = SecurityPage::default();
    let window = gtk::Window::new();
    window.set_child(Some(&page));
    window.present();
    crate::test_support::pump();
    assert!(page.is_mapped());
    page.imp().setup_key_label.set_text("EsTc 1234");
    page.imp().key_group.set_visible(true);
    window.close();
    crate::test_support::pump();
    assert!(!page.imp().key_group.get_visible());
    assert_eq!(page.imp().setup_key_label.text(), "");
}

#[test]
fn key_hidden_when_page_unmapped() {
    skip_without_gtk!();
    let page = SecurityPage::default();
    assert!(!page.is_mapped());
    page.key_flow_done(Ok("EsTc 1234".to_owned()));
    assert_eq!(page.imp().setup_key_label.text(), "");
    assert!(!page.imp().key_group.get_visible());
}

#[test]
fn closed_page_key_opens_dialog() {
    assert!(key_needs_dialog(false));
    assert!(!key_needs_dialog(true));
}

#[test]
fn passphrase_needs_length_and_match() {
    assert!(!passphrase_ok(Passphrase::New, "", ""));
    assert!(!passphrase_ok(Passphrase::New, "short", "short"));
    assert!(!passphrase_ok(
        Passphrase::New,
        "long enough",
        "long enougj"
    ));
    assert!(passphrase_ok(Passphrase::New, "long enough", "long enough"));
    assert!(!passphrase_ok(Passphrase::Existing, "", ""));
    assert!(passphrase_ok(Passphrase::Existing, "x", ""));
}

// The SDK refuses a first set-up over a backup this device can't open.
#[test]
fn unopenable_backup_offers_replace() {
    let create = setup_copy(RecoveryAffordance::Create);
    let reset = setup_copy(RecoveryAffordance::Reset);
    assert_ne!(create, reset);
    assert!(reset.button.contains("Replace"));
    assert!(reset.title.contains("Replace"));
}

#[test]
fn security_page_builds_its_template() {
    skip_without_gtk!();
    let window = SecurityPage::default();
    assert_eq!(window.imp().session_row.title(), "Verification");
    window.restore();
    assert!(window.imp().client.borrow().is_none());
}

#[test]
fn restore_waits_for_key() {
    skip_without_gtk!();
    let page = SecurityPage::default();
    let imp = page.imp();
    assert!(!imp.restore_group.is_visible(), "hidden while it checks");
    assert!(!imp.restore_button.is_sensitive());
    imp.recovery_key_row.set_text("EsTb abcd");
    assert!(imp.restore_button.is_sensitive());
    imp.recovery_key_row.set_text("   ");
    assert!(!imp.restore_button.is_sensitive());
}

#[test]
fn reset_click_waits_for_answer() {
    skip_without_gtk!();
    let page = SecurityPage::default();
    page.imp()
        .client
        .replace(Some(crate::test_support::offline_client()));
    page.imp().reset_identity_button.emit_clicked();
    assert!(!page.imp().reset_identity_button.is_sensitive());
}
