//! Count on the Requests button: invites to you and knocks on rooms where you can answer
//! them. A request you sent waits for someone else and is not counted.

use crate::support::i18n::ngettext;

pub(crate) fn waiting(invites: u32, answerable_knocks: usize) -> u32 {
    invites.saturating_add(u32::try_from(answerable_knocks).unwrap_or(u32::MAX))
}

pub(crate) fn label(waiting: u32) -> String {
    if waiting == 0 {
        return gettextrs::gettext("Requests");
    }
    ngettext(
        "Requests: {n} request needs an answer",
        "Requests: {n} requests need an answer",
        waiting,
    )
}

/// The count follows the name while requests are waiting. The underscore marks the mnemonic.
pub(crate) fn menu_label(waiting: u32) -> String {
    match crate::domain::unread::badge(waiting) {
        Some(count) => gettextrs::gettext("_Requests ({n})").replace("{n}", &count),
        None => gettextrs::gettext("_Requests"),
    }
}

#[cfg(test)]
mod tests {
    use super::{label, menu_label, waiting};

    #[test]
    fn invites_and_knocks_sum_saturating() {
        assert_eq!(waiting(0, 0), 0);
        assert_eq!(waiting(2, 3), 5);
        assert_eq!(waiting(u32::MAX, 1), u32::MAX, "no overflow");
        assert_eq!(waiting(1, usize::MAX), u32::MAX, "no overflow");
    }

    #[test]
    fn button_label_shows_count() {
        assert_eq!(label(0), "Requests");
        assert_eq!(label(1), "Requests: 1 request needs an answer");
        assert_eq!(label(4), "Requests: 4 requests need an answer");
    }

    #[test]
    fn menu_label_counts_like_badge() {
        assert_eq!(menu_label(0), "_Requests");
        assert_eq!(menu_label(1), "_Requests (1)");
        assert_eq!(menu_label(99), "_Requests (99)");
        assert_eq!(menu_label(120), "_Requests (99+)");
    }
}
