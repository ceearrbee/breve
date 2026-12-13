#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Why {
    /// No reason is known, and the key may still arrive.
    Waiting,
    BeforeYouJoined,
    /// The key backup could decrypt it, or the sender shares keys only with verified
    /// devices, but this device is not verified.
    VerifyThisDevice,
    /// Older than this device, and the account has no backup.
    BackupOff,
    /// The sender's device is unverified or unknown to this device.
    SenderDeviceUnverified,
    /// The sender's identity changed after the user verified it.
    SenderIdentityChanged,
    Withheld,
    Damaged,
}

pub(crate) fn line(why: Why) -> String {
    let text = match why {
        Why::Waiting => gettextrs::gettext("Can't decrypt this message yet"),
        Why::BeforeYouJoined => {
            gettextrs::gettext("Sent before you joined. You can't decrypt this message")
        }
        Why::VerifyThisDevice => gettextrs::gettext("Verify this device to read this message"),
        Why::BackupOff => gettextrs::gettext(
            "This message is older than this device, and your account has no key backup",
        ),
        Why::SenderDeviceUnverified => {
            gettextrs::gettext("Message hidden because the sending device isn't verified")
        }
        Why::SenderIdentityChanged => gettextrs::gettext(
            "Message hidden because the sender's identity changed after verification",
        ),
        Why::Withheld => {
            gettextrs::gettext("The sender didn't share the key for this message with this device")
        }
        Why::Damaged => {
            gettextrs::gettext("Couldn't decrypt this message because it arrived damaged")
        }
    };
    format!("🔒 {text}")
}

/// Label of a button that opens the Encryption page. `None` when nothing on this device
/// can help.
pub(crate) fn help(why: Why) -> Option<String> {
    match why {
        Why::Waiting => Some(gettextrs::gettext("Unlock Encrypted History…")),
        Why::VerifyThisDevice => Some(gettextrs::gettext("Verify This Device…")),
        Why::BeforeYouJoined
        | Why::BackupOff
        | Why::SenderDeviceUnverified
        | Why::SenderIdentityChanged
        | Why::Withheld
        | Why::Damaged => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Why; 8] = [
        Why::Waiting,
        Why::BeforeYouJoined,
        Why::VerifyThisDevice,
        Why::BackupOff,
        Why::SenderDeviceUnverified,
        Why::SenderIdentityChanged,
        Why::Withheld,
        Why::Damaged,
    ];

    #[test]
    fn each_reason_has_own_line() {
        let lines: Vec<String> = ALL.iter().map(|why| line(*why)).collect();
        for (index, text) in lines.iter().enumerate() {
            assert!(text.starts_with("🔒 "), "{text}");
            assert!(!lines[index + 1..].contains(text), "{text} is not unique");
        }
    }

    #[test]
    fn only_fixable_reason_offers_help() {
        assert!(help(Why::Waiting).is_some());
        assert_eq!(
            help(Why::VerifyThisDevice).as_deref(),
            Some("Verify This Device…")
        );
        for why in [
            Why::BeforeYouJoined,
            Why::BackupOff,
            Why::SenderDeviceUnverified,
            Why::SenderIdentityChanged,
            Why::Withheld,
            Why::Damaged,
        ] {
            assert!(help(why).is_none(), "{why:?}");
        }
    }
}
