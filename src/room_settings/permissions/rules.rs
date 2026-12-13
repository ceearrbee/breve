//! Rules of the Permissions page: the table actions, their levels, and "What members can do".

use std::rc::Rc;

use adw::prelude::*;
use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevels;
use matrix_sdk::ruma::events::{MessageLikeEventType, StateEventType};

use super::choices::{label, rule_choices};
use crate::matrix::power::view::Permissions;
use crate::matrix::power::Rule;
use crate::support::i18n::N_;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    // A key at the top level of the power levels content.
    Top,
    // The level needed to send a message of this type.
    Message,
    // The level needed to send a state event of this type.
    State,
}

pub(super) struct Spec {
    pub rule: Rule,
    kind: Kind,
}

fn spec(rule: Rule, kind: Kind) -> Spec {
    Spec { rule, kind }
}

fn event(kind: &str) -> Rule {
    Rule::Event(kind.to_owned())
}

pub(super) struct Action {
    pub title: &'static str,
    pub rules: Vec<Spec>,
}

fn action(title: &'static str, rules: Vec<Spec>) -> Action {
    Action { title, rules }
}

fn state(kind: &str) -> Spec {
    spec(event(kind), Kind::State)
}

fn top(rule: Rule) -> Spec {
    spec(rule, Kind::Top)
}

/// A space has one more action, for its rooms.
pub(super) fn actions(is_space: bool) -> Vec<Action> {
    let mut rows = vec![
        action(N_("Send messages"), vec![top(Rule::EventsDefault)]),
        action(
            N_("Send reactions"),
            vec![spec(event("m.reaction"), Kind::Message)],
        ),
        action(N_("Invite people"), vec![top(Rule::Invite)]),
        action(
            N_("Notify everyone with @room"),
            vec![top(Rule::RoomNotification)],
        ),
        action(N_("Pin messages"), vec![state("m.room.pinned_events")]),
        action(
            N_("Delete other people's messages"),
            vec![top(Rule::Redact)],
        ),
        action(N_("Remove members"), vec![top(Rule::Kick)]),
        action(N_("Ban members"), vec![top(Rule::Ban)]),
        action(
            N_("Change the name, topic and picture"),
            vec![
                state("m.room.name"),
                state("m.room.topic"),
                state("m.room.avatar"),
            ],
        ),
        action(
            N_("Add and change widgets"),
            vec![state("im.vector.modular.widgets")],
        ),
        action(
            N_("Change room addresses"),
            vec![state("m.room.canonical_alias")],
        ),
        action(
            N_("Change who can join and read"),
            vec![
                state("m.room.join_rules"),
                state("m.room.history_visibility"),
            ],
        ),
        action(N_("Turn on encryption"), vec![state("m.room.encryption")]),
        action(
            N_("Change the server access list"),
            vec![state("m.room.server_acl")],
        ),
        action(N_("Change permissions"), vec![state("m.room.power_levels")]),
        action(N_("Upgrade room"), vec![state("m.room.tombstone")]),
        action(N_("Change other settings"), vec![top(Rule::StateDefault)]),
    ];
    if is_space {
        rows.push(action(
            N_("Manage rooms in the space"),
            vec![state("m.space.child")],
        ));
    }
    rows
}

const SUMMED: [&str; 3] = ["Send messages", "Invite people", "Remove members"];

pub(super) fn current(levels: &RoomPowerLevels, spec: &Spec) -> i64 {
    let level = match (&spec.rule, spec.kind) {
        (Rule::UsersDefault, _) => levels.users_default,
        (Rule::EventsDefault, _) => levels.events_default,
        (Rule::StateDefault, _) => levels.state_default,
        (Rule::Invite, _) => levels.invite,
        (Rule::Kick, _) => levels.kick,
        (Rule::Ban, _) => levels.ban,
        (Rule::Redact, _) => levels.redact,
        (Rule::RoomNotification, _) => levels.notifications.room,
        (Rule::Event(kind), Kind::State) => levels.for_state(StateEventType::from(kind.as_str())),
        (Rule::Event(kind), _) => levels.for_message(MessageLikeEventType::from(kind.as_str())),
    };
    level.into()
}

pub(super) struct Asks {
    pub set: Rc<dyn Fn(Vec<Rule>, i64)>,
    pub custom: Rc<dyn Fn(Vec<Rule>, i64, String)>,
}

pub(super) fn groups(
    permissions: &Permissions,
    asks: &Asks,
    read_only: bool,
) -> Vec<adw::PreferencesGroup> {
    let members = adw::PreferencesGroup::builder()
        .title(gettextrs::gettext("What members can do"))
        .description(gettextrs::gettext(
            "Members use the default level. Moderators are 50 and admins are 100.",
        ))
        .build();
    let default = top(Rule::UsersDefault);
    let title = gettextrs::gettext("Default member level");
    let held = current(&permissions.levels, &default);
    // A level above your own can't be changed, so show it as text too.
    if read_only || held > permissions.own_level() {
        members.add(&super::super::access::text_row(&title, &held.to_string()));
    } else {
        members.add(&default_row(permissions, &default, &title, asks));
    }
    let actions = actions(permissions.is_space);
    let columns = super::columns::columns(
        permissions.levels.users_default.into(),
        !permissions.owners.is_empty(),
    );
    for row in actions.iter().filter(|row| SUMMED.contains(&row.title)) {
        let held = super::columns::held(&levels_of(permissions, row), &columns);
        members.add(&super::super::access::text_row(
            &gettextrs::gettext(row.title),
            &super::columns::held_label(held, &columns),
        ));
    }
    let table = super::table::group(permissions, &actions, asks, read_only);
    vec![members, table]
}

pub(super) fn levels_of(permissions: &Permissions, row: &Action) -> Vec<i64> {
    row.rules
        .iter()
        .map(|spec| current(&permissions.levels, spec))
        .collect()
}

fn default_row(permissions: &Permissions, spec: &Spec, title: &str, asks: &Asks) -> adw::ComboRow {
    let levels = &permissions.levels;
    let held = current(levels, spec);
    // The default level of a member is itself a level, and its Member item is 0.
    let default = if spec.rule == Rule::UsersDefault {
        0
    } else {
        levels.users_default.into()
    };
    let choices = rule_choices(held, permissions.own_level(), default);
    let words: Vec<String> = choices
        .levels
        .iter()
        .map(|level| label(*level, default))
        .chain([gettextrs::gettext("Custom…")])
        .collect();
    let model = gtk::StringList::new(&words.iter().map(String::as_str).collect::<Vec<_>>());
    let title = title.to_owned();
    let row = adw::ComboRow::builder()
        .title(title.as_str())
        .model(&model)
        .selected(u32::try_from(choices.selected).unwrap_or_default())
        .build();
    let (rule, set, custom) = (spec.rule.clone(), asks.set.clone(), asks.custom.clone());
    let previous = choices.selected;
    row.connect_selected_notify(move |row| {
        let index = usize::try_from(row.selected()).unwrap_or_default();
        if index == choices.custom() {
            // Reset the list to the held level. The dialog asks for the number.
            let row = row.clone();
            glib::idle_add_local_once(move || {
                row.set_selected(u32::try_from(previous).unwrap_or_default());
            });
            custom(vec![rule.clone()], held, title.clone());
        } else if let Some(level) = choices.levels.get(index).filter(|level| **level != held) {
            set(vec![rule.clone()], *level);
        }
    });
    row
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::room::power_levels::{
        RoomPowerLevelsEventContent, RoomPowerLevelsSource,
    };
    use matrix_sdk::ruma::int;
    use matrix_sdk::ruma::room_version_rules::AuthorizationRules;

    use super::*;

    fn levels(edit: impl FnOnce(&mut RoomPowerLevelsEventContent)) -> RoomPowerLevels {
        let mut content = RoomPowerLevelsEventContent::new(&AuthorizationRules::V11);
        edit(&mut content);
        RoomPowerLevels::new(
            RoomPowerLevelsSource::Original(content),
            &AuthorizationRules::V11,
            Vec::new(),
        )
    }

    #[test]
    fn rule_level_falls_back() {
        let held = levels(|c| {
            c.events.insert("m.room.name".into(), int!(75));
            c.state_default = int!(60);
            c.events_default = int!(5);
            c.notifications.room = int!(20);
        });
        let name = spec(event("m.room.name"), Kind::State);
        let topic = spec(event("m.room.topic"), Kind::State);
        let reaction = spec(event("m.reaction"), Kind::Message);
        let notify = spec(Rule::RoomNotification, Kind::Top);
        assert_eq!(current(&held, &name), 75);
        assert_eq!(current(&held, &topic), 60, "state type: state_default");
        assert_eq!(current(&held, &reaction), 5, "message type: events_default");
        assert_eq!(current(&held, &notify), 20);
    }

    #[test]
    fn space_adds_child_room_action() {
        let has_child = |rows: Vec<Action>| {
            rows.iter().any(|row| {
                row.rules
                    .iter()
                    .any(|spec| spec.rule == event("m.space.child"))
            })
        };
        assert!(has_child(actions(true)));
        assert!(!has_child(actions(false)));
    }

    #[test]
    fn each_rule_appears_once() {
        let mut all: Vec<Rule> = actions(true)
            .into_iter()
            .flat_map(|row| row.rules)
            .map(|spec| spec.rule)
            .collect();
        let count = all.len();
        all.sort_by_key(|rule| format!("{rule:?}"));
        all.dedup();
        assert_eq!(all.len(), count);
    }

    #[test]
    fn summed_rows_match_table() {
        let titles: Vec<&str> = actions(false).iter().map(|row| row.title).collect();
        for title in SUMMED {
            assert!(titles.contains(&title), "{title}");
        }
        assert!(titles.contains(&"Remove members"));
        assert!(!titles.iter().any(|title| title.contains("kick")));
    }

    #[test]
    fn three_rule_row_reads_all() {
        let held = levels(|c| {
            c.events.insert("m.room.name".into(), int!(50));
            c.events.insert("m.room.topic".into(), int!(50));
            c.events.insert("m.room.avatar".into(), int!(100));
        });
        let row = actions(false)
            .into_iter()
            .find(|row| row.title == "Change the name, topic and picture")
            .expect("the row");
        let found: Vec<i64> = row.rules.iter().map(|spec| current(&held, spec)).collect();
        assert_eq!(found, [50, 50, 100]);
    }
}
