//! Users in a room whose encryption identity changed, for the warning banner above the timeline.
//! [`ChangeList::apply`] merges the SDK stream's batches into one entry per user.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChangeKind {
    /// The identity isn't the one this device knew. Accept pins the new one.
    Changed,
    /// The user verified them, then their identity changed. Remove Verification accepts the new
    /// one. Verifying again also ends the warning.
    VerifiedChanged,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IdentityChange {
    pub user_id: String,
    pub name: String,
    pub kind: ChangeKind,
}

impl IdentityChange {
    pub(crate) fn title(&self) -> String {
        let template = match self.kind {
            ChangeKind::Changed => gettextrs::gettext("{name}'s encryption identity changed"),
            ChangeKind::VerifiedChanged => {
                gettextrs::gettext("{name}'s verified encryption identity changed")
            }
        };
        // A display name alone can imitate another user. The user ID goes next to it.
        let name = match crate::matrix::shown_name(Some(&self.name)) {
            Some(name) if name != self.user_id => format!("{name} ({})", self.user_id),
            _ => self.user_id.clone(),
        };
        template.replace("{name}", &name)
    }

    /// Text for the question before the button acts. It says what the button does and which choice
    /// is safer.
    pub(crate) fn consequence(&self) -> String {
        match self.kind {
            ChangeKind::Changed => gettextrs::gettext(
                "This happens when someone signs in on a new device or resets encryption, or if someone else controls their account. Verify them first to be sure.",
            ),
            ChangeKind::VerifiedChanged => gettextrs::gettext(
                "You previously verified this person. Removing verification clears the warning and unmarks them as verified. To keep trusting them, verify them again.",
            ),
        }
    }

    pub(crate) fn button(&self) -> String {
        match self.kind {
            ChangeKind::Changed => gettextrs::gettext("Accept"),
            ChangeKind::VerifiedChanged => gettextrs::gettext("Remove Verification"),
        }
    }
}

/// Clicks are ignored for this long after the banner changes. A click meant for the previous
/// content can't act on the new user.
pub(crate) const SETTLE: std::time::Duration = std::time::Duration::from_millis(600);

/// `changed_at` is when the content last changed.
pub(crate) fn click_is_safe(
    changed_at: Option<std::time::Instant>,
    now: std::time::Instant,
) -> bool {
    changed_at.is_none_or(|at| now.saturating_duration_since(at) >= SETTLE)
}

/// Users with a changed identity, ordered by user ID.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ChangeList(Vec<IdentityChange>);

impl ChangeList {
    /// A `None` change ends the user's warning. They were verified or pinned again, or left the
    /// room.
    pub(crate) fn apply(
        &mut self,
        batch: impl IntoIterator<Item = (String, Option<(String, ChangeKind)>)>,
    ) {
        for (user_id, change) in batch {
            self.0.retain(|known| known.user_id != user_id);
            if let Some((name, kind)) = change {
                self.0.push(IdentityChange {
                    user_id,
                    name,
                    kind,
                });
            }
        }
        self.0.sort_by(|a, b| a.user_id.cmp(&b.user_id));
    }

    pub(crate) fn remove(&mut self, user_id: &str) {
        self.0.retain(|known| known.user_id != user_id);
    }

    /// A change for a verified user comes first. It's the more serious one.
    pub(crate) fn first(&self) -> Option<&IdentityChange> {
        self.0
            .iter()
            .find(|known| known.kind == ChangeKind::VerifiedChanged)
            .or_else(|| self.0.first())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(user: &str, kind: ChangeKind) -> (String, Option<(String, ChangeKind)>) {
        (
            user.to_owned(),
            Some((user.trim_start_matches('@').to_owned(), kind)),
        )
    }

    #[test]
    fn title_drops_direction_override() {
        let change = IdentityChange {
            user_id: "@bob:example.org".into(),
            name: "\u{202e}Bob".into(),
            kind: ChangeKind::Changed,
        };
        assert_eq!(
            change.title(),
            "Bob (@bob:example.org)'s encryption identity changed"
        );
    }

    #[test]
    fn each_kind_states_consequence() {
        let of = |kind| IdentityChange {
            user_id: "@alice:example.org".into(),
            name: "Alice".into(),
            kind,
        };
        let changed = of(ChangeKind::Changed).consequence();
        let verified = of(ChangeKind::VerifiedChanged).consequence();
        assert!(!changed.is_empty() && !verified.is_empty());
        assert_ne!(changed, verified);
    }

    #[test]
    fn empty_list_shows_no_banner() {
        assert_eq!(ChangeList::default().first(), None);
    }

    #[test]
    fn verified_person_comes_first() {
        let mut list = ChangeList::default();
        list.apply([
            change("@alice:example.org", ChangeKind::Changed),
            change("@erin:example.org", ChangeKind::VerifiedChanged),
        ]);
        assert_eq!(
            list.first().map(|r| r.user_id.as_str()),
            Some("@erin:example.org")
        );
        list.remove("@erin:example.org");
        assert_eq!(
            list.first().map(|r| r.user_id.as_str()),
            Some("@alice:example.org")
        );
    }

    #[test]
    fn later_batch_replaces_ends_warning() {
        let mut list = ChangeList::default();
        list.apply([change("@bob:example.org", ChangeKind::Changed)]);
        list.apply([change("@bob:example.org", ChangeKind::VerifiedChanged)]);
        assert_eq!(list.0.len(), 1, "one warning per person");
        assert_eq!(
            list.first().map(|r| r.kind),
            Some(ChangeKind::VerifiedChanged)
        );
        list.apply([("@bob:example.org".to_owned(), None)]);
        assert_eq!(list.first(), None);
    }

    #[test]
    fn list_ordered_by_user_id() {
        let mut list = ChangeList::default();
        list.apply([
            change("@carol:example.org", ChangeKind::Changed),
            change("@alice:example.org", ChangeKind::Changed),
        ]);
        assert_eq!(
            list.first().map(|r| r.user_id.as_str()),
            Some("@alice:example.org")
        );
    }

    #[test]
    fn click_soon_after_banner_refused() {
        use std::time::{Duration, Instant};
        let at = Instant::now();
        assert!(!click_is_safe(Some(at), at + Duration::from_millis(100)));
        assert!(click_is_safe(Some(at), at + SETTLE));
        assert!(click_is_safe(Some(at), at + Duration::from_millis(700)));
        assert!(click_is_safe(None, at));
    }

    #[test]
    fn title_names_person_or_id() {
        let named = IdentityChange {
            user_id: "@bob:example.org".into(),
            name: "Bob".into(),
            kind: ChangeKind::Changed,
        };
        assert!(named.title().contains("Bob"));
        assert!(
            named.title().contains("@bob:example.org"),
            "name alone can imitate"
        );
        assert!(!named.title().contains("{name}"));
        let same = IdentityChange {
            name: "@bob:example.org".into(),
            ..named.clone()
        };
        assert_eq!(same.title().matches("@bob:example.org").count(), 1);
        let bare = IdentityChange {
            name: String::new(),
            ..named
        };
        assert!(bare.title().contains("@bob:example.org"));
    }

    #[test]
    fn each_kind_has_own_button() {
        let one = IdentityChange {
            user_id: "@bob:example.org".into(),
            name: "Bob".into(),
            kind: ChangeKind::Changed,
        };
        let two = IdentityChange {
            kind: ChangeKind::VerifiedChanged,
            ..one.clone()
        };
        assert_ne!(one.button(), two.button());
        assert_ne!(one.title(), two.title());
    }
}
