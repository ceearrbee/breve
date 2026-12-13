//! Cost of signing out. Encrypted history survives only if the key backup holds every key and
//! the user can open it. This device's keys are deleted with its store.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Recovery {
    On,
    Off,
    /// Recovery exists, but this device does not hold its secrets.
    Incomplete,
    Unknown,
}

/// None of these queries the homeserver, except `keys_uploaded`, which waits briefly for
/// the upload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Facts {
    pub recovery: Recovery,
    pub backup_on: bool,
    pub keys_uploaded: bool,
    /// The account's identity signed this device.
    pub device_verified: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Risk {
    /// There is no recovery, and the keys are on this device only.
    NoRecovery,
    /// Recovery exists, but this device cannot use it and its keys are not in the backup.
    Incomplete,
    Unknown,
    Uploading,
    /// The backup holds every key, and the user can open it.
    Safe,
}

pub(crate) fn risk(facts: Facts) -> Risk {
    match facts.recovery {
        Recovery::Off => Risk::NoRecovery,
        Recovery::Incomplete => Risk::Incomplete,
        Recovery::Unknown => Risk::Unknown,
        Recovery::On if !facts.backup_on => Risk::Incomplete,
        Recovery::On if !facts.keys_uploaded => Risk::Uploading,
        Recovery::On => Risk::Safe,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Remedy {
    WaitForUpload,
    Recovery,
    /// Verifying this device gives it the recovery secrets.
    Verify,
    ExportKeys,
}

/// Lists remedies best first. Verification helps only when recovery exists and this device is
/// not verified.
pub(crate) fn remedies(risk: Risk, device_verified: bool) -> Vec<Remedy> {
    match risk {
        Risk::Safe => Vec::new(),
        Risk::Uploading => vec![Remedy::WaitForUpload],
        Risk::Incomplete if !device_verified => {
            vec![Remedy::Verify, Remedy::Recovery, Remedy::ExportKeys]
        }
        Risk::NoRecovery | Risk::Incomplete => vec![Remedy::Recovery, Remedy::ExportKeys],
        Risk::Unknown => vec![Remedy::ExportKeys],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(recovery: Recovery, backup_on: bool, keys_uploaded: bool) -> Facts {
        Facts {
            recovery,
            backup_on,
            keys_uploaded,
            device_verified: true,
        }
    }

    #[test]
    fn only_full_openable_backup_safe() {
        assert_eq!(risk(facts(Recovery::On, true, true)), Risk::Safe);
        assert_eq!(risk(facts(Recovery::On, true, false)), Risk::Uploading);
        assert_eq!(risk(facts(Recovery::On, false, false)), Risk::Incomplete);
        assert_eq!(
            risk(facts(Recovery::Incomplete, true, true)),
            Risk::Incomplete
        );
        assert_eq!(risk(facts(Recovery::Off, false, false)), Risk::NoRecovery);
        assert_eq!(risk(facts(Recovery::Unknown, true, true)), Risk::Unknown);
    }

    #[test]
    fn each_risk_offers_its_remedies() {
        assert!(remedies(Risk::Safe, false).is_empty());
        assert_eq!(remedies(Risk::Uploading, true), vec![Remedy::WaitForUpload]);
        assert_eq!(
            remedies(Risk::NoRecovery, false),
            vec![Remedy::Recovery, Remedy::ExportKeys]
        );
        assert_eq!(remedies(Risk::Incomplete, false)[0], Remedy::Verify);
        assert!(!remedies(Risk::Incomplete, true).contains(&Remedy::Verify));
        assert_eq!(remedies(Risk::Unknown, true), vec![Remedy::ExportKeys]);
    }
}
