//! Wording for power level changes: question, risks, refusals and result.

use matrix_sdk::ruma::OwnedUserId;

use crate::matrix::power::{Change, Refusal, Risk, Role, UserLevel};

pub(crate) fn question(change: &Change, risks: &[Risk], name: &str) -> String {
    if risks
        .iter()
        .any(|risk| matches!(risk, Risk::LowersYou { .. }))
    {
        return gettextrs::gettext("Lower Your Power Level?");
    }
    match change {
        Change::Person { .. } => {
            gettextrs::gettext("Change {name}'s Power Level?").replace("{name}", name)
        }
        Change::People { .. } => gettextrs::gettext("Change These Power Levels?"),
        Change::Rules(_) => gettextrs::gettext("Change Room Permissions?"),
    }
}

pub(crate) fn risk(risk: Risk, name: &str) -> String {
    match risk {
        Risk::LowersYou { from, to } => gettextrs::gettext(
            "Your power level will drop from {from} to {to}. You can't raise it again.",
        )
        .replace("{from}", &from.to_string())
        .replace("{to}", &to.to_string()),
        Risk::LosesControl => gettextrs::gettext("After this, you can't change permissions."),
        Risk::MatchesYou => gettextrs::gettext(
            "{name} gets the same power level as you. You can't lower it again.",
        )
        .replace("{name}", name),
        Risk::LosesRole => gettextrs::gettext(
            "{name} loses their role. Unmute doesn't give it back.",
        )
        .replace("{name}", name),
        Risk::EveryoneModerates => gettextrs::gettext(
            "All members at the default level can remove people and delete messages.",
        ),
        Risk::DefaultIsSilent => {
            gettextrs::gettext("A member at the default level can't send messages.")
        }
        Risk::WeakensBot => gettextrs::gettext(
            "The moderation bot in this room will lose permissions it needs. It might stop working here.",
        ),
    }
}

pub(crate) fn risks(risks: &[Risk], name: &str) -> String {
    risks
        .iter()
        .map(|item| risk(*item, name))
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub(crate) fn refusal(refusal: Refusal, name: &str) -> String {
    match refusal {
        Refusal::NotAllowed => {
            gettextrs::gettext("You can't change the permissions of this room.")
        }
        Refusal::Creator => gettextrs::gettext(
            "{name} is a room owner. An owner's power can't change.",
        )
        .replace("{name}", name),
        Refusal::OwnerListed => gettextrs::gettext(
            "This room's permissions list an owner, which the homeserver rejects. Only an owner can fix it.",
        ),
        Refusal::NotBelowYou => gettextrs::gettext(
            "{name}'s power level is the same as yours or higher.",
        )
        .replace("{name}", name),
        Refusal::AboveYou { own } => {
            gettextrs::gettext("You can't set a level above your own level, {own}.")
                .replace("{own}", &own.to_string())
        }
        Refusal::OutOfRange => gettextrs::gettext("The number is too large."),
        Refusal::TooLarge => gettextrs::gettext(
            "This room's permissions have reached the homeserver's size limit. Remove a person from the list first.",
        ),
        Refusal::LeavesNobody => gettextrs::gettext(
            "After this, nobody in this room can change permissions. Give someone else that permission first.",
        ),
        Refusal::CannotCheck => gettextrs::gettext(
            "Couldn't check who else can change permissions. Try again later.",
        ),
    }
}

pub(crate) fn failure(change: &Change, name: &str) -> String {
    match change {
        Change::Person { .. } => {
            gettextrs::gettext("Couldn't change {name}'s power level.").replace("{name}", name)
        }
        Change::People {
            user_ids,
            to: UserLevel::Mute,
        } => counted(
            &gettextrs::ngettext(
                "Couldn't mute {count} person.",
                "Couldn't mute {count} people.",
                number(user_ids),
            ),
            user_ids,
        ),
        Change::People { user_ids, .. } => counted(
            &gettextrs::ngettext(
                "Couldn't unmute {count} person.",
                "Couldn't unmute {count} people.",
                number(user_ids),
            ),
            user_ids,
        ),
        Change::Rules(_) => gettextrs::gettext("Couldn't change room permissions."),
    }
}

pub(crate) fn success(change: &Change, role: Role, name: &str) -> String {
    match change {
        Change::Rules(_) => gettextrs::gettext("Room permissions updated."),
        Change::People {
            user_ids,
            to: UserLevel::Mute,
        } => counted(
            &gettextrs::ngettext(
                "Muted {count} person.",
                "Muted {count} people.",
                number(user_ids),
            ),
            user_ids,
        ),
        Change::People { user_ids, .. } => counted(
            &gettextrs::ngettext(
                "{count} person can send messages again.",
                "{count} people can send messages again.",
                number(user_ids),
            ),
            user_ids,
        ),
        Change::Person {
            to: UserLevel::Mute,
            ..
        } => gettextrs::gettext("Muted {name}.").replace("{name}", name),
        Change::Person {
            to: UserLevel::Unmute,
            ..
        } => gettextrs::gettext("{name} can send messages again.").replace("{name}", name),
        Change::Person { .. } => gettextrs::gettext("Changed {name}'s power level to {role}.")
            .replace("{name}", name)
            .replace("{role}", &crate::domain::roles::label(role)),
    }
}

fn number(people: &[OwnedUserId]) -> u32 {
    u32::try_from(people.len()).unwrap_or(u32::MAX)
}

fn counted(words: &str, people: &[OwnedUserId]) -> String {
    words.replace("{count}", &people.len().to_string())
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::owned_user_id;

    use super::*;

    fn person(to: UserLevel) -> Change {
        Change::Person {
            user_id: owned_user_id!("@alice:example.org"),
            to,
        }
    }

    #[test]
    fn change_names_role_or_number() {
        let change = person(UserLevel::Exact(100));
        assert_eq!(
            success(&change, Role::Admin, "Ana"),
            "Changed Ana's power level to Admin."
        );
        assert_eq!(
            success(&change, Role::Member, "Ana"),
            "Changed Ana's power level to Member."
        );
        assert_eq!(
            success(&change, Role::Level(42), "Ana"),
            "Changed Ana's power level to 42."
        );
    }

    #[test]
    fn mute_unmute_words_say_capability() {
        assert_eq!(
            success(&person(UserLevel::Mute), Role::Muted, "Ana"),
            "Muted Ana."
        );
        assert_eq!(
            success(&person(UserLevel::Unmute), Role::Member, "Ana"),
            "Ana can send messages again."
        );
    }

    #[test]
    fn group_change_states_count() {
        let people = |to| Change::People {
            user_ids: vec![
                owned_user_id!("@alice:example.org"),
                owned_user_id!("@bob:example.org"),
            ],
            to,
        };
        let (mute, unmute) = (people(UserLevel::Mute), people(UserLevel::Unmute));
        assert_eq!(success(&mute, Role::Member, ""), "Muted 2 people.");
        assert_eq!(
            success(&unmute, Role::Member, ""),
            "2 people can send messages again."
        );
        assert_eq!(failure(&mute, ""), "Couldn't mute 2 people.");
        assert_eq!(failure(&unmute, ""), "Couldn't unmute 2 people.");
    }

    #[test]
    fn rule_change_speaks_of_room() {
        let change = Change::Rules(Vec::new());
        assert_eq!(question(&change, &[], "Ana"), "Change Room Permissions?");
        assert_eq!(failure(&change, "Ana"), "Couldn't change room permissions.");
    }

    #[test]
    fn demotion_asks_about_user() {
        let risks = [Risk::LowersYou { from: 100, to: 0 }, Risk::LosesControl];
        assert_eq!(
            question(&person(UserLevel::Exact(0)), &risks, "Me"),
            "Lower Your Power Level?"
        );
        let body = super::risks(&risks, "Me");
        assert!(body.starts_with("Your power level will drop from 100 to 0."));
        assert!(body.contains("\n\nAfter this, you can't change permissions."));
    }

    #[test]
    fn risks_and_refusals_have_words() {
        for item in [
            Risk::LowersYou { from: 1, to: 0 },
            Risk::LosesControl,
            Risk::MatchesYou,
            Risk::LosesRole,
            Risk::EveryoneModerates,
            Risk::DefaultIsSilent,
            Risk::WeakensBot,
        ] {
            assert!(!risk(item, "Ana").is_empty());
        }
        for item in [
            Refusal::NotAllowed,
            Refusal::Creator,
            Refusal::OwnerListed,
            Refusal::NotBelowYou,
            Refusal::AboveYou { own: 50 },
            Refusal::OutOfRange,
            Refusal::TooLarge,
            Refusal::LeavesNobody,
            Refusal::CannotCheck,
        ] {
            assert!(!refusal(item, "Ana").is_empty());
        }
        assert_eq!(
            refusal(Refusal::AboveYou { own: 50 }, "Ana"),
            "You can't set a level above your own level, 50."
        );
        assert!(risk(Risk::MatchesYou, "Ana").starts_with("Ana gets"));
    }
}
