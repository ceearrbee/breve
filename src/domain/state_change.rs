use serde_json::Value;

use crate::matrix::power::Role;
use crate::support::i18n::fill;

/// Line text, plus the event it points to (for a pin).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct StateLine {
    pub(crate) text: String,
    pub(crate) target: Option<String>,
}

impl StateLine {
    fn from_text(text: String) -> Self {
        Self { text, target: None }
    }
}

fn said(template: &str, name: &str) -> String {
    fill(template, &[("{name}", name)])
}

const CLIP: usize = 80;
// Above this many users, a role change line shows only the count.
const MAX_NAMED_USERS: usize = 3;

/// Builds the line from `content` and the `prev` content. `person` returns the display
/// name for a user ID.
pub(crate) fn describe(
    event_type: &str,
    content: &Value,
    prev: Option<&Value>,
    name: &str,
    person: &dyn Fn(&str) -> String,
) -> Option<StateLine> {
    let line = match event_type {
        "m.room.name" => name_line(
            text_field(content, "name"),
            prev.and_then(|p| text_field(p, "name")),
            name,
        ),
        "m.room.topic" => topic_line(text_field(content, "topic"), name),
        "m.room.avatar" => said(
            &avatar_line(
                text_field(content, "url").is_some(),
                prev.and_then(|p| text_field(p, "url")).is_some(),
            ),
            name,
        ),
        "m.room.canonical_alias" => alias_line(content, prev, name)?,
        "m.room.join_rules" => said(&join_rule_line(text_field(content, "join_rule")?)?, name),
        "m.room.history_visibility" => said(
            &history_line(text_field(content, "history_visibility")?)?,
            name,
        ),
        "m.room.guest_access" => said(&guest_line(text_field(content, "guest_access")?)?, name),
        "m.room.pinned_events" => return Some(pins_line(content, prev, name)),
        "m.room.power_levels" => roles_line(content, prev?, person, name)?,
        "m.room.server_acl" => servers_line(content, prev?, name)?,
        _ => return None,
    };
    Some(StateLine::from_text(line))
}

fn text_field<'a>(content: &'a Value, key: &str) -> Option<&'a str> {
    content
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
}

fn list_field(content: &Value, key: &str) -> Vec<String> {
    content
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// One line, cut at [`CLIP`] characters with an ellipsis. A name or topic can contain a
/// text-direction override or a zero-width character, which this removes.
pub(crate) fn clip(text: &str) -> String {
    let text = crate::matrix::clean_topic(text);
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= CLIP {
        return line;
    }
    let cut = crate::support::chars::prefix(&line, CLIP);
    format!("{}…", cut.trim_end())
}

fn name_line(new: Option<&str>, old: Option<&str>, name: &str) -> String {
    match (new, old) {
        (None, _) => said(&gettextrs::gettext("{name} removed the room name"), name),
        (Some(new), Some(old)) if old != new => fill(
            &gettextrs::gettext("{name} changed the room name from “{old}” to “{new}”"),
            &[
                ("{name}", name),
                ("{old}", &clip(old)),
                ("{new}", &clip(new)),
            ],
        ),
        (Some(new), _) => fill(
            &gettextrs::gettext("{name} named the room “{new}”"),
            &[("{name}", name), ("{new}", &clip(new))],
        ),
    }
}

fn topic_line(topic: Option<&str>, name: &str) -> String {
    match topic {
        None => said(&gettextrs::gettext("{name} removed the topic"), name),
        Some(topic) => fill(
            &gettextrs::gettext("{name} changed the topic to “{topic}”"),
            &[("{name}", name), ("{topic}", &clip(topic))],
        ),
    }
}

fn avatar_line(now: bool, before: bool) -> String {
    match (now, before) {
        (false, _) => gettextrs::gettext("{name} removed the room picture"),
        (true, false) => gettextrs::gettext("{name} added a room picture"),
        (true, true) => gettextrs::gettext("{name} changed the room picture"),
    }
}

fn alias_line(content: &Value, prev: Option<&Value>, name: &str) -> Option<String> {
    let alias = text_field(content, "alias");
    let old_alias = prev.and_then(|p| text_field(p, "alias"));
    if alias != old_alias {
        return Some(match alias {
            Some(alias) => fill(
                &gettextrs::gettext("{name} set the main address to {alias}"),
                &[("{name}", name), ("{alias}", &clip(alias))],
            ),
            None => said(&gettextrs::gettext("{name} removed the main address"), name),
        });
    }
    let now = list_field(content, "alt_aliases");
    let before = prev
        .map(|p| list_field(p, "alt_aliases"))
        .unwrap_or_default();
    let added: Vec<&String> = now.iter().filter(|a| !before.contains(a)).collect();
    let removed: Vec<&String> = before.iter().filter(|a| !now.contains(a)).collect();
    match (added.as_slice(), removed.as_slice()) {
        ([one], []) => Some(fill(
            &gettextrs::gettext("{name} added the address {alias}"),
            &[("{name}", name), ("{alias}", &clip(one))],
        )),
        ([], [one]) => Some(fill(
            &gettextrs::gettext("{name} removed the address {alias}"),
            &[("{name}", name), ("{alias}", &clip(one))],
        )),
        _ => None,
    }
}

fn join_rule_line(rule: &str) -> Option<String> {
    Some(match rule {
        "public" => gettextrs::gettext("{name} allowed anyone to join the room"),
        "invite" => gettextrs::gettext("{name} made the room invite-only"),
        "knock" => gettextrs::gettext("{name} allowed people to ask to join"),
        "restricted" => gettextrs::gettext("{name} allowed space members to join"),
        "knock_restricted" => {
            gettextrs::gettext("{name} allowed space members to join and others to ask")
        }
        "private" => gettextrs::gettext("{name} made the room private"),
        _ => return None,
    })
}

fn history_line(visibility: &str) -> Option<String> {
    Some(match visibility {
        "world_readable" => gettextrs::gettext("{name} made message history public"),
        "shared" => gettextrs::gettext("{name} made all history visible to members"),
        "invited" => gettextrs::gettext("{name} made history visible to members from their invite"),
        "joined" => gettextrs::gettext("{name} restricted history to messages after joining"),
        _ => return None,
    })
}

fn guest_line(access: &str) -> Option<String> {
    Some(match access {
        "can_join" => gettextrs::gettext("{name} allowed guests to join"),
        "forbidden" => gettextrs::gettext("{name} disallowed guests from joining"),
        _ => return None,
    })
}

// The line points to the first event it pinned.
fn pins_line(content: &Value, prev: Option<&Value>, name: &str) -> StateLine {
    let now = list_field(content, "pinned");
    let before = prev.map(|p| list_field(p, "pinned")).unwrap_or_default();
    let added: Vec<&String> = now.iter().filter(|id| !before.contains(id)).collect();
    let removed: Vec<&String> = before.iter().filter(|id| !now.contains(id)).collect();
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let (text, target) = match (added.len(), removed.len()) {
        (0, 0) => (
            gettextrs::gettext("{name} changed the order of the pinned messages"),
            None,
        ),
        (n, 0) => (
            crate::support::i18n::ngettext(
                "{name} pinned a message",
                "{name} pinned {n} messages",
                count(n),
            ),
            added.first(),
        ),
        (0, n) => (
            crate::support::i18n::ngettext(
                "{name} unpinned a message",
                "{name} unpinned {n} messages",
                count(n),
            ),
            removed.first(),
        ),
        _ => (
            gettextrs::gettext("{name} changed the pinned messages"),
            added.first(),
        ),
    };
    StateLine {
        text: said(&text, name),
        target: target.map(|id| (*id).clone()),
    }
}

fn level_of(content: &Value, user: &str) -> i64 {
    content
        .get("users")
        .and_then(|users| users.get(user))
        .and_then(Value::as_i64)
        .unwrap_or_else(|| int_field(content, "users_default"))
}

fn int_field(content: &Value, key: &str) -> i64 {
    content.get(key).and_then(Value::as_i64).unwrap_or(0)
}

// Uses the mute rule of the member list ([`crate::matrix::power::mute::muted_at`]).
fn role_at(content: &Value, level: i64) -> Role {
    let send = |kind: &str| {
        content
            .get("events")
            .and_then(|events| events.get(kind))
            .and_then(Value::as_i64)
            .unwrap_or_else(|| int_field(content, "events_default"))
    };
    let talk = send("m.room.message").min(send("m.room.encrypted"));
    let default = int_field(content, "users_default");
    Role::from_facts(
        level,
        default,
        crate::matrix::power::mute::muted_at(level, talk, default),
    )
}

// A change to the rules alone gives `None`.
fn roles_line(
    content: &Value,
    prev: &Value,
    person: &dyn Fn(&str) -> String,
    name: &str,
) -> Option<String> {
    let mut seen = std::collections::HashSet::new();
    let users: Vec<String> = [content, prev]
        .into_iter()
        .filter_map(|levels| levels.get("users").and_then(Value::as_object))
        .flat_map(serde_json::Map::keys)
        .filter(|key| seen.insert(key.as_str()))
        .cloned()
        .collect();
    let changes: Vec<(String, Role, Role)> = users
        .into_iter()
        .filter_map(|user| {
            let (from, to) = (level_of(prev, &user), level_of(content, &user));
            (from != to).then(|| (user, role_at(prev, from), role_at(content, to)))
        })
        .collect();
    match changes.as_slice() {
        [] => None,
        [(user, from, to)] => Some(role_change(&person(user), *from, *to, name)),
        many if many.len() <= MAX_NAMED_USERS => Some(
            many.iter()
                .map(|(user, from, to)| role_change(&person(user), *from, *to, name))
                .collect::<Vec<_>>()
                .join(". "),
        ),
        many => Some(said(
            &crate::support::i18n::ngettext(
                "{name} changed the role of {n} person",
                "{name} changed the roles of {n} people",
                u32::try_from(many.len()).unwrap_or(u32::MAX),
            ),
            name,
        )),
    }
}

fn role_change(person: &str, from: Role, to: Role, name: &str) -> String {
    let (text, extra) = match (from, to) {
        (_, Role::Muted) => (gettextrs::gettext("{name} muted {person}"), None),
        (Role::Muted, Role::Member) => (gettextrs::gettext("{name} unmuted {person}"), None),
        (_, Role::Level(level)) => (
            gettextrs::gettext("{name} changed {person}'s power level to {level}"),
            Some(("{level}", level.to_string())),
        ),
        (_, role) => (
            gettextrs::gettext("{name} changed {person}'s role to {role}"),
            Some(("{role}", crate::domain::roles::label(role))),
        ),
    };
    let mut values = vec![("{name}", name), ("{person}", person)];
    if let Some((key, value)) = &extra {
        values.push((key, value.as_str()));
    }
    fill(&text, &values)
}

fn servers_line(content: &Value, prev: &Value, name: &str) -> Option<String> {
    let now = list_field(content, "deny");
    let before = list_field(prev, "deny");
    let blocked: Vec<&String> = now.iter().filter(|s| !before.contains(s)).collect();
    let unblocked: Vec<&String> = before.iter().filter(|s| !now.contains(s)).collect();
    match (blocked.as_slice(), unblocked.as_slice()) {
        ([one], []) => Some(fill(
            &gettextrs::gettext("{name} blocked the server {server}"),
            &[("{name}", name), ("{server}", &clip(one))],
        )),
        ([], [one]) => Some(fill(
            &gettextrs::gettext("{name} unblocked the server {server}"),
            &[("{name}", name), ("{server}", &clip(one))],
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    // The timeline line and the member list treat muted the same way, below the lowest
    // level that can talk and below the room default.
    #[test]
    fn default_role_follows_power_levels() {
        use crate::matrix::power::Role;
        let quiet_room = json!({ "users_default": 0, "events_default": 50 });
        assert_eq!(super::role_at(&quiet_room, 0), Role::Member);
        let encrypted_talks = json!({
            "users_default": 0,
            "events": { "m.room.message": 50, "m.room.encrypted": 0 },
        });
        assert_eq!(super::role_at(&encrypted_talks, 10), Role::Level(10));
        let muted = json!({ "users_default": 0, "events_default": 0 });
        assert_eq!(super::role_at(&muted, -1), Role::Muted);
    }

    use super::{clip, describe, StateLine};

    #[expect(clippy::needless_pass_by_value)] // `json!` gives owned values
    fn line(
        event_type: &str,
        content: serde_json::Value,
        prev: Option<serde_json::Value>,
    ) -> Option<StateLine> {
        let person = |user: &str| {
            user.trim_start_matches('@')
                .split(':')
                .next()
                .unwrap_or(user)
                .to_owned()
        };
        describe(event_type, &content, prev.as_ref(), "Alice", &person)
    }

    fn text(
        event_type: &str,
        content: serde_json::Value,
        prev: Option<serde_json::Value>,
    ) -> String {
        line(event_type, content, prev)
            .map(|line| line.text)
            .unwrap_or_default()
    }

    #[test]
    fn room_name_change_old_new() {
        assert_eq!(
            text(
                "m.room.name",
                json!({"name": "Trip"}),
                Some(json!({"name": "Hike"}))
            ),
            "Alice changed the room name from “Hike” to “Trip”"
        );
        assert_eq!(
            text("m.room.name", json!({"name": "Trip"}), None),
            "Alice named the room “Trip”"
        );
        assert_eq!(
            text(
                "m.room.name",
                json!({"name": ""}),
                Some(json!({"name": "Trip"}))
            ),
            "Alice removed the room name"
        );
    }

    #[test]
    fn log_address_server_clean() {
        assert_eq!(
            text(
                "m.room.canonical_alias",
                json!({"alias": "#tr\u{202E}ip:example.org"}),
                None
            ),
            "Alice set the main address to #trip:example.org"
        );
        assert_eq!(
            text(
                "m.room.canonical_alias",
                json!({"alias": "#t:example.org", "alt_aliases": ["#a\u{200B}lt:example.org"]}),
                Some(json!({"alias": "#t:example.org"}))
            ),
            "Alice added the address #alt:example.org"
        );
        assert_eq!(
            text(
                "m.room.server_acl",
                json!({"deny": ["evil\u{202E}.example\nx"]}),
                Some(json!({"deny": []}))
            ),
            "Alice blocked the server evil.example x"
        );
        let long = text(
            "m.room.server_acl",
            json!({"deny": ["a".repeat(500)]}),
            Some(json!({"deny": []})),
        );
        assert!(long.ends_with('…'), "{long}");
        assert!(long.chars().count() < 140);
    }

    #[test]
    fn log_name_topic_strips_hidden() {
        assert_eq!(
            text(
                "m.room.name",
                json!({"name": "\u{202E}elbaT\u{200B} Talk"}),
                Some(json!({"name": "Ro\u{200B}om"}))
            ),
            "Alice changed the room name from “Room” to “elbaT Talk”"
        );
        assert_eq!(
            text(
                "m.room.topic",
                json!({"topic": "Bring\u{202E}\n\u{200B}boots"}),
                None
            ),
            "Alice changed the topic to “Bring boots”"
        );
    }

    #[test]
    fn topic_change_is_one_line() {
        assert_eq!(
            text("m.room.topic", json!({"topic": "Bring\nboots"}), None),
            "Alice changed the topic to “Bring boots”"
        );
        assert_eq!(
            text("m.room.topic", json!({"topic": " "}), None),
            "Alice removed the topic"
        );
        assert!(clip(&"a".repeat(200)).ends_with('…'));
        assert_eq!(clip(&"a".repeat(200)).chars().count(), 81);
    }

    #[test]
    fn picture_and_address() {
        assert_eq!(
            text("m.room.avatar", json!({"url": "mxc://hs/a"}), None),
            "Alice added a room picture"
        );
        assert_eq!(
            text(
                "m.room.avatar",
                json!({}),
                Some(json!({"url": "mxc://hs/a"}))
            ),
            "Alice removed the room picture"
        );
        assert_eq!(
            text(
                "m.room.canonical_alias",
                json!({"alias": "#trip:example.org"}),
                None
            ),
            "Alice set the main address to #trip:example.org"
        );
        assert_eq!(
            text(
                "m.room.canonical_alias",
                json!({"alias": "#trip:example.org", "alt_aliases": ["#t:example.org"]}),
                Some(json!({"alias": "#trip:example.org"}))
            ),
            "Alice added the address #t:example.org"
        );
    }

    #[test]
    fn who_can_join_and_read() {
        assert_eq!(
            text("m.room.join_rules", json!({"join_rule": "invite"}), None),
            "Alice made the room invite-only"
        );
        assert_eq!(
            text(
                "m.room.history_visibility",
                json!({"history_visibility": "joined"}),
                None
            ),
            "Alice restricted history to messages after joining"
        );
        assert_eq!(
            text(
                "m.room.guest_access",
                json!({"guest_access": "forbidden"}),
                None
            ),
            "Alice disallowed guests from joining"
        );
        assert!(line("m.room.join_rules", json!({"join_rule": "odd"}), None).is_none());
    }

    #[test]
    fn pin_change_names_target_event() {
        let pinned = line(
            "m.room.pinned_events",
            json!({"pinned": ["$a", "$b"]}),
            Some(json!({"pinned": ["$a"]})),
        )
        .expect("a line");
        assert_eq!(pinned.text, "Alice pinned a message");
        assert_eq!(pinned.target.as_deref(), Some("$b"));
        let unpinned = line(
            "m.room.pinned_events",
            json!({"pinned": []}),
            Some(json!({"pinned": ["$a"]})),
        )
        .expect("a line");
        assert_eq!(unpinned.text, "Alice unpinned a message");
        assert_eq!(unpinned.target.as_deref(), Some("$a"));
        assert_eq!(
            text(
                "m.room.pinned_events",
                json!({"pinned": ["$b", "$a"]}),
                Some(json!({"pinned": ["$a", "$b"]}))
            ),
            "Alice changed the order of the pinned messages"
        );
    }

    #[test]
    fn change_of_roles_names_people() {
        let before = json!({"users": {"@alice:example.org": 100}, "users_default": 0});
        assert_eq!(
            text(
                "m.room.power_levels",
                json!({"users": {"@alice:example.org": 100, "@bob:example.org": 50}, "users_default": 0}),
                Some(before.clone())
            ),
            "Alice changed bob's role to Moderator"
        );
        assert_eq!(
            text(
                "m.room.power_levels",
                json!({"users": {"@alice:example.org": 100, "@bob:example.org": -1}, "users_default": 0}),
                Some(before.clone())
            ),
            "Alice muted bob"
        );
        assert_eq!(
            text(
                "m.room.power_levels",
                json!({"users": {"@alice:example.org": 100, "@bob:example.org": 20}, "users_default": 0}),
                Some(before.clone())
            ),
            "Alice changed bob's power level to 20"
        );
        let many = json!({"users": {"@alice:example.org": 100, "@bob:example.org": 50, "@dave:example.org": 50, "@carol:example.org": 50, "@erin:example.org": 50}});
        assert_eq!(
            text("m.room.power_levels", many, Some(before.clone())),
            "Alice changed the roles of 4 people"
        );
        // A change to the rules alone gives the general sentence.
        assert!(line(
            "m.room.power_levels",
            json!({"ban": 70, "users": {"@alice:example.org": 100}}),
            Some(before)
        )
        .is_none());
    }

    #[test]
    fn blocked_server_is_named() {
        assert_eq!(
            text(
                "m.room.server_acl",
                json!({"deny": ["evil.example"]}),
                Some(json!({"deny": []}))
            ),
            "Alice blocked the server evil.example"
        );
    }

    #[test]
    fn field_name_value_not_expanded() {
        let person = |_: &str| "{name}".to_owned();
        let said =
            |event_type: &str, content: serde_json::Value, prev: Option<serde_json::Value>| {
                describe(event_type, &content, prev.as_ref(), "Alice", &person)
                    .map(|line| line.text)
                    .unwrap_or_default()
            };
        assert_eq!(
            said(
                "m.room.name",
                json!({"name": "{old}"}),
                Some(json!({"name": "{new}"}))
            ),
            "Alice changed the room name from “{new}” to “{old}”"
        );
        assert_eq!(
            said("m.room.topic", json!({"topic": "{name} {topic}"}), None),
            "Alice changed the topic to “{name} {topic}”"
        );
        assert_eq!(
            said(
                "m.room.power_levels",
                json!({"users": {"@bob:example.org": 50}}),
                Some(json!({"users": {}}))
            ),
            "Alice changed {name}'s role to Moderator"
        );
        assert_eq!(
            said(
                "m.room.server_acl",
                json!({"deny": ["{name}"]}),
                Some(json!({"deny": []}))
            ),
            "Alice blocked the server {name}"
        );
        assert_eq!(
            said(
                "m.room.canonical_alias",
                json!({"alias": "#{name}:example.org"}),
                None
            ),
            "Alice set the main address to #{name}:example.org"
        );
        // The actor can also have a field name as their display name.
        assert_eq!(
            describe(
                "m.room.topic",
                &json!({"topic": "x"}),
                None,
                "{topic}",
                &person
            )
            .map(|line| line.text)
            .as_deref(),
            Some("{topic} changed the topic to “x”")
        );
    }

    #[test]
    fn other_type_gives_general_sentence() {
        assert!(line("m.room.create", json!({}), None).is_none());
    }
}
