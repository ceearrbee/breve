//! First steps: a short list of first things to do, checked off as the user does them. Uses only
//! `std`. The caller records a step with [`mark`] and passes facts it can read in [`Facts`].

use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Item {
    Message,
    Recovery,
    Verify,
    Conversation,
    Layout,
    SetAvatar,
}

pub(crate) const ALL_ITEMS: [Item; 6] = [
    Item::Message,
    Item::Recovery,
    Item::Verify,
    Item::Conversation,
    Item::Layout,
    Item::SetAvatar,
];

impl Item {
    /// Key in the `onboarding-checklist` set. It is persisted, so changing one reopens a finished
    /// step.
    pub(crate) const fn as_key(self) -> &'static str {
        match self {
            Self::Message => "step-message",
            Self::Recovery => "step-recovery",
            Self::Verify => "step-verify",
            Self::Conversation => "step-conversation",
            Self::Layout => "step-layout",
            Self::SetAvatar => "step-picture",
        }
    }

    /// The action that performs this step, or `None` if the step has no single starting point.
    pub(crate) const fn action(self) -> Option<&'static str> {
        match self {
            Self::Message => None,
            Self::Recovery | Self::Verify => Some("app.security"),
            Self::Conversation => Some("app.new-dm"),
            Self::Layout => Some("app.choose-layout"),
            Self::SetAvatar => Some("app.account"),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Facts {
    pub(crate) layout_chosen: bool,
    /// Whether the account has an avatar. `None` before the profile loads or if loading failed.
    pub(crate) account_has_avatar: Option<bool>,
}

impl Default for Facts {
    fn default() -> Self {
        Self {
            layout_chosen: false,
            account_has_avatar: Some(false),
        }
    }
}

/// The card's steps for `facts`, in order, without steps of unknown state or that don't apply.
pub(crate) fn steps(facts: Facts) -> Vec<Item> {
    ALL_ITEMS
        .iter()
        .copied()
        .filter(|item| !(*item == Item::SetAvatar && facts.account_has_avatar.is_none()))
        .collect()
}

pub(crate) fn is_done(item: Item, done: &BTreeSet<String>, facts: Facts) -> bool {
    done.contains(item.as_key())
        || (item == Item::Layout && facts.layout_chosen)
        || (item == Item::SetAvatar && facts.account_has_avatar == Some(true))
}

pub(crate) fn items_left(done: &BTreeSet<String>, facts: Facts) -> Vec<Item> {
    steps(facts)
        .into_iter()
        .filter(|item| !is_done(*item, done, facts))
        .collect()
}

/// The card waits for every other teaching surface and a new user never sees two lessons at once.
pub(crate) fn should_show(open: bool, left: &[Item], surface_running: bool) -> bool {
    open && !left.is_empty() && !surface_running
}

/// A new account often starts with one room that the homeserver created and one doesn't count.
pub(crate) const fn has_more_than_one(rooms: u32) -> bool {
    rooms > 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::onboarding::state::decode_seen;

    fn set(values: &[&str]) -> BTreeSet<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn nothing_done_leaves_every_step() {
        assert_eq!(
            items_left(&BTreeSet::new(), Facts::default()),
            ALL_ITEMS.to_vec()
        );
    }

    #[test]
    fn recorded_step_is_ticked() {
        let done = set(&["step-message", "step-verify"]);
        assert_eq!(
            items_left(&done, Facts::default()),
            vec![
                Item::Recovery,
                Item::Conversation,
                Item::Layout,
                Item::SetAvatar
            ]
        );
    }

    #[test]
    fn unknown_image_not_counted() {
        let unknown = Facts {
            account_has_avatar: None,
            ..Facts::default()
        };
        assert!(!steps(unknown).contains(&Item::SetAvatar));
        assert!(!items_left(&BTreeSet::new(), unknown).contains(&Item::SetAvatar));
        assert_eq!(steps(Facts::default()), ALL_ITEMS.to_vec());
    }

    #[test]
    fn chosen_layout_ticks_itself() {
        let facts = Facts {
            layout_chosen: true,
            ..Facts::default()
        };
        assert!(!items_left(&BTreeSet::new(), facts).contains(&Item::Layout));
    }

    #[test]
    fn picture_ticks_itself() {
        let facts = Facts {
            account_has_avatar: Some(true),
            ..Facts::default()
        };
        assert!(!items_left(&BTreeSet::new(), facts).contains(&Item::SetAvatar));
        assert!(items_left(&BTreeSet::new(), Facts::default()).contains(&Item::SetAvatar));
        assert_eq!(Item::SetAvatar.action(), Some("app.account"));
        assert_eq!(Item::SetAvatar.as_key(), "step-picture");
    }

    #[test]
    fn unknown_blank_keys_tick_nothing() {
        let done = decode_seen(&["step-from-the-future".to_owned(), "  ".to_owned()]);
        assert_eq!(done.len(), 1);
        assert_eq!(items_left(&done, Facts::default()).len(), ALL_ITEMS.len());
    }

    #[test]
    fn card_waits_for_other_surfaces() {
        assert!(should_show(true, &[Item::Message], false));
        assert!(!should_show(true, &[Item::Message], true));
    }

    #[test]
    fn closed_or_finished_checklist_hidden() {
        assert!(!should_show(false, &[Item::Message], false));
        assert!(!should_show(true, &[], false));
    }

    #[test]
    fn second_mark_reports_no_change() {
        let once = crate::onboarding::state::mark(&BTreeSet::new(), Item::Message.as_key())
            .expect("a change");
        assert!(once.contains("step-message"));
        assert!(crate::onboarding::state::mark(&once, Item::Message.as_key()).is_none());
    }

    #[test]
    fn step_keys_unique_stable() {
        let keys: BTreeSet<&str> = ALL_ITEMS.iter().map(|item| item.as_key()).collect();
        assert_eq!(keys.len(), ALL_ITEMS.len());
        assert_eq!(Item::Recovery.as_key(), "step-recovery");
    }

    #[test]
    fn each_action_is_app_action() {
        for item in ALL_ITEMS {
            if let Some(action) = item.action() {
                assert!(action.starts_with("app."), "{item:?}");
            }
        }
        assert!(Item::Message.action().is_none());
    }

    #[test]
    fn one_room_not_second_conversation() {
        assert!(!has_more_than_one(0));
        assert!(!has_more_than_one(1));
        assert!(has_more_than_one(2));
    }
}
