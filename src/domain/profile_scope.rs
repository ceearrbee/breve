//! Text shown before a name or avatar change applies, and the receipt after the write. `/nick`
//! changes your name in every room, `/myroomnick` in one room, the room avatar for everyone.

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ProfileChange {
    AccountName(String),
    AccountNameClear,
    AccountAvatar,
    RoomName {
        room: String,
        name: String,
    },
    /// Restores the account name in that room.
    RoomNameClear {
        room: String,
    },
    RoomMemberAvatar {
        room: String,
    },
    /// Restores the account avatar in that room.
    RoomMemberAvatarClear {
        room: String,
    },
    /// The room's own avatar, which everyone in the room sees.
    RoomAvatar {
        room: String,
    },
    RoomAvatarClear {
        room: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Confirmation {
    pub heading: String,
    pub body: String,
    pub confirm: String,
}

/// The body states the reach in plain words, without technical terms.
pub(crate) fn confirmation(change: &ProfileChange) -> Confirmation {
    use gettextrs::gettext;

    let (heading, body, confirm) = match change {
        ProfileChange::AccountName(name) => (
            gettext("Change Your Name Everywhere?"),
            gettext("Your name becomes \"{name}\" in every room, on every device.")
                .replace("{name}", name),
            gettext("Change Name"),
        ),
        ProfileChange::AccountNameClear => (
            gettext("Remove Your Name Everywhere?"),
            gettext("Your account ID appears instead of a name in every room, on every device."),
            gettext("Remove Name"),
        ),
        ProfileChange::AccountAvatar => (
            gettext("Change Your Picture Everywhere?"),
            gettext("Your picture changes in every room, on every device."),
            gettext("Change Picture"),
        ),
        ProfileChange::RoomName { room, name } => (
            gettext("Change Your Name in This Room?"),
            gettext(
                "Your name becomes \"{name}\" only in {room}. Your account profile does not \
                 change.",
            )
            .replace("{name}", name)
            .replace("{room}", room),
            gettext("Change Name"),
        ),
        ProfileChange::RoomNameClear { room } => (
            gettext("Remove Your Name in This Room?"),
            gettext("{room} shows your account name again. Your account profile does not change.")
                .replace("{room}", room),
            gettext("Remove Name"),
        ),
        ProfileChange::RoomMemberAvatar { room } => (
            gettext("Change Your Picture in This Room?"),
            gettext("Your picture changes only in {room}. Your account profile does not change.")
                .replace("{room}", room),
            gettext("Change Picture"),
        ),
        ProfileChange::RoomMemberAvatarClear { room } => (
            gettext("Remove Your Picture in This Room?"),
            gettext(
                "{room} shows your account picture again. Your account profile does not change.",
            )
            .replace("{room}", room),
            gettext("Remove Picture"),
        ),
        ProfileChange::RoomAvatar { room } => (
            gettext("Change Room Picture?"),
            gettext(
                "This changes the picture for {room} itself, not a picture of you. Everyone in the \
                 room sees the new one.",
            )
            .replace("{room}", room),
            gettext("Change Picture"),
        ),
        ProfileChange::RoomAvatarClear { room } => (
            gettext("Remove Room Picture?"),
            gettext(
                "This removes the picture for {room} itself, not a picture of you. Everyone in the \
                 room sees its initials instead.",
            )
            .replace("{room}", room),
            gettext("Remove Picture"),
        ),
    };
    Confirmation {
        heading,
        body,
        confirm,
    }
}

/// Names the same reach as [`confirmation`] in a few words.
pub(crate) fn receipt(change: &ProfileChange) -> String {
    use gettextrs::gettext;

    match change {
        ProfileChange::AccountName(_) => gettext("Your name changed in every room"),
        ProfileChange::AccountNameClear => gettext("Your name was removed in every room"),
        ProfileChange::AccountAvatar => gettext("Your picture changed in every room"),
        ProfileChange::RoomName { room, .. } => {
            gettext("Your name changed in {room}").replace("{room}", room)
        }
        ProfileChange::RoomNameClear { room } => {
            gettext("Your name in {room} was removed").replace("{room}", room)
        }
        ProfileChange::RoomMemberAvatar { room } => {
            gettext("Your picture changed in {room}").replace("{room}", room)
        }
        ProfileChange::RoomMemberAvatarClear { room } => {
            gettext("Your picture in {room} was removed").replace("{room}", room)
        }
        ProfileChange::RoomAvatar { room } => {
            gettext("{room}'s picture changed").replace("{room}", room)
        }
        ProfileChange::RoomAvatarClear { room } => {
            gettext("{room}'s picture was removed").replace("{room}", room)
        }
    }
}

/// Text of the choice for rooms with their own avatar. Keep it, or change it along with
/// the account avatar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KeepChoice {
    pub heading: String,
    pub body: String,
    pub change_all: String,
    pub keep: String,
}

pub(crate) fn keep_choice(rooms: &[String]) -> KeepChoice {
    use crate::support::i18n::ngettext;

    KeepChoice {
        heading: gettextrs::gettext("Change Your Picture Everywhere?"),
        body: ngettext(
            "You set a different picture in {n} room: {rooms}. Keep that picture, or change \
             it too?",
            "You set a different picture in {n} rooms: {rooms}. Keep those pictures, or \
             change them too?",
            rooms.len(),
        )
        .replace("{rooms}", &room_list(rooms)),
        change_all: gettextrs::gettext("Change All"),
        keep: gettextrs::gettext("Keep Room Pictures"),
    }
}

pub(crate) fn kept_receipt(count: usize) -> String {
    crate::support::i18n::ngettext(
        "Your picture changed. {n} room keeps its own picture.",
        "Your picture changed. {n} rooms keep their own picture.",
        count,
    )
}

pub(crate) fn not_kept(rooms: &[String]) -> String {
    gettextrs::gettext("Couldn't keep your picture in {rooms}.")
        .replace("{rooms}", &room_list(rooms))
}

fn room_list(rooms: &[String]) -> String {
    const SHOWN: usize = 3;
    match rooms {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] if rooms.len() <= SHOWN => gettextrs::gettext("{list} and {last}")
            .replace("{list}", &first.join(", "))
            .replace("{last}", last),
        _ => crate::support::i18n::ngettext(
            "{list} and {n} more",
            "{list} and {n} more",
            rooms.len() - SHOWN,
        )
        .replace("{list}", &rooms[..SHOWN].join(", ")),
    }
}

/// The reason is in plain words, and the homeserver's raw text goes to the log only.
pub(crate) fn failure(error: &str) -> String {
    tracing::warn!(%error, "profile change failed");
    gettextrs::gettext("Couldn't apply the change. {reason}")
        .replace("{reason}", &crate::domain::error_text::reason(error))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: &str = "Kitchen Table";

    fn names(count: usize) -> Vec<String> {
        (1..=count).map(|n| format!("Room {n}")).collect()
    }

    #[test]
    fn room_list_names_three_counts() {
        assert_eq!(room_list(&[]), "");
        assert_eq!(room_list(&names(1)), "Room 1");
        assert_eq!(room_list(&names(2)), "Room 1 and Room 2");
        assert_eq!(room_list(&names(3)), "Room 1, Room 2 and Room 3");
        assert_eq!(room_list(&names(4)), "Room 1, Room 2, Room 3 and 1 more");
        assert_eq!(room_list(&names(9)), "Room 1, Room 2, Room 3 and 6 more");
    }

    #[test]
    fn keep_choice_names_rooms_count() {
        let one = keep_choice(&names(1));
        assert!(one.body.contains("1 room: Room 1."), "{}", one.body);
        assert!(one.body.contains("that picture"), "{}", one.body);
        let two = keep_choice(&names(2));
        assert!(
            two.body.contains("2 rooms: Room 1 and Room 2."),
            "{}",
            two.body
        );
        assert!(!two.body.contains('{'), "{}", two.body);
        assert_ne!(two.keep, two.change_all);
    }

    #[test]
    fn kept_change_receipt_counts_rooms() {
        assert_eq!(
            kept_receipt(1),
            "Your picture changed. 1 room keeps its own picture."
        );
        assert_eq!(
            kept_receipt(3),
            "Your picture changed. 3 rooms keep their own picture."
        );
        assert_eq!(not_kept(&names(1)), "Couldn't keep your picture in Room 1.");
    }

    fn all() -> Vec<ProfileChange> {
        vec![
            ProfileChange::AccountName("Sam".to_owned()),
            ProfileChange::AccountNameClear,
            ProfileChange::AccountAvatar,
            ProfileChange::RoomName {
                room: ROOM.to_owned(),
                name: "Sam".to_owned(),
            },
            ProfileChange::RoomNameClear {
                room: ROOM.to_owned(),
            },
            ProfileChange::RoomMemberAvatar {
                room: ROOM.to_owned(),
            },
            ProfileChange::RoomMemberAvatarClear {
                room: ROOM.to_owned(),
            },
            ProfileChange::RoomAvatar {
                room: ROOM.to_owned(),
            },
            ProfileChange::RoomAvatarClear {
                room: ROOM.to_owned(),
            },
        ]
    }

    fn is_room_scope(change: &ProfileChange) -> bool {
        !matches!(
            change,
            ProfileChange::AccountName(_)
                | ProfileChange::AccountNameClear
                | ProfileChange::AccountAvatar
        )
    }

    #[test]
    fn every_case_states_its_reach() {
        for change in all() {
            let confirmation = confirmation(&change);
            assert!(!confirmation.heading.is_empty(), "{change:?}");
            assert!(!confirmation.confirm.is_empty(), "{change:?}");
            assert!(
                !confirmation.body.contains('{'),
                "{change:?} left a placeholder"
            );
            if is_room_scope(&change) {
                assert!(confirmation.body.contains(ROOM), "{change:?}");
            } else {
                assert!(!confirmation.body.contains(ROOM), "{change:?}");
                assert!(confirmation.body.contains("every"), "{change:?}");
            }
        }
    }

    #[test]
    fn room_scope_leaves_account_alone() {
        for change in all() {
            let body = confirmation(&change).body;
            let says_safe = body.contains("account profile does not change");
            match change {
                ProfileChange::RoomName { .. }
                | ProfileChange::RoomNameClear { .. }
                | ProfileChange::RoomMemberAvatar { .. }
                | ProfileChange::RoomMemberAvatarClear { .. } => {
                    assert!(says_safe, "{change:?}");
                }
                _ => assert!(!says_safe, "{change:?}"),
            }
        }
    }

    #[test]
    fn room_picture_names_viewers() {
        let body = confirmation(&ProfileChange::RoomAvatar {
            room: ROOM.to_owned(),
        })
        .body;
        assert!(body.contains("not a picture of you"));
        assert!(body.contains("Everyone in the room"));
    }

    #[test]
    fn no_two_cases_share_heading() {
        let mut headings: Vec<String> = all()
            .iter()
            .map(|change| confirmation(change).heading)
            .collect();
        let count = headings.len();
        headings.sort();
        headings.dedup();
        assert_eq!(headings.len(), count);
    }

    #[test]
    fn receipt_agrees_with_confirmation() {
        for change in all() {
            let receipt = receipt(&change);
            assert!(!receipt.contains('{'), "{change:?}");
            if is_room_scope(&change) {
                assert!(receipt.contains(ROOM), "{change:?}");
            } else {
                assert!(receipt.contains("every room"), "{change:?}");
            }
        }
    }

    #[test]
    fn failure_carries_reason() {
        let words = failure("[403 / M_FORBIDDEN] not allowed");
        assert!(words.contains("permission"));
        assert!(!words.contains("M_FORBIDDEN"));
    }
}
