//! The trust mark of an encrypted message on its row.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::*;
use crate::models::{ItemKind, Trust};

#[test]
fn only_mark_builds_trust_parts() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let item = item_of(ItemKind::Message);
    row.refresh_trust(&item);
    assert!(row.imp().trust_line.borrow().is_none());
    assert!(row.imp().trust_icon.borrow().is_none());
}

#[test]
fn warning_text_shows_under_body() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let item = item_of(ItemKind::Message);
    item.set_trust(Trust::UnsignedDevice);
    row.refresh_trust(&item);
    let (line, label) = row.imp().trust_line.borrow().clone().expect("built");
    assert!(line.get_visible());
    assert_eq!(
        Some(label.label().to_string()),
        Trust::UnsignedDevice.words()
    );
    assert!(
        !line.is_ancestor(&row.imp().header_box.get()),
        "warning outside header"
    );
    assert!(row.imp().trust_icon.borrow().is_none());

    item.set_trust(Trust::None);
    row.refresh_trust(&item);
    assert!(!line.get_visible());
}

#[test]
fn backup_key_is_quiet_icon() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let item = item_of(ItemKind::Message);
    item.set_trust(Trust::NotGuaranteed);
    row.refresh_trust(&item);
    let icon = row.imp().trust_icon.borrow().clone().expect("built");
    assert!(icon.get_visible());
    // A continuation and the IRC style hide the header, and the icon stays.
    assert_ne!(
        icon.parent().as_ref(),
        Some(row.imp().header_box.upcast_ref::<gtk::Widget>()),
        "icon outside header"
    );
    assert_eq!(
        icon.parent().as_ref(),
        Some(row.imp().message_box.upcast_ref::<gtk::Widget>())
    );
    assert_eq!(
        icon.tooltip_text().map(|tip| tip.to_string()),
        Trust::NotGuaranteed.words()
    );
    assert!(row.imp().trust_line.borrow().is_none(), "no line of words");

    item.set_trust(Trust::IdentityReset);
    row.refresh_trust(&item);
    assert!(!icon.get_visible(), "warning hides icon");
}

#[test]
fn non_message_row_no_mark() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let item = item_of(ItemKind::State);
    item.set_trust(Trust::NotEncrypted);
    row.refresh_trust(&item);
    assert!(row.imp().trust_line.borrow().is_none());
}

#[test]
fn identity_note_names_one_member() {
    use crate::domain::identity_change::{ChangeKind, ChangeList};
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let banner = view.imp().identity_note.get();
    view.show_identity_change();
    assert!(!banner.is_revealed(), "no change, no note");

    let mut list = ChangeList::default();
    list.apply([
        (
            "@alice:example.org".to_owned(),
            Some(("Alice".to_owned(), ChangeKind::Changed)),
        ),
        (
            "@<b>:x".to_owned(),
            Some(("<b>Bo".to_owned(), ChangeKind::VerifiedChanged)),
        ),
    ]);
    view.imp().notices.identity_changes.replace(list);
    view.show_identity_change();
    assert!(banner.is_revealed());
    assert!(banner.title().contains("<b>Bo"), "name kept as text");
    assert_eq!(
        banner.button_label().as_deref(),
        Some("Remove Verification")
    );

    view.imp()
        .notices
        .identity_changes
        .borrow_mut()
        .remove("@<b>:x");
    view.show_identity_change();
    assert!(banner.title().contains("Alice"));
    assert_eq!(banner.button_label().as_deref(), Some("Accept"));
    assert_eq!(banner.link_label().as_deref(), Some("View Profile"));
    assert!(
        banner.is_ancestor(&*view.imp().composer_column),
        "note in message box"
    );

    view.imp()
        .notices
        .identity_changes
        .borrow_mut()
        .remove("@alice:example.org");
    view.show_identity_change();
    assert!(!banner.is_revealed());
}

#[test]
fn identity_note_new_member_restarts() {
    use crate::domain::identity_change::{ChangeKind, ChangeList};
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let imp = view.imp();
    let one = |user: &str| {
        let mut list = ChangeList::default();
        list.apply([(user.to_owned(), Some(("N".to_owned(), ChangeKind::Changed)))]);
        list
    };
    imp.notices
        .identity_changes
        .replace(one("@alice:example.org"));
    view.show_identity_change();
    let first = imp
        .notices
        .identity_changed_at
        .get()
        .expect("the banner changed");
    imp.notices
        .identity_changes
        .replace(one("@alice:example.org"));
    view.show_identity_change();
    assert_eq!(
        imp.notices.identity_changed_at.get(),
        Some(first),
        "the same person"
    );
    imp.notices
        .identity_changes
        .replace(one("@bob:example.org"));
    view.show_identity_change();
    assert!(imp
        .notices
        .identity_changed_at
        .get()
        .is_some_and(|at| at >= first));
    assert_eq!(
        imp.notices
            .identity_shown
            .borrow()
            .as_ref()
            .map(|c| c.user_id.as_str()),
        Some("@bob:example.org")
    );
}
