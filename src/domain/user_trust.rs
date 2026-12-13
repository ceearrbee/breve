#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrustState {
    Verified,
    /// The user verified an earlier identity, which has changed since.
    WasVerified,
    Unverified,
    NoIdentity,
}

impl TrustState {
    /// `identity` holds the flags `(is_verified, was_previously_verified)`; `None` is no
    /// identity.
    pub(crate) fn of(identity: Option<(bool, bool)>) -> Self {
        match identity {
            None => Self::NoIdentity,
            Some((true, _)) => Self::Verified,
            Some((false, true)) => Self::WasVerified,
            Some((false, false)) => Self::Unverified,
        }
    }

    /// A verified user needs no flow, and with no identity the SDK has nothing to verify.
    pub(crate) fn offers_verify(self) -> bool {
        matches!(self, Self::WasVerified | Self::Unverified)
    }

    pub(crate) fn note(self) -> String {
        match self {
            Self::Verified => gettextrs::gettext("Verified"),
            Self::WasVerified => gettextrs::gettext(
                "Not verified. Their encryption identity changed after you verified them.",
            ),
            Self::Unverified => gettextrs::gettext("Not verified"),
            Self::NoIdentity => gettextrs::gettext("No encryption identity found for this person"),
        }
    }

    pub(crate) fn icon(self) -> Option<&'static str> {
        match self {
            Self::Verified => Some("security-high-symbolic"),
            Self::WasVerified => Some("dialog-warning-symbolic"),
            Self::Unverified => Some("security-medium-symbolic"),
            Self::NoIdentity => None,
        }
    }

    pub(crate) fn tone(self) -> Option<&'static str> {
        match self {
            Self::Verified => Some("success"),
            Self::WasVerified => Some("warning"),
            Self::Unverified | Self::NoIdentity => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UserDevice {
    pub id: String,
    /// Display name the owner gave it, cleaned. Empty if it has none.
    pub name: String,
    pub verified: bool,
    pub current: bool,
}

/// Order: this device first, then verified ones, then by name and ID.
pub(crate) fn order_devices(devices: &mut [UserDevice]) {
    devices.sort_by_cached_key(|device| {
        (
            !device.current,
            !device.verified,
            crate::support::casefold::key(&device.name),
            device.id.clone(),
        )
    });
}

pub(crate) fn device_title(device: &UserDevice) -> &str {
    if device.name.is_empty() {
        &device.id
    } else {
        &device.name
    }
}

/// The device ID, or "This device", and the verification state.
pub(crate) fn device_subtitle(device: &UserDevice) -> String {
    let place = if device.current {
        gettextrs::gettext("This device")
    } else {
        device.id.clone()
    };
    let state = if device.verified {
        gettextrs::gettext("Verified")
    } else {
        gettextrs::gettext("Not verified")
    };
    format!("{place} · {state}")
}

pub(crate) fn devices_summary(devices: &[UserDevice]) -> String {
    let verified = devices.iter().filter(|device| device.verified).count();
    let total = crate::support::i18n::ngettext("{n} device", "{n} devices", devices.len());
    let checked = gettextrs::gettext("{n} verified").replace("{n}", &verified.to_string());
    format!("{total} · {checked}")
}

#[cfg(test)]
mod tests {
    use super::{
        device_subtitle, device_title, devices_summary, order_devices, TrustState, UserDevice,
    };

    fn device(id: &str, name: &str, verified: bool, current: bool) -> UserDevice {
        UserDevice {
            id: id.to_owned(),
            name: name.to_owned(),
            verified,
            current,
        }
    }

    #[test]
    fn identity_flags_give_one_state() {
        assert_eq!(TrustState::of(None), TrustState::NoIdentity);
        assert_eq!(TrustState::of(Some((true, true))), TrustState::Verified);
        assert_eq!(
            TrustState::of(Some((true, false))),
            TrustState::Verified,
            "verified beats latch"
        );
        assert_eq!(TrustState::of(Some((false, true))), TrustState::WasVerified);
        assert_eq!(TrustState::of(Some((false, false))), TrustState::Unverified);
    }

    #[test]
    fn only_verifiable_person_offers_verify() {
        assert!(TrustState::Unverified.offers_verify());
        assert!(TrustState::WasVerified.offers_verify());
        assert!(!TrustState::Verified.offers_verify());
        assert!(!TrustState::NoIdentity.offers_verify());
    }

    #[test]
    fn trust_states_have_text_tone() {
        let all = [
            TrustState::Verified,
            TrustState::WasVerified,
            TrustState::Unverified,
            TrustState::NoIdentity,
        ];
        for state in all {
            assert!(!state.note().is_empty());
        }
        assert_eq!(TrustState::Verified.note(), "Verified");
        assert!(TrustState::WasVerified.note().starts_with("Not verified."));
        assert_eq!(TrustState::WasVerified.tone(), Some("warning"));
        assert_eq!(TrustState::NoIdentity.icon(), None);
    }

    #[test]
    fn devices_sort_this_verified_name() {
        let mut devices = vec![
            device("D", "zeta", false, false),
            device("C", "Alpha", false, false),
            device("B", "beta", true, false),
            device("A", "", true, false),
            device("E", "Phone", true, true),
            device("F", "alpha", false, false),
        ];
        order_devices(&mut devices);
        let order: Vec<&str> = devices.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(order, ["E", "A", "B", "C", "F", "D"]);
    }

    #[test]
    fn unnamed_device_title_is_id() {
        assert_eq!(device_title(&device("ABC", "", false, false)), "ABC");
        assert_eq!(device_title(&device("ABC", "Phone", false, false)), "Phone");
    }

    #[test]
    fn subtitle_names_place_and_state() {
        assert_eq!(
            device_subtitle(&device("ABC", "Phone", true, false)),
            "ABC · Verified"
        );
        assert_eq!(
            device_subtitle(&device("ABC", "Phone", false, true)),
            "This device · Not verified"
        );
    }

    #[test]
    fn summary_counts_devices_verified() {
        let one = [device("A", "", true, false)];
        assert_eq!(devices_summary(&one), "1 device · 1 verified");
        let three = [
            device("A", "", true, false),
            device("B", "", false, false),
            device("C", "", false, false),
        ];
        assert_eq!(devices_summary(&three), "3 devices · 1 verified");
        assert_eq!(devices_summary(&[]), "0 devices · 0 verified");
    }
}
