//! Per-room room-event choices (Default, Show or Hide per class, stored on this device like
//! `room_look.rs`) and the separate open state that shows every room event in full.

use super::*;
use crate::models::RoomEventChoices;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum RoomEventChoice {
    #[default]
    Default,
    Show,
    Hide,
}

stored_choice!(RoomEventChoice { Default => "default", Show => "show", Hide => "hide" });

impl RoomEventChoice {
    pub(crate) const fn is_displayed(self, app: bool) -> bool {
        match self {
            Self::Default => app,
            Self::Show => true,
            Self::Hide => false,
        }
    }

    /// A room that follows Settings has no entry.
    pub(super) const fn entry(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::Show => Some("show"),
            Self::Hide => Some("hide"),
        }
    }

    // A missing entry and an unknown string follow Settings.
    fn from_entry(entry: Option<&str>) -> Self {
        entry.and_then(Self::parse).unwrap_or_default()
    }
}

/// In the order of [`RoomEventChoices::CLASSES`].
pub(super) const ROOM_KEYS: [&str; 6] = [
    ROOM_SHOW_JOINS,
    ROOM_SHOW_LEAVES,
    ROOM_SHOW_INVITES,
    ROOM_SHOW_BANS,
    ROOM_SHOW_PROFILE_CHANGES,
    ROOM_SHOW_OTHER_ROOM_EVENTS,
];

/// Keys that change what a room's Reading page shows: the open state and each class's choice.
pub(crate) const ROOM_EVENT_KEYS: &[&str] = &[
    SHOW_TECHNICAL_EVENTS.name,
    ROOM_TECH,
    ROOM_SHOW_JOINS,
    ROOM_SHOW_LEAVES,
    ROOM_SHOW_INVITES,
    ROOM_SHOW_BANS,
    ROOM_SHOW_PROFILE_CHANGES,
    ROOM_SHOW_OTHER_ROOM_EVENTS,
];

// Settings' choice for each class, in the same order.
const APP_KEYS: [Key<bool>; 6] = [
    SHOW_JOINS,
    SHOW_LEAVES,
    SHOW_INVITES,
    SHOW_BANS,
    SHOW_PROFILE_CHANGES,
    SHOW_OTHER_ROOM_EVENTS,
];

// Index of `class` in the six-entry tables. A message has none.
fn class_index(class: u8) -> Option<usize> {
    RoomEventChoices::CLASSES
        .iter()
        .position(|known| *known == class)
}

fn resolved(room: [RoomEventChoice; 6], app: RoomEventChoices) -> RoomEventChoices {
    let app = app.to_array();
    RoomEventChoices::from_array(std::array::from_fn(|at| room[at].is_displayed(app[at])))
}

// The room's open state, else the default `app_open`. Class choices don't affect it.
fn is_open(room_open: Option<bool>, app_open: bool) -> bool {
    room_open.unwrap_or(app_open)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RoomEventView {
    pub(crate) open: bool,
    /// Classes that show while the room isn't open, from the room's choice, else Settings' choice.
    pub(crate) choices: RoomEventChoices,
}

fn app_choices() -> RoomEventChoices {
    RoomEventChoices::from_array(APP_KEYS.map(Key::<bool>::get))
}

/// The timeline reads it when it opens, and again whenever a key in `FILTER_KEYS` changes.
pub(crate) fn room_event_view(room_id: &str) -> RoomEventView {
    let (room, room_open) =
        SETTINGS.with(|s| (s.room_event_choices_of(room_id), s.room_open(room_id)));
    RoomEventView {
        open: is_open(room_open, SHOW_TECHNICAL_EVENTS.get()),
        choices: resolved(room, app_choices()),
    }
}

/// A class that isn't a room event follows Settings.
pub(crate) fn room_event_choice(room_id: &str, class: u8) -> RoomEventChoice {
    let Some(at) = class_index(class) else {
        return RoomEventChoice::Default;
    };
    SETTINGS
        .with(|s| RoomEventChoice::from_entry(s.room_dict_entry(ROOM_KEYS[at], room_id).as_deref()))
}

pub(crate) fn set_room_event_choice(room_id: &str, class: u8, choice: RoomEventChoice) {
    if let Some(at) = class_index(class) {
        SETTINGS.with(|s| s.set_room_dict_entry(ROOM_KEYS[at], room_id, choice.entry()));
    }
}

/// Only the room's open state changes. Each class's choice stays as the user set it.
pub(crate) fn set_room_events_open(room_id: &str, open: bool) {
    SETTINGS.with(|s| s.set_room_open(room_id, Some(open)));
}

impl Settings {
    pub(super) fn room_event_choices_of(&self, room_id: &str) -> [RoomEventChoice; 6] {
        ROOM_KEYS
            .map(|key| RoomEventChoice::from_entry(self.room_dict_entry(key, room_id).as_deref()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::RoomEventChoices as Choices;

    const ALL_CHOICES: [RoomEventChoice; 3] = [
        RoomEventChoice::Default,
        RoomEventChoice::Show,
        RoomEventChoice::Hide,
    ];

    fn each(choice: RoomEventChoice) -> [RoomEventChoice; 6] {
        [choice; 6]
    }

    #[test]
    fn room_choice_wins_else_settings() {
        for app in [false, true] {
            assert_eq!(
                RoomEventChoice::Default.is_displayed(app),
                app,
                "default, {app}"
            );
            assert!(RoomEventChoice::Show.is_displayed(app), "show, {app}");
            assert!(!RoomEventChoice::Hide.is_displayed(app), "hide, {app}");
        }
    }

    #[test]
    fn class_resolves_against_own_default() {
        let app = Choices {
            joins: true,
            leaves: true,
            ..Choices::default()
        };
        let mut room = each(RoomEventChoice::Default);
        assert_eq!(resolved(room, app), app, "all default follows Settings");

        room[0] = RoomEventChoice::Hide;
        room[3] = RoomEventChoice::Show;
        let answer = resolved(room, app);
        assert!(!answer.joins, "room hides joins");
        assert!(answer.leaves, "departures at default");
        assert!(answer.bans, "room shows bans");
        assert!(!answer.invites && !answer.profiles && !answer.others);

        assert_eq!(
            resolved(each(RoomEventChoice::Show), Choices::default()).to_array(),
            [true; 6]
        );
        assert_eq!(
            resolved(each(RoomEventChoice::Hide), app).to_array(),
            [false; 6]
        );
    }

    #[test]
    fn open_state_separate_from_choices() {
        for app_open in [false, true] {
            assert!(is_open(Some(true), app_open), "open, {app_open}");
            assert!(!is_open(Some(false), app_open), "closed, {app_open}");
            assert_eq!(is_open(None, app_open), app_open, "follows Settings");
        }
    }

    #[test]
    fn open_shows_all_closed_choices() {
        use crate::models::{row_visible, ItemKind};
        let app = Choices {
            joins: true,
            ..Choices::default()
        };
        let mut room = each(RoomEventChoice::Default);
        room[0] = RoomEventChoice::Hide;
        room[3] = RoomEventChoice::Show;
        let choices = resolved(room, app);
        let tech = ItemKind::Technical;
        for class in Choices::CLASSES {
            assert!(row_visible(
                tech,
                class,
                is_open(Some(true), false),
                choices
            ));
        }
        let closed = is_open(Some(false), true);
        assert!(
            !row_visible(tech, Choices::CLASSES[0], closed, choices),
            "the room hides joins"
        );
        assert!(
            row_visible(tech, Choices::CLASSES[3], closed, choices),
            "the room shows bans"
        );
        assert!(
            !row_visible(tech, Choices::CLASSES[1], closed, choices),
            "Settings hides departures"
        );
    }

    #[test]
    fn choice_round_trips_entry() {
        for choice in ALL_CHOICES {
            assert_eq!(RoomEventChoice::from_entry(choice.entry()), choice);
        }
        assert_eq!(RoomEventChoice::Default.entry(), None);
        assert_eq!(
            RoomEventChoice::from_entry(Some("maybe")),
            RoomEventChoice::Default
        );
        assert_eq!(
            RoomEventChoice::from_entry(Some("")),
            RoomEventChoice::Default
        );
        assert_eq!(
            RoomEventChoice::from_entry(Some("Show")),
            RoomEventChoice::Default
        );
    }

    #[test]
    fn choice_rows_default_show_hide() {
        assert_eq!(RoomEventChoice::at(0), Some(RoomEventChoice::Default));
        assert_eq!(RoomEventChoice::at(1), Some(RoomEventChoice::Show));
        assert_eq!(RoomEventChoice::at(2), Some(RoomEventChoice::Hide));
        assert_eq!(RoomEventChoice::at(3), None);
        assert_eq!(RoomEventChoice::Hide.index(), 2);
    }

    #[test]
    fn default_removes_room_entry() {
        let mut entries = std::collections::BTreeMap::new();
        for _ in 0..3 {
            super::super::backend::with_entry(
                &mut entries,
                "!a:example.org",
                RoomEventChoice::Show.entry(),
            );
        }
        assert_eq!(entries.len(), 1, "repeat write");
        super::super::backend::with_entry(
            &mut entries,
            "!b:example.org",
            RoomEventChoice::Hide.entry(),
        );
        assert_eq!(entries.len(), 2);
        for room in ["!a:example.org", "!b:example.org", "!never:example.org"] {
            super::super::backend::with_entry(&mut entries, room, RoomEventChoice::Default.entry());
        }
        assert!(entries.is_empty(), "Default clears each entry");
    }

    #[test]
    fn classes_have_own_dictionary() {
        let mut keys = ROOM_KEYS.to_vec();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), 6);
        assert_eq!(APP_KEYS[0].name, "show-joins");
        assert_eq!(ROOM_KEYS[0], "room-show-joins");
        assert_eq!(APP_KEYS[5].name, "show-other-room-events");
        assert_eq!(ROOM_KEYS[5], "room-show-other-room-events");
        let schema = include_str!("../../data/io.github.ceearrbee.Breve.gschema.xml");
        for key in ROOM_KEYS {
            let tag = format!("<key name=\"{key}\" type=\"a{{ss}}\">");
            assert!(schema.contains(&tag), "{key} is a dictionary of the schema");
        }
        assert_eq!(class_index(Choices::CLASSES[3]), Some(3));
        assert_eq!(class_index(0), None);
    }

    #[test]
    fn reading_page_lists_room_keys() {
        for key in ROOM_KEYS.into_iter().chain([ROOM_TECH]) {
            assert!(ROOM_EVENT_KEYS.contains(&key), "{key}");
        }
    }

    #[test]
    fn filter_uses_room_choice() {
        use crate::models::{row_visible, ItemKind};
        let app = Choices::default();
        let mut room = each(RoomEventChoice::Default);
        room[1] = RoomEventChoice::Show;
        let choices = resolved(room, app);
        let hidden = ItemKind::Technical;
        assert!(row_visible(hidden, Choices::CLASSES[1], false, choices));
        assert!(!row_visible(hidden, Choices::CLASSES[0], false, choices));
        assert!(row_visible(hidden, Choices::CLASSES[0], true, choices));
    }
}
