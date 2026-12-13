//! Text for the coach marks: one card per [`CoachStep`].

use crate::onboarding::eligibility::CoachStep;

pub(crate) struct CoachCopy {
    pub(crate) step: CoachStep,
    pub(crate) title: String,
    pub(crate) body: String,
}

pub(crate) fn coach_copy() -> Vec<CoachCopy> {
    let mut copy = list_copy();
    copy.extend(window_copy());
    copy
}

fn entry(step: CoachStep, title: String, body: String) -> CoachCopy {
    CoachCopy { step, title, body }
}

fn list_copy() -> Vec<CoachCopy> {
    vec![
        entry(
            CoachStep::BuddyList,
            gettextrs::gettext("Your conversations"),
            gettextrs::gettext(
                "Each row is a direct message or a room. Bold names and badges show unread \
                 messages. Select a row to open it.",
            ),
        ),
        entry(
            CoachStep::NewConversation,
            gettextrs::gettext("Start a conversation"),
            gettextrs::gettext("Start a direct message, or create or join a room."),
        ),
        entry(
            CoachStep::SearchField,
            gettextrs::gettext("Find a conversation"),
            gettextrs::gettext("Type a name to filter the list."),
        ),
        entry(
            CoachStep::IdentityHeader,
            gettextrs::gettext("Your name and picture"),
            gettextrs::gettext(
                "Other people see your display name and picture. Select either one to change it.",
            ),
        ),
        entry(
            CoachStep::RecoveryKey,
            gettextrs::gettext("Keep your encrypted messages"),
            gettextrs::gettext(
                "A recovery key unlocks your encrypted messages on new devices. Create one here \
                 or enter an existing key.",
            ),
        ),
        entry(
            CoachStep::IconStrip,
            gettextrs::gettext("The icon strip"),
            gettextrs::gettext(
                "Filter by Home, all chats, people, favorites, or unread. Select a space below to \
                 show only its rooms.",
            ),
        ),
        entry(
            CoachStep::SortOrder,
            gettextrs::gettext("Sort the list"),
            gettextrs::gettext("Sort by recent activity or by name."),
        ),
        entry(
            CoachStep::Presence,
            gettextrs::gettext("Available, Away, or Hidden"),
            gettextrs::gettext(
                "Set your presence to Available, Away, or Hidden. You can also set a status \
                 message under your name.",
            ),
        ),
    ]
}

fn window_copy() -> Vec<CoachCopy> {
    vec![
        entry(
            CoachStep::HomeSpaces,
            gettextrs::gettext("Your spaces"),
            gettextrs::gettext(
                "Spaces group related rooms together. Select a space chip to filter unread \
                 messages to that space.",
            ),
        ),
        entry(
            CoachStep::HomeWaiting,
            gettextrs::gettext("Unread summary"),
            gettextrs::gettext(
                "Shows how many conversations have unread activity. Use Open Next Unread to jump \
                 to the top item, or reorder the list with the menu.",
            ),
        ),
        entry(
            CoachStep::HomePeople,
            gettextrs::gettext("Your people"),
            gettextrs::gettext(
                "Direct messages with unread activity, showing status and active calls. Rooms \
                 appear below.",
            ),
        ),
        entry(
            CoachStep::RoomSearch,
            gettextrs::gettext("Search"),
            gettextrs::gettext("Search messages in this conversation."),
        ),
        entry(
            CoachStep::PanelsButton,
            gettextrs::gettext("Side Panel"),
            gettextrs::gettext("View this room's members, threads, and pinned messages."),
        ),
        entry(
            CoachStep::RoomMenu,
            gettextrs::gettext("Room Menu"),
            gettextrs::gettext(
                "Access Search and History, Files and Widgets, Invite People, and Room Settings.",
            ),
        ),
        entry(
            CoachStep::Composer,
            gettextrs::gettext("Write a message"),
            gettextrs::gettext(
                "Press Enter to send. Type @ to mention someone or / for slash commands.",
            ),
        ),
        entry(
            CoachStep::ExpressionButton,
            gettextrs::gettext("Emoji, GIFs, and stickers"),
            gettextrs::gettext("Insert emoji, GIFs, stickers, or web search results."),
        ),
        entry(
            CoachStep::MainMenu,
            gettextrs::gettext("Settings and help"),
            gettextrs::gettext(
                "Open your account, Settings, or Help. Help includes the full manual and lets you \
                 replay any tour or walkthrough.",
            ),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::onboarding::eligibility::ALL_STEPS;

    #[test]
    fn every_step_has_one_entry() {
        let copy = coach_copy();
        assert_eq!(copy.len(), ALL_STEPS.len());
        for step in ALL_STEPS {
            let matches = copy.iter().filter(|entry| entry.step == step).count();
            assert_eq!(matches, 1, "{step:?} has {matches} entries");
            let entry = copy.iter().find(|entry| entry.step == step).unwrap();
            assert!(!entry.title.trim().is_empty(), "{step:?} has no title");
            assert!(!entry.body.trim().is_empty(), "{step:?} has no body");
        }
    }

    // A new user doesn't know the shortcuts yet and a shortcut on a one-control card is noise.
    #[test]
    fn no_coach_mark_names_shortcut() {
        for entry in coach_copy() {
            assert!(!entry.body.contains("Ctrl"), "{:?}", entry.step);
        }
    }
}
