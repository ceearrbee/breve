//! Rules for Receive Messages While Signed Out (MSC3814): switch state and its text. SDK calls are
//! in `crate::matrix::dehydrated`. A dehydrated device is a virtual device the homeserver holds.
//! The SDK renews it weekly while Breve runs. After a restart, renewing needs the recovery key.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Standing {
    /// This account didn't turn it on here.
    Off,
    Renewing,
    /// On, but Breve hasn't renewed the device since it started. The homeserver's copy ages
    /// until the user renews it.
    Stale,
}

/// `turned_on_by` is the user ID that turned it on (empty if none), `user` the session's user ID,
/// and `renewing` whether this run is renewing the device.
pub(crate) fn standing(turned_on_by: &str, user: &str, renewing: bool) -> Standing {
    if turned_on_by.is_empty() || turned_on_by != user {
        Standing::Off
    } else if renewing {
        Standing::Renewing
    } else {
        Standing::Stale
    }
}

impl Standing {
    pub(crate) fn on(self) -> bool {
        self != Self::Off
    }

    pub(crate) fn offers_renew(self) -> bool {
        self == Self::Stale
    }

    pub(crate) fn subtitle(self) -> String {
        match self {
            Self::Off => gettextrs::gettext(
                "Your homeserver keeps a device that receives message keys while all your devices are signed out. Turning this on requires your recovery key.",
            ),
            Self::Renewing => {
                gettextrs::gettext("On. Renewed weekly while the app is running.")
            }
            Self::Stale => gettextrs::gettext(
                "On. Not renewed since startup. Renew it with your recovery key.",
            ),
        }
    }
}

/// Whether to show the settings group: recovery is on and unlocked on this device, and the
/// homeserver supports the endpoint. `supported` is `None` while unknown.
pub(crate) fn offered(recovery_ready: bool, supported: Option<bool>) -> bool {
    recovery_ready && supported == Some(true)
}

/// `imported` is the number of room keys that rehydrating the earlier device gave.
pub(crate) fn started_message(imported: usize) -> String {
    if imported == 0 {
        return gettextrs::gettext("Done. Your homeserver now keeps a device for you.");
    }
    crate::support::i18n::ngettext(
        "Done. Imported {n} key from the previous device.",
        "Done. Imported {n} keys from the previous device.",
        imported,
    )
}

#[cfg(test)]
mod tests {
    use super::{offered, standing, started_message, Standing};

    #[test]
    fn nothing_turned_on_is_off() {
        assert_eq!(standing("", "@alice:example.org", true), Standing::Off);
        assert_eq!(standing("", "@alice:example.org", false), Standing::Off);
    }

    #[test]
    fn other_user_reads_off() {
        assert_eq!(
            standing("@bob:example.org", "@alice:example.org", true),
            Standing::Off
        );
    }

    #[test]
    fn renewing_run_renews_else_stale() {
        assert_eq!(
            standing("@alice:example.org", "@alice:example.org", true),
            Standing::Renewing
        );
        assert_eq!(
            standing("@alice:example.org", "@alice:example.org", false),
            Standing::Stale
        );
    }

    #[test]
    fn only_stale_device_offers_renewal() {
        assert!(Standing::Stale.offers_renew());
        assert!(!Standing::Renewing.offers_renew());
        assert!(!Standing::Off.offers_renew());
        assert!(Standing::Stale.on() && Standing::Renewing.on());
        assert!(!Standing::Off.on());
    }

    #[test]
    fn each_standing_has_own_text() {
        let words: Vec<String> = [Standing::Off, Standing::Renewing, Standing::Stale]
            .iter()
            .map(|standing| standing.subtitle())
            .collect();
        assert!(words.iter().all(|text| !text.is_empty()));
        assert_ne!(words[0], words[1]);
        assert_ne!(words[1], words[2]);
    }

    #[test]
    fn group_needs_recovery_support() {
        assert!(offered(true, Some(true)));
        assert!(!offered(false, Some(true)));
        assert!(!offered(true, Some(false)));
        assert!(!offered(true, None));
    }

    #[test]
    fn message_counts_keys() {
        assert_eq!(
            started_message(0),
            "Done. Your homeserver now keeps a device for you."
        );
        assert_eq!(
            started_message(1),
            "Done. Imported 1 key from the previous device."
        );
        assert_eq!(
            started_message(12),
            "Done. Imported 12 keys from the previous device."
        );
    }
}
