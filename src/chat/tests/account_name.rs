//! Sender name above a message when the account mark shows beside it.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::*;
use crate::models::ItemKind;
use crate::settings::MessageStyle;

const ID: &str = "@alice:a.org";
const AMBIGUOUS: &str = "Alice (@alice:a.org)";

// A message from one account of a linked user, where another member has the same name.
fn marked_message() -> crate::models::TimelineItemObject {
    let item = item_of(ItemKind::Message);
    item.set_sender(AMBIGUOUS);
    item.set_sender_id(ID);
    item.set_account_tag("a.org");
    item.set_body("hello");
    item
}

#[test]
fn irc_nick_shows_user_id() {
    skip_without_gtk!();
    crate::settings::ACCOUNT_BESIDE_NAME.set(true);
    crate::settings::set_message_style(MessageStyle::Irc);

    let row = row_for(&marked_message());
    crate::test_support::pump();
    let imp = row.imp();
    assert!(!imp.header_box.is_visible(), "IRC has no header");
    assert_eq!(imp.gutter_nick.label(), AMBIGUOUS);

    crate::settings::set_message_style(MessageStyle::Warm);
    crate::settings::ACCOUNT_BESIDE_NAME.set(false);
}

#[test]
fn short_name_survives_receipt_update() {
    skip_without_gtk!();
    crate::settings::ACCOUNT_BESIDE_NAME.set(true);
    crate::settings::set_message_style(MessageStyle::Warm);

    let item = marked_message();
    let row = row_for(&item);
    crate::test_support::pump();
    let imp = row.imp();
    assert!(imp.account_label.get_visible());
    assert_eq!(imp.sender_label.label(), "Alice");

    item.set_sender(AMBIGUOUS);
    item.set_receipts_revision(item.receipts_revision().wrapping_add(1));
    crate::test_support::pump();
    assert_eq!(imp.sender_label.label(), "Alice", "ID stays off");

    crate::settings::ACCOUNT_BESIDE_NAME.set(false);
}
