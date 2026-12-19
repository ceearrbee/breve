#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Failure {
    /// The account has no recovery. This device has no secrets to give.
    NoRecovery,
    WrongCode,
    Expired,
    /// The new device or the homeserver lacks support.
    Unsupported,
    DeviceInUse,
    Other,
}

from_panicked!(Failure, |_| Self::Other);

pub(crate) fn words(failure: Failure) -> String {
    match failure {
        Failure::NoRecovery => gettextrs::gettext(
            "This device doesn't have all your account keys. Verify this device or turn on recovery, then try again.",
        ),
        Failure::WrongCode => gettextrs::gettext(
            "The numbers didn't match. Start over and enter the code shown on the new device.",
        ),
        Failure::Expired => gettextrs::gettext("The code expired. Start over."),
        Failure::Unsupported => gettextrs::gettext(
            "The new device or your homeserver doesn't support linking this way.",
        ),
        Failure::DeviceInUse => gettextrs::gettext(
            "A device with this ID already exists on your account. Start over on the new device.",
        ),
        Failure::Other => gettextrs::gettext(
            "Linking failed. Not all homeservers support it. Check the logs for details.",
        ),
    }
}

/// Exactly two ASCII digits, else `None`.
pub(crate) fn check_code(text: &str) -> Option<u8> {
    let text = text.trim();
    (text.len() == 2 && text.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_two_digits_are_code() {
        assert_eq!(check_code("07"), Some(7));
        assert_eq!(check_code(" 42 "), Some(42));
        assert_eq!(check_code("7"), None);
        assert_eq!(check_code("123"), None);
        assert_eq!(check_code("4a"), None);
        assert_eq!(check_code(""), None);
    }

    #[test]
    fn each_failure_has_own_sentence() {
        let all = [
            Failure::NoRecovery,
            Failure::WrongCode,
            Failure::Expired,
            Failure::Unsupported,
            Failure::DeviceInUse,
            Failure::Other,
        ];
        let sentences: std::collections::HashSet<String> = all.into_iter().map(words).collect();
        assert_eq!(sentences.len(), all.len());
    }
}
