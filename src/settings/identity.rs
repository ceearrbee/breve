//! Which accounts the user treats as one identity. Device-local settings hold the automatic rule,
//! the manual links and the accounts excluded from every group. [`crate::identity`] reads them.

use super::keys::{ACCOUNTS_KEPT_APART, ACCOUNT_GROUPS};
use super::SETTINGS;

/// Manual links: one entry per identity, each a space-separated list of user IDs. The
/// first ID in an entry is its anchor.
pub(crate) fn account_groups() -> Vec<String> {
    SETTINGS.with(|s| s.strv_or_empty(ACCOUNT_GROUPS))
}

pub(crate) fn set_account_groups(value: &[String]) {
    SETTINGS.with(|s| s.set_strv(ACCOUNT_GROUPS, value));
}

/// Accounts that never join an identity, whatever a name or a link says.
pub(crate) fn accounts_kept_apart() -> Vec<String> {
    SETTINGS.with(|s| s.strv_or_empty(ACCOUNTS_KEPT_APART))
}

pub(crate) fn set_accounts_kept_apart(value: &[String]) {
    SETTINGS.with(|s| s.set_strv(ACCOUNTS_KEPT_APART, value));
}
