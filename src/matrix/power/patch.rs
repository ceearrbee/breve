//! Edits the `m.room.power_levels` content as JSON. Keys the change doesn't name keep their value
//! and form, and a key this build doesn't know goes back to the homeserver unchanged.

use matrix_sdk::ruma::{OwnedUserId, UserId};
use serde_json::{Map, Value};

use super::{Resolved, Rule};

fn top_key(rule: &Rule) -> Option<&'static str> {
    Some(match rule {
        Rule::UsersDefault => "users_default",
        Rule::EventsDefault => "events_default",
        Rule::StateDefault => "state_default",
        Rule::Invite => "invite",
        Rule::Kick => "kick",
        Rule::Ban => "ban",
        Rule::Redact => "redact",
        Rule::Event(_) | Rule::RoomNotification => return None,
    })
}

#[expect(clippy::expect_used, reason = "build invariant")]
fn object<'a>(content: &'a mut Map<String, Value>, key: &str) -> &'a mut Map<String, Value> {
    let slot = content
        .entry(key.to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    if !slot.is_object() {
        *slot = Value::Object(Map::new());
    }
    slot.as_object_mut().expect("the slot holds an object")
}

// Rooms before version 10 can hold a level as a string, and the spec reads it as a number.
fn number(value: Option<&Value>) -> Option<i64> {
    match value? {
        Value::Number(number) => number.as_i64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

pub(super) fn users_default(content: &Map<String, Value>) -> i64 {
    number(content.get("users_default")).unwrap_or(0)
}

pub(super) fn listed_level(content: &Map<String, Value>, user: &str) -> Option<i64> {
    number(content.get("users")?.as_object()?.get(user))
}

/// `None` when the key is absent, and the spec then checks only the new value.
pub(super) fn stated(content: &Map<String, Value>, rule: &Rule) -> Option<i64> {
    if let Some(key) = top_key(rule) {
        return number(content.get(key));
    }
    match rule {
        Rule::Event(kind) => number(content.get("events")?.as_object()?.get(kind)),
        Rule::RoomNotification => number(content.get("notifications")?.as_object()?.get("room")),
        _ => None,
    }
}

pub(super) fn listed_users(content: &Map<String, Value>) -> Vec<&str> {
    content
        .get("users")
        .and_then(Value::as_object)
        .map(|users| users.keys().map(String::as_str).collect())
        .unwrap_or_default()
}

/// Users at the default level and `creators` (room version 12+) leave the map.
pub(super) fn apply(content: &mut Map<String, Value>, change: &Resolved, creators: &[OwnedUserId]) {
    match change {
        Resolved::Rules(rules) => {
            for (rule, level) in rules {
                set_rule(content, rule, *level);
            }
        }
        Resolved::Person { user_id, level } => set_level(content, user_id, *level),
        Resolved::People(people) => {
            for (user_id, level) in people {
                set_level(content, user_id, *level);
            }
        }
    }
    if let Some(Value::Object(users)) = content.get_mut("users") {
        for creator in creators {
            users.remove(creator.as_str());
        }
    }
}

fn set_level(content: &mut Map<String, Value>, user_id: &UserId, level: i64) {
    let default = users_default(content);
    let users = object(content, "users");
    if level == default {
        users.remove(user_id.as_str());
    } else {
        users.insert(user_id.to_string(), Value::from(level));
    }
}

fn set_rule(content: &mut Map<String, Value>, rule: &Rule, level: i64) {
    if let Some(key) = top_key(rule) {
        content.insert(key.to_owned(), Value::from(level));
        return;
    }
    match rule {
        Rule::Event(kind) => {
            object(content, "events").insert(kind.clone(), Value::from(level));
        }
        Rule::RoomNotification => {
            object(content, "notifications").insert("room".to_owned(), Value::from(level));
        }
        _ => {}
    }
}

/// The homeserver counts the whole event, so [`super::guard`]'s limit leaves headroom.
pub(super) fn size(content: &Map<String, Value>) -> usize {
    serde_json::to_vec(content).map_or(usize::MAX, |bytes| bytes.len())
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::{owned_user_id, user_id};
    use serde_json::json;

    use super::*;

    fn content(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(map) => map,
            other => panic!("an object, not {other}"),
        }
    }

    fn person(user: &str, level: i64) -> Resolved {
        Resolved::Person {
            user_id: OwnedUserId::try_from(user).expect("a user id"),
            level,
        }
    }

    #[test]
    fn unknown_key_survives_patch() {
        let mut held = content(json!({
            "users": {"@alice:example.org": 50},
            "org.example.custom": {"keep": true},
            "historical": 100
        }));
        apply(&mut held, &person("@bob:example.org", 50), &[]);
        assert_eq!(held["org.example.custom"], json!({"keep": true}));
        assert_eq!(held["historical"], json!(100));
        assert_eq!(
            held["users"],
            json!({"@alice:example.org": 50, "@bob:example.org": 50})
        );
    }

    #[test]
    fn person_at_default_leaves_map() {
        let mut held = content(json!({"users": {"@alice:example.org": 50}, "users_default": 10}));
        apply(&mut held, &person("@alice:example.org", 10), &[]);
        assert_eq!(held["users"], json!({}));
    }

    #[test]
    fn string_users_default_is_parsed() {
        let mut held = content(json!({"users": {"@alice:example.org": 50}, "users_default": "10"}));
        assert_eq!(users_default(&held), 10);
        apply(&mut held, &person("@alice:example.org", 10), &[]);
        assert_eq!(held["users"], json!({}));
    }

    #[test]
    fn missing_map_is_made() {
        let mut held = content(json!({}));
        apply(&mut held, &person("@alice:example.org", -1), &[]);
        assert_eq!(held["users"], json!({"@alice:example.org": -1}));
        let mut broken = content(json!({"users": "not a map"}));
        apply(&mut broken, &person("@alice:example.org", 50), &[]);
        assert_eq!(broken["users"], json!({"@alice:example.org": 50}));
    }

    #[test]
    fn creator_leaves_map() {
        let mut held =
            content(json!({"users": {"@root:example.org": 100, "@alice:example.org": 50}}));
        apply(
            &mut held,
            &person("@bob:example.org", 50),
            &[owned_user_id!("@root:example.org")],
        );
        assert_eq!(
            held["users"],
            json!({"@alice:example.org": 50, "@bob:example.org": 50})
        );
    }

    #[test]
    fn each_rule_writes_own_key() {
        let mut held = content(json!({"events": {"m.room.name": 50}, "ban": 50}));
        apply(
            &mut held,
            &Resolved::Rules(vec![
                (Rule::Ban, 75),
                (Rule::UsersDefault, 1),
                (Rule::EventsDefault, 2),
                (Rule::StateDefault, 3),
                (Rule::Invite, 4),
                (Rule::Kick, 5),
                (Rule::Redact, 6),
                (Rule::Event("m.room.topic".to_owned()), 20),
                (Rule::RoomNotification, 40),
            ]),
            &[],
        );
        assert_eq!(held["ban"], json!(75));
        assert_eq!(held["users_default"], json!(1));
        for (key, level) in [
            ("events_default", 2),
            ("state_default", 3),
            ("invite", 4),
            ("kick", 5),
            ("redact", 6),
        ] {
            assert_eq!(held[key], json!(level), "{key}");
        }
        assert_eq!(
            held["events"],
            json!({"m.room.name": 50, "m.room.topic": 20})
        );
        assert_eq!(held["notifications"], json!({"room": 40}));
    }

    #[test]
    fn rule_leaves_other_notification_keys() {
        let mut held = content(json!({"notifications": {"room": 50, "org.example": 10}}));
        apply(
            &mut held,
            &Resolved::Rules(vec![(Rule::RoomNotification, 0)]),
            &[],
        );
        assert_eq!(held["notifications"], json!({"room": 0, "org.example": 10}));
    }

    #[test]
    fn listed_level_reads_map() {
        let held = content(json!({"users": {"@alice:example.org": 50}}));
        assert_eq!(
            listed_level(&held, user_id!("@alice:example.org").as_str()),
            Some(50)
        );
        assert_eq!(listed_level(&held, "@bob:example.org"), None);
    }

    #[test]
    fn rule_absent_until_stated() {
        let held = content(json!({
            "ban": "60",
            "events": {"m.room.name": 50},
            "notifications": {"room": 20}
        }));
        assert_eq!(stated(&held, &Rule::Ban), Some(60));
        assert_eq!(stated(&held, &Rule::Kick), None, "spec default unstated");
        assert_eq!(
            stated(&held, &Rule::Event("m.room.name".to_owned())),
            Some(50)
        );
        assert_eq!(stated(&held, &Rule::Event("m.room.topic".to_owned())), None);
        assert_eq!(stated(&held, &Rule::RoomNotification), Some(20));
        assert_eq!(listed_users(&held), Vec::<&str>::new());
    }

    #[test]
    fn size_counts_compact_json() {
        assert_eq!(size(&content(json!({"ban": 50}))), r#"{"ban":50}"#.len());
    }
}
