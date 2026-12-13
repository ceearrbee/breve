//! Whether an invite to an encrypted room shares earlier messages (MSC4268), and the sentence that
//! says so. The SDK shares their keys with the invited user unless history is visible only from the
//! join or the invite. `Room::invite_user_by_id` does this, and every Breve invite calls it.

use matrix_sdk::ruma::events::room::history_visibility::HistoryVisibility;

/// Mirrors the SDK's rule. A visibility this build doesn't know counts as shared.
pub(crate) fn shares_history(visibility: &HistoryVisibility) -> bool {
    !matches!(
        visibility,
        HistoryVisibility::Joined | HistoryVisibility::Invited
    )
}

/// `encrypted` is `None` if the state didn't load. An unencrypted room has no keys to share and
/// gets no sentence.
pub(crate) fn invite_note(
    visibility: &HistoryVisibility,
    encrypted: Option<bool>,
) -> Option<String> {
    if encrypted == Some(false) {
        return None;
    }
    Some(if shares_history(visibility) {
        gettextrs::gettext("A person you invite also gets the keys for earlier messages")
    } else {
        gettextrs::gettext("A person you invite gets the keys for new messages only")
    })
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::room::history_visibility::HistoryVisibility;

    use super::{invite_note, shares_history};

    #[test]
    fn open_history_shared_with_invitee() {
        assert!(shares_history(&HistoryVisibility::Shared));
        assert!(shares_history(&HistoryVisibility::WorldReadable));
    }

    #[test]
    fn joined_invited_history_not_shared() {
        assert!(!shares_history(&HistoryVisibility::Joined));
        assert!(!shares_history(&HistoryVisibility::Invited));
    }

    #[test]
    fn unknown_visibility_counts_as_shared() {
        let unknown = HistoryVisibility::from("org.example.custom");
        assert!(shares_history(&unknown));
    }

    #[test]
    fn unencrypted_room_has_no_sentence() {
        assert_eq!(invite_note(&HistoryVisibility::Shared, Some(false)), None);
        assert_eq!(invite_note(&HistoryVisibility::Joined, Some(false)), None);
    }

    #[test]
    fn invite_note_encrypted_or_unloaded() {
        for encrypted in [Some(true), None] {
            let shared = invite_note(&HistoryVisibility::Shared, encrypted).expect("a sentence");
            let kept = invite_note(&HistoryVisibility::Joined, encrypted).expect("a sentence");
            assert!(shared.contains("also gets the keys"), "{shared}");
            assert!(kept.contains("new messages only"), "{kept}");
        }
    }
}
