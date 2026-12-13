use crate::onboarding::state::TipId;

pub(crate) fn tip_title(id: TipId) -> String {
    match id {
        TipId::RoomOpened => gettextrs::gettext("Write a message"),
        TipId::ThreadOpened => gettextrs::gettext("Threads"),
        TipId::EncryptedRoom => gettextrs::gettext("Encrypted room"),
        TipId::WidgetsPanel => gettextrs::gettext("Widgets"),
        TipId::InviteArrived => gettextrs::gettext("New invite"),
        TipId::KnockArrived => gettextrs::gettext("Join request"),
        TipId::SendFailed => gettextrs::gettext("Message failed to send"),
        TipId::LongRoom => gettextrs::gettext("Jump to a date"),
        TipId::ModeratorPowers => gettextrs::gettext("Moderation tools"),
        TipId::DraftKept => gettextrs::gettext("Draft saved"),
    }
}

/// A tip with no button label has no action.
pub(crate) fn tip_copy(id: TipId) -> (String, Option<String>) {
    match id {
        TipId::RoomOpened => (
            gettextrs::gettext("Type a message and press Enter to send."),
            None,
        ),
        TipId::ThreadOpened => (
            gettextrs::gettext(
                "Threads keep replies separate from the main chat. Select this button to view all \
                 threads in this room.",
            ),
            None,
        ),
        TipId::EncryptedRoom => (
            gettextrs::gettext(
                "Messages in this room are encrypted. Verify this device with your recovery key \
                 or another device to read older history.",
            ),
            Some(gettextrs::gettext("Verify This Device")),
        ),
        TipId::WidgetsPanel => (
            gettextrs::gettext(
                "Widgets are web apps embedded in a room. Use Open Here to load a widget inside \
                 Breve.",
            ),
            None,
        ),
        TipId::InviteArrived => (
            gettextrs::gettext(
                "Join or decline this invitation here, or review all invitations and join requests \
                 in Requests.",
            ),
            Some(gettextrs::gettext("Open Requests")),
        ),
        TipId::KnockArrived => (
            gettextrs::gettext(
                "Review people asking to join this room. Select Invite to accept or Decline to \
                 reject, with any message shown below their name.",
            ),
            None,
        ),
        TipId::SendFailed => (
            gettextrs::gettext(
                "This message failed to send. Select Retry to try again or Delete to remove it.",
            ),
            None,
        ),
        TipId::LongRoom => (
            gettextrs::gettext(
                "Use Search and History in this menu to jump to a date or search locally cached \
                 messages.",
            ),
            None,
        ),
        TipId::ModeratorPowers => (
            gettextrs::gettext(
                "Open a member's menu to change their role, mute, remove, or ban them, with an \
                 optional reason and message cleanup.",
            ),
            None,
        ),
        TipId::DraftKept => (
            gettextrs::gettext("Your unsent message is saved locally on this device."),
            None,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::onboarding::state::ALL_TIPS;

    #[test]
    fn every_tip_has_text() {
        for tip in ALL_TIPS {
            assert!(!tip_title(tip).trim().is_empty(), "{tip:?} has no title");
            let (body, action) = tip_copy(tip);
            assert!(!body.trim().is_empty(), "{tip:?} has no body");
            if let Some(label) = action {
                assert!(!label.trim().is_empty(), "{tip:?} has a blank button");
            }
        }
    }

    #[test]
    fn only_two_tips_offer_button() {
        for tip in ALL_TIPS {
            let has_button = tip_copy(tip).1.is_some();
            let expected = matches!(tip, TipId::EncryptedRoom | TipId::InviteArrived);
            assert_eq!(has_button, expected, "{tip:?}");
        }
    }

    #[test]
    fn no_tip_names_shortcut() {
        for tip in ALL_TIPS {
            assert!(!tip_copy(tip).0.contains("Ctrl"), "{tip:?}");
        }
    }
}
