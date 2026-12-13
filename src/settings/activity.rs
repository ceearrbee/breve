//! Public read receipts and typing notices, each with its own switch. The Hidden presence turns
//! both off, which keeps anything from contradicting the offline state the homeserver shows.

use super::{PRESENCE, SEND_READ_RECEIPTS, SEND_TYPING_NOTIFICATIONS};

/// Stored value of the Hidden presence, which publishes `offline`.
pub(crate) const HIDDEN_PRESENCE: &str = "invisible";

fn shares_activity(switch: bool, presence: &str) -> bool {
    switch && presence != HIDDEN_PRESENCE
}

/// False sends private receipts, which mark the room read on the user's other devices only.
pub(crate) fn public_read_receipts() -> bool {
    shares_activity(SEND_READ_RECEIPTS.get(), &PRESENCE.get())
}

/// Follows the account setting, unless the room keeps its read marks private (join sheet).
pub(crate) fn public_receipts_in(room_id: &str) -> bool {
    public_read_receipts() && !private_receipt_rooms().iter().any(|id| id == room_id)
}

/// Returns `(public, private)` room IDs.
pub(crate) fn split_by_receipts(ids: Vec<String>) -> (Vec<String>, Vec<String>) {
    let shared = public_read_receipts();
    let private = private_receipt_rooms();
    split_rooms(ids, shared, &private)
}

fn split_rooms(ids: Vec<String>, shared: bool, private: &[String]) -> (Vec<String>, Vec<String>) {
    if !shared {
        return (Vec::new(), ids);
    }
    ids.into_iter().partition(|id| !private.contains(id))
}

pub(crate) fn private_receipt_rooms() -> Vec<String> {
    super::SETTINGS.with(|s| s.strv_or_empty(super::keys::ROOM_PRIVATE_RECEIPTS))
}

pub(crate) fn set_private_receipts(room_id: &str, private: bool) {
    let mut rooms = private_receipt_rooms();
    rooms.retain(|id| id != room_id);
    if private {
        rooms.push(room_id.to_owned());
    }
    super::SETTINGS.with(|s| s.set_strv(super::keys::ROOM_PRIVATE_RECEIPTS, &rooms));
}

pub(crate) fn sends_typing_notices() -> bool {
    shares_activity(SEND_TYPING_NOTIFICATIONS.get(), &PRESENCE.get())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_room_sends_private_mark() {
        let ids = vec!["!a".to_owned(), "!b".to_owned()];
        let (public, private) = split_rooms(ids.clone(), true, &["!b".to_owned()]);
        assert_eq!(public, ["!a"]);
        assert_eq!(private, ["!b"]);
        let (public, private) = split_rooms(ids, false, &[]);
        assert!(public.is_empty(), "private marks only");
        assert_eq!(private.len(), 2);
    }

    #[test]
    fn hidden_presence_shares_no_activity() {
        assert!(shares_activity(true, "online"));
        assert!(shares_activity(true, "away"));
        assert!(!shares_activity(true, HIDDEN_PRESENCE));
        assert!(
            !shares_activity(false, "online"),
            "the switch still decides"
        );
    }
}
