//! What's new card. It decides whether to show and builds its text from the release block of the
//! running version in [`crate::domain::changelog`], never from `Release.notes` of a newer version.

/// An empty `seen` means a fresh install, which shows no card.
pub(crate) fn should_show(running: &str, seen: &str) -> bool {
    upgraded(running, seen) && !lines_of(running).is_empty()
}

fn upgraded(running: &str, seen: &str) -> bool {
    !seen.is_empty() && crate::shell::updates::is_newer(running, seen)
}

/// Empty if the metadata has no block for this build.
pub(crate) fn lines() -> Vec<String> {
    lines_of(crate::config::VERSION)
}

fn lines_of(version: &str) -> Vec<String> {
    let Some(entry) = crate::domain::changelog::entry_for(version) else {
        return Vec::new();
    };
    entry.new_items().take(CARD_LINES).cloned().collect()
}

const CARD_LINES: usize = 3;

/// Names the version, so the card is never mistaken for an update offer.
pub(crate) fn version_label(version: &str) -> String {
    gettextrs::gettext("What's new in version {version}").replace("{version}", version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_install_has_no_card() {
        assert!(!upgraded(crate::config::VERSION, ""));
    }

    #[test]
    fn same_version_stays_hidden() {
        assert!(!upgraded(crate::config::VERSION, crate::config::VERSION));
    }

    // The lines come from the running build's release block, which is the version under test.
    #[test]
    fn upgrade_shows_card() {
        assert!(upgraded(crate::config::VERSION, "0.1.1"));
        assert_eq!(
            should_show(crate::config::VERSION, "0.1.1"),
            !lines().is_empty()
        );
    }

    #[test]
    fn older_build_keeps_card_hidden() {
        assert!(!should_show("0.1.47", "0.1.48"));
    }

    #[test]
    fn unparsed_version_hides_card() {
        assert!(!should_show("nightly", "0.1.48"));
        assert!(!should_show(crate::config::VERSION, "nightly"));
    }

    #[test]
    fn card_capped_at_three_lines() {
        assert!(lines().len() <= CARD_LINES, "card capped");
    }

    #[test]
    fn lines_come_from_running_release() {
        let entry = crate::domain::changelog::entry_for(crate::config::VERSION)
            .expect("the metadata names the running version");
        let new: Vec<String> = entry.new_items().take(CARD_LINES).cloned().collect();
        assert_eq!(lines(), new);
        assert!(lines_of("9.9.9").is_empty());
    }

    #[test]
    fn missing_release_block_skips_card() {
        assert!(!should_show("9.9.9", "0.1.1"));
    }

    #[test]
    fn heading_names_version() {
        assert_eq!(version_label("0.1.49"), "What's new in version 0.1.49");
    }
}
