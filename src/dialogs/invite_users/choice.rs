//! Rules for Invite People, with no UI code.

use matrix_sdk::ruma::OwnedUserId;

use crate::dialogs::choice_set::{ChoiceSet, Chosen};
use crate::domain::invite_state::InviteState;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InviteCandidate {
    pub user_id: String,
    pub name: String,
}

impl InviteCandidate {
    pub(crate) fn new(user_id: &str, name: &str) -> Self {
        Self {
            user_id: user_id.to_owned(),
            name: name.to_owned(),
        }
    }

    /// The user ID when the person has no name.
    pub(crate) fn label(&self) -> &str {
        if self.name.trim().is_empty() {
            &self.user_id
        } else {
            &self.name
        }
    }
}

impl Chosen for InviteCandidate {
    fn key(&self) -> &str {
        &self.user_id
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    Duplicate,
    NotAUserId,
    /// The candidate is the user's own account.
    Own,
    /// The candidate is already in the room, invited or banned.
    Closed(InviteState),
}

/// `None` if the candidate can be selected, otherwise the reason they can't.
pub(crate) fn standing(user_id: &str, own: Option<&str>, state: InviteState) -> Option<Refusal> {
    if OwnedUserId::try_from(user_id).is_err() {
        Some(Refusal::NotAUserId)
    } else if own == Some(user_id) {
        Some(Refusal::Own)
    } else if state.open() {
        None
    } else {
        Some(Refusal::Closed(state))
    }
}

/// Text shown beside a row that can't be selected.
pub(crate) fn mark(refusal: Refusal) -> Option<String> {
    match refusal {
        Refusal::Own => InviteState::Joined.label(),
        Refusal::Closed(state) => state.label(),
        Refusal::NotAUserId => Some(gettextrs::gettext("Not a user ID")),
        Refusal::Duplicate => None,
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Selection {
    invite_candidates: ChoiceSet<InviteCandidate>,
}

impl Selection {
    /// Adds the candidate if [`standing`] permits it and they aren't already selected.
    pub(crate) fn add(
        &mut self,
        candidate_user: InviteCandidate,
        own: Option<&str>,
        state: InviteState,
    ) -> Result<(), Refusal> {
        if let Some(refusal) = standing(&candidate_user.user_id, own, state) {
            return Err(refusal);
        }
        if self.invite_candidates.add(candidate_user) {
            Ok(())
        } else {
            Err(Refusal::Duplicate)
        }
    }

    /// Returns `false` if the user wasn't selected.
    pub(crate) fn remove(&mut self, user_id: &str) -> bool {
        self.invite_candidates.remove(user_id)
    }

    pub(crate) fn contains(&self, user_id: &str) -> bool {
        self.invite_candidates.contains(user_id)
    }

    pub(crate) fn invite_candidates(&self) -> &[InviteCandidate] {
        self.invite_candidates.items()
    }

    /// After an invite, users who didn't get one stay selected.
    pub(crate) fn keep_failed(&mut self, failed: &[String]) {
        self.invite_candidates.keep_only(failed);
    }
}

pub(crate) fn invite_label(count: usize) -> String {
    if count == 0 {
        gettextrs::gettext("Invite")
    } else {
        gettextrs::gettext("Invite {count}").replace("{count}", &count.to_string())
    }
}

pub(crate) fn invite_description(count: usize) -> String {
    let count_words = u32::try_from(count).unwrap_or(u32::MAX);
    gettextrs::ngettext(
        "Invite {count} person",
        "Invite {count} people",
        count_words,
    )
    .replace("{count}", &count.to_string())
}

/// Names who got an invite, then each user who didn't, with the reason. Each `failed` entry is a
/// name and a reason.
pub(crate) fn result_statement(invited: &[String], failed: &[(String, String)]) -> String {
    let mut parts = Vec::new();
    if !invited.is_empty() {
        parts.push(
            gettextrs::gettext("You invited {people}.").replace("{people}", &invited.join(", ")),
        );
    }
    for (name, reason) in failed {
        parts.push(
            gettextrs::gettext("{name} didn't get an invite. {reason}")
                .replace("{name}", name)
                .replace("{reason}", reason),
        );
    }
    parts.join(" ")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Link {
    Shown(String),
    Missing(String),
}

/// `Missing` with the reason for a DM or a room without an alias. Otherwise `Shown(link)`, built
/// from the alias.
pub(crate) fn link_of(direct: bool, has_address: bool, link: &str) -> Link {
    if direct {
        Link::Missing(gettextrs::gettext(
            "A direct message has no invite link. Invite people by name.",
        ))
    } else if !has_address {
        Link::Missing(gettextrs::gettext(
            "This room has no address, so it has no invite link. Add an address in Room Settings.",
        ))
    } else {
        Link::Shown(link.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: Option<&str> = Some("@me:example.org");

    fn alice() -> InviteCandidate {
        InviteCandidate::new("@alice:example.org", "Alice")
    }

    #[test]
    fn person_is_selected_once() {
        let mut selection = Selection::default();
        assert_eq!(selection.add(alice(), OWN, InviteState::Open), Ok(()));
        assert_eq!(
            selection.add(alice(), OWN, InviteState::Open),
            Err(Refusal::Duplicate)
        );
        assert_eq!(selection.invite_candidates().len(), 1);
    }

    #[test]
    fn own_user_cannot_be_selected() {
        let mut selection = Selection::default();
        let me = InviteCandidate::new("@me:example.org", "Me");
        assert_eq!(selection.add(me, OWN, InviteState::Open), Err(Refusal::Own));
        assert!(selection.invite_candidates().is_empty());
        assert_eq!(mark(Refusal::Own).as_deref(), Some("In the room"));
    }

    #[test]
    fn non_user_id_not_selectable() {
        let mut selection = Selection::default();
        for text in ["alice", "@alice", "", "#room:example.org"] {
            assert_eq!(
                selection.add(InviteCandidate::new(text, "Alice"), OWN, InviteState::Open),
                Err(Refusal::NotAUserId),
                "{text}"
            );
        }
        assert!(selection.invite_candidates().is_empty());
    }

    #[test]
    fn member_invitee_banned_not_selectable() {
        let mut selection = Selection::default();
        for state in [
            InviteState::Joined,
            InviteState::Invited,
            InviteState::Banned,
        ] {
            assert_eq!(
                selection.add(alice(), OWN, state),
                Err(Refusal::Closed(state))
            );
        }
        assert_eq!(
            mark(Refusal::Closed(InviteState::Joined)).as_deref(),
            Some("In the room")
        );
        assert_eq!(
            mark(Refusal::Closed(InviteState::Invited)).as_deref(),
            Some("Invited")
        );
        assert!(selection.invite_candidates().is_empty());
    }

    #[test]
    fn closed_states_ignore_own_id() {
        assert_eq!(
            standing("@alice:example.org", None, InviteState::Open),
            None
        );
        assert_eq!(
            standing("@alice:example.org", None, InviteState::Invited),
            Some(Refusal::Closed(InviteState::Invited))
        );
    }

    #[test]
    fn remove_reports_removal() {
        let mut selection = Selection::default();
        let bob = InviteCandidate::new("@bob:example.org", "Bob");
        selection
            .add(alice(), OWN, InviteState::Open)
            .expect("open");
        selection
            .add(bob.clone(), OWN, InviteState::Open)
            .expect("open");
        assert!(selection.remove("@alice:example.org"));
        assert!(
            !selection.remove("@alice:example.org"),
            "second remove ignored"
        );
        assert_eq!(selection.invite_candidates(), [bob]);
    }

    #[test]
    fn failed_people_stay_selected() {
        let mut selection = Selection::default();
        for id in [
            "@alice:example.org",
            "@bob:example.org",
            "@carol:example.org",
        ] {
            selection
                .add(InviteCandidate::new(id, ""), OWN, InviteState::Open)
                .expect("open");
        }
        selection.keep_failed(&["@bob:example.org".to_owned()]);
        assert_eq!(
            selection.invite_candidates(),
            [InviteCandidate::new("@bob:example.org", "")]
        );
        selection.keep_failed(&[]);
        assert!(selection.invite_candidates().is_empty());
    }

    #[test]
    fn label_counts_selection() {
        assert_eq!(invite_label(0), "Invite");
        assert_eq!(invite_label(1), "Invite 1");
        assert_eq!(invite_label(2), "Invite 2");
        assert_eq!(invite_description(1), "Invite 1 person");
        assert_eq!(invite_description(3), "Invite 3 people");
    }

    #[test]
    fn unnamed_user_displays_user_id() {
        assert_eq!(
            InviteCandidate::new("@alice:example.org", "  ").label(),
            "@alice:example.org"
        );
        assert_eq!(alice().label(), "Alice");
    }

    #[test]
    fn statement_names_each_failure() {
        assert_eq!(
            result_statement(&["Alice".to_owned(), "Bob".to_owned()], &[]),
            "You invited Alice, Bob."
        );
        let partial = result_statement(
            &["Alice".to_owned()],
            &[
                (
                    "Carol".to_owned(),
                    "You do not have the permission to do this.".to_owned(),
                ),
                (
                    "Dave".to_owned(),
                    "The homeserver did not accept it.".to_owned(),
                ),
            ],
        );
        assert_eq!(
            partial,
            "You invited Alice. Carol didn't get an invite. \
             You do not have the permission to do this. \
             Dave didn't get an invite. The homeserver did not accept it."
        );
        let none = result_statement(&[], &[("Carol".to_owned(), "No.".to_owned())]);
        assert!(!none.contains("You invited"), "{none}");
        assert_eq!(result_statement(&[], &[]), "");
    }

    #[test]
    fn dm_or_unaliased_no_link() {
        let link = "https://matrix.to/#/#apple:example.org";
        assert_eq!(link_of(false, true, link), Link::Shown(link.to_owned()));
        let direct = link_of(true, true, link);
        let no_address = link_of(false, false, link);
        assert!(matches!(direct, Link::Missing(_)));
        assert!(matches!(no_address, Link::Missing(_)));
        assert_ne!(direct, no_address, "distinct reasons");
    }
}
