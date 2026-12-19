//! Leaves a room, space or direct message after the user confirms.

use adw::prelude::*;

use matrix_sdk::ruma::events::room::join_rules::JoinRule;

use crate::models::RoomObject;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LeaveKind {
    Room,
    Space,
    Direct,
}

impl LeaveKind {
    pub(crate) fn of(room: &RoomObject) -> Self {
        if room.room().is_some_and(|room| room.is_space()) {
            Self::Space
        } else if room.is_direct() {
            Self::Direct
        } else {
            Self::Room
        }
    }

    pub(crate) fn menu_label(self) -> String {
        match self {
            Self::Room => gettextrs::gettext("Leave Room…"),
            Self::Space => gettextrs::gettext("Leave Space…"),
            Self::Direct => gettextrs::gettext("Leave Conversation…"),
        }
    }

    pub(crate) fn report_label(self) -> String {
        match self {
            Self::Room => gettextrs::gettext("Report Room…"),
            Self::Space => gettextrs::gettext("Report Space…"),
            Self::Direct => gettextrs::gettext("Report Conversation…"),
        }
    }

    pub(crate) fn settings_label(self) -> String {
        match self {
            Self::Room => gettextrs::gettext("_Room Settings"),
            Self::Space => gettextrs::gettext("_Space Settings"),
            Self::Direct => gettextrs::gettext("_Conversation Settings"),
        }
    }

    pub(crate) fn forget_label(self) -> String {
        match self {
            Self::Room => gettextrs::gettext("Forget Room…"),
            Self::Space => gettextrs::gettext("Forget Space…"),
            Self::Direct => gettextrs::gettext("Forget Conversation…"),
        }
    }

    pub(crate) fn mnemonic_label(self) -> String {
        match self {
            Self::Room => gettextrs::gettext("_Leave Room…"),
            Self::Space => gettextrs::gettext("_Leave Space…"),
            Self::Direct => gettextrs::gettext("_Leave Conversation…"),
        }
    }

    /// Heading with the full `name`. An empty name gives a heading without a name.
    pub(crate) fn question(self, name: &str) -> String {
        let name = name.trim();
        if name.is_empty() {
            return match self {
                Self::Room => gettextrs::gettext("Leave This Room?"),
                Self::Space => gettextrs::gettext("Leave This Space?"),
                Self::Direct => gettextrs::gettext("Leave This Conversation?"),
            };
        }
        let template = match self {
            Self::Room => gettextrs::gettext("Leave Room “{name}”?"),
            Self::Space => gettextrs::gettext("Leave Space “{name}”?"),
            Self::Direct => gettextrs::gettext("Leave Conversation with {name}?"),
        };
        template.replace("{name}", name)
    }

    pub(crate) fn consequence(self, rejoin: Rejoin) -> String {
        if self == Self::Space {
            return gettextrs::gettext(
                "You'll leave this space. Its rooms stay in your buddy list.",
            );
        }
        match rejoin {
            Rejoin::Open => gettextrs::gettext(
                "You'll stop getting its messages. You can join again at any time.",
            ),
            Rejoin::Ask => gettextrs::gettext(
                "You'll stop getting its messages. To join again, you'll need to ask, and a member must approve.",
            ),
            Rejoin::Space => gettextrs::gettext(
                "You'll stop getting its messages. You can join again from its space.",
            ),
            Rejoin::Invite => gettextrs::gettext(
                "You'll stop getting its messages. To join again, you'll need an invite.",
            ),
        }
    }
}

/// How the user can rejoin after leaving, based on the join rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rejoin {
    Open,
    Ask,
    Space,
    /// Invite only. It is also the fallback for an unknown rule.
    Invite,
}

impl Rejoin {
    fn from_rule(rule: Option<&JoinRule>) -> Self {
        match rule {
            Some(JoinRule::Public) => Self::Open,
            Some(JoinRule::Knock | JoinRule::KnockRestricted(_)) => Self::Ask,
            Some(JoinRule::Restricted(_)) => Self::Space,
            _ => Self::Invite,
        }
    }
}

pub(crate) struct ForgetPrompt {
    pub(crate) heading: String,
    pub(crate) body: String,
    pub(crate) verb: String,
}

/// `must_leave` is true when the user is still in the room. The homeserver only forgets a room you
/// have left and the room is left first.
pub(crate) fn forget_words(kind: LeaveKind, must_leave: bool) -> ForgetPrompt {
    let (heading, body) = match (kind, must_leave) {
        (LeaveKind::Room, true) => (
            gettextrs::gettext("Leave and Forget This Room?"),
            gettextrs::gettext(
                "You'll leave the room and remove it from your buddy list. Rejoin it anytime to see it again.",
            ),
        ),
        (LeaveKind::Space, true) => (
            gettextrs::gettext("Leave and Forget This Space?"),
            gettextrs::gettext(
                "You'll leave the space and remove it from your buddy list. Rejoin it anytime to see it again.",
            ),
        ),
        (LeaveKind::Direct, true) => (
            gettextrs::gettext("Leave and Forget This Conversation?"),
            gettextrs::gettext(
                "You'll leave the conversation and remove it from your buddy list. Start a new conversation to talk again.",
            ),
        ),
        (LeaveKind::Room, false) => (
            gettextrs::gettext("Forget This Room?"),
            gettextrs::gettext(
                "Removes this room from your buddy list. Rejoin it anytime to see it again.",
            ),
        ),
        (LeaveKind::Space, false) => (
            gettextrs::gettext("Forget This Space?"),
            gettextrs::gettext(
                "Removes this space from your buddy list. Rejoin it anytime to see it again.",
            ),
        ),
        (LeaveKind::Direct, false) => (
            gettextrs::gettext("Forget This Conversation?"),
            gettextrs::gettext(
                "Removes this conversation from your buddy list. Start a new conversation to talk again.",
            ),
        ),
    };
    let verb = if must_leave {
        gettextrs::gettext("Leave and Forget")
    } else {
        gettextrs::gettext("Forget")
    };
    ForgetPrompt {
        heading,
        body,
        verb,
    }
}

/// A failure shows near `parent`.
pub(crate) fn confirm(parent: &impl IsA<gtk::Widget>, room: &RoomObject) {
    confirm_then(parent, room, || ());
}

/// Like [`confirm`], and runs `left` once the homeserver accepts the leave. The room's tabs close
/// in every window. A space with joined rooms also offers to leave those (`super::leave_space`).
pub(crate) fn confirm_then(
    parent: &impl IsA<gtk::Widget>,
    room: &RoomObject,
    left: impl Fn() + 'static,
) {
    let Some(sdk_room) = room.room() else {
        return;
    };
    let left: std::rc::Rc<dyn Fn()> = std::rc::Rc::new(left);
    let kind = LeaveKind::of(room);
    let rejoin = Rejoin::from_rule(sdk_room.join_rule().as_ref());
    let question = kind.question(&room.display_name());
    let consequence = kind.consequence(rejoin);
    if kind == LeaveKind::Space {
        super::leave_space::confirm(parent, sdk_room, question, consequence, left);
        return;
    }
    let weak = parent.upcast_ref::<gtk::Widget>().downgrade();
    glib::spawn_future_local(async move {
        let checked = sdk_room.clone();
        let last = crate::support::runtime::spawn_tokio(async move {
            crate::matrix::last_admin(&checked).await
        })
        .await
        .unwrap_or(false);
        let Some(parent) = weak.upgrade() else {
            return;
        };
        let consequence = if last {
            format!(
                "{consequence} {}",
                gettextrs::gettext("Nobody else here can change its settings or invite people.")
            )
        } else {
            consequence
        };
        crate::support::widgets::confirm(
            &parent,
            &question,
            &consequence,
            &gettextrs::gettext("Leave"),
            move || leave_now(sdk_room, Vec::new(), weak, left),
        );
    });
}

/// Leaves `rooms`, then `room`, and closes the tabs of rooms left. A failure shows near `parent`.
pub(super) fn leave_now(
    room: matrix_sdk::Room,
    rooms: Vec<matrix_sdk::Room>,
    parent: glib::WeakRef<gtk::Widget>,
    left: std::rc::Rc<dyn Fn()>,
) {
    let room_id = room.room_id().to_string();
    let asked = rooms.len();
    glib::spawn_future_local(async move {
        let (went, result) = crate::support::runtime::spawn_tokio(async move {
            let went = crate::matrix::leave_rooms(rooms).await;
            (went, crate::matrix::leave_room(&room).await)
        })
        .await
        .unwrap_or_else(|panicked| (Vec::new(), Err(panicked.into())));
        // A tab for a room the user left can't send anything.
        for other in &went {
            crate::chat_window::close_room_tabs_everywhere(other.as_str());
        }
        if result.is_ok() {
            crate::chat_window::close_room_tabs_everywhere(&room_id);
            left();
        }
        let words = match &result {
            Err(error) => {
                tracing::warn!(%error, "failed to leave room");
                Some(gettextrs::gettext("Couldn't leave the room"))
            }
            Ok(()) if went.len() < asked => Some(gettextrs::gettext(
                "Couldn't leave some of the space's rooms",
            )),
            Ok(()) => None,
        };
        // The dialog closes either way and a failure needs a toast.
        if let (Some(words), Some(parent)) = (words, parent.upgrade()) {
            crate::support::widgets::toast_near(&parent, &words);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mnemonic_label_prefixes_underscore() {
        for kind in [LeaveKind::Room, LeaveKind::Space, LeaveKind::Direct] {
            assert_eq!(kind.mnemonic_label(), format!("_{}", kind.menu_label()));
        }
    }

    #[test]
    fn forget_confirm_names_leave() {
        let leave = forget_words(LeaveKind::Room, true);
        let forget = forget_words(LeaveKind::Room, false);
        assert!(leave.verb.contains("Leave"), "{}", leave.verb);
        assert!(!forget.verb.contains("Leave"), "{}", forget.verb);
        assert_ne!(leave.body, forget.body);
    }

    #[test]
    fn report_forget_name_conversation_kind() {
        for (kind, noun) in [
            (LeaveKind::Room, "Room"),
            (LeaveKind::Space, "Space"),
            (LeaveKind::Direct, "Conversation"),
        ] {
            assert_eq!(kind.report_label(), format!("Report {noun}…"));
            assert_eq!(kind.forget_label(), format!("Forget {noun}…"));
            assert_eq!(kind.settings_label(), format!("_{noun} Settings"));
            for must_leave in [true, false] {
                let words = forget_words(kind, must_leave);
                assert!(words.heading.contains(noun), "{kind:?}: {}", words.heading);
                assert!(
                    words.body.contains(&noun.to_lowercase()),
                    "{kind:?}: {}",
                    words.body
                );
            }
        }
    }
    use matrix_sdk::ruma::events::room::join_rules::Restricted;

    #[test]
    fn question_names_room_in_full() {
        let name = "Breve Developers and Testers";
        for kind in [LeaveKind::Room, LeaveKind::Space, LeaveKind::Direct] {
            let question = kind.question(name);
            assert!(question.contains(name), "{kind:?}: {question}");
            assert!(question.ends_with('?'), "{kind:?}: {question}");
        }
    }

    #[test]
    fn blank_name_gives_nameless_question() {
        for kind in [LeaveKind::Room, LeaveKind::Space, LeaveKind::Direct] {
            let question = kind.question("  ");
            assert!(!question.contains('“'), "{kind:?}: {question}");
            assert!(!question.contains("{name}"), "{kind:?}: {question}");
            assert!(question.starts_with("Leave This"), "{kind:?}: {question}");
        }
    }

    #[test]
    fn name_with_braces_is_kept() {
        assert!(LeaveKind::Room.question("{x}").contains("“{x}”"));
    }

    #[test]
    fn rejoin_follows_join_rule() {
        assert_eq!(Rejoin::from_rule(Some(&JoinRule::Public)), Rejoin::Open);
        assert_eq!(Rejoin::from_rule(Some(&JoinRule::Knock)), Rejoin::Ask);
        assert_eq!(
            Rejoin::from_rule(Some(&JoinRule::Restricted(Restricted::new(Vec::new())))),
            Rejoin::Space
        );
        assert_eq!(Rejoin::from_rule(Some(&JoinRule::Invite)), Rejoin::Invite);
        assert_eq!(
            Rejoin::from_rule(None),
            Rejoin::Invite,
            "unknown rule needs invite"
        );
    }

    #[test]
    fn only_invite_rooms_mention_invite() {
        let invite = LeaveKind::Room.consequence(Rejoin::Invite);
        assert!(invite.contains("invite"));
        for rejoin in [Rejoin::Open, Rejoin::Ask, Rejoin::Space] {
            let text = LeaveKind::Room.consequence(rejoin);
            assert!(!text.contains("invite"), "{rejoin:?}: {text}");
        }
        assert_ne!(
            LeaveKind::Space.consequence(Rejoin::Invite),
            invite,
            "space has own text"
        );
    }
}
