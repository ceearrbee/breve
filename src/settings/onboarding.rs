//! Which tutorial surfaces the user has already seen. Two booleans gate the first-run tour and the
//! guided pointers, and an array of IDs holds the seen tips. [`crate::onboarding::state`] reads it.

use glib::prelude::ToVariant as _;
use gtk::prelude::SettingsExtManual as _;

use super::keys::{
    ONBOARDING_CHECKLIST, ONBOARDING_TIPS_SEEN, ONBOARDING_WALKS_SEEN, RECOVERY_OFFERED,
};
use super::{Settings, SETTINGS};

impl Settings {
    pub(super) fn strv_or_empty(&self, key: &str) -> Vec<String> {
        self.inner.as_ref().map_or_else(Vec::new, |settings| {
            settings
                .strv(key)
                .into_iter()
                .map(|value| value.to_string())
                .collect()
        })
    }

    pub(super) fn set_strv(&self, key: &str, value: &[String]) {
        self.write(key, &value.to_variant());
    }
}

pub(crate) fn tips_seen() -> Vec<String> {
    SETTINGS.with(|s| s.strv_or_empty(ONBOARDING_TIPS_SEEN))
}

/// An empty slice shows each tip again.
pub(crate) fn set_tips_seen(value: &[String]) {
    SETTINGS.with(|s| s.set_strv(ONBOARDING_TIPS_SEEN, value));
}

pub(crate) fn walks_seen() -> Vec<String> {
    SETTINGS.with(|s| s.strv_or_empty(ONBOARDING_WALKS_SEEN))
}

/// An empty slice offers each walk again.
pub(crate) fn set_walks_seen(value: &[String]) {
    SETTINGS.with(|s| s.set_strv(ONBOARDING_WALKS_SEEN, value));
}

/// User IDs of accounts that were already asked at startup to turn on recovery.
pub(crate) fn recovery_offered() -> Vec<String> {
    SETTINGS.with(|s| s.strv_or_empty(RECOVERY_OFFERED))
}

pub(crate) fn set_recovery_offered(value: &[String]) {
    SETTINGS.with(|s| s.set_strv(RECOVERY_OFFERED, value));
}

pub(crate) fn checklist_done() -> Vec<String> {
    SETTINGS.with(|s| s.strv_or_empty(ONBOARDING_CHECKLIST))
}

pub(crate) fn set_checklist_done(value: &[String]) {
    SETTINGS.with(|s| s.set_strv(ONBOARDING_CHECKLIST, value));
}
