//! Text of a room event from its raw content, with memberships reusing the timeline's sentences.

use serde_json::Value;

use crate::matrix::RoomEventEntry;

/// `name_of` gives the name of a user ID. `None` for a change with nothing visible to the user.
pub(crate) fn line(event: &RoomEventEntry, name_of: &dyn Fn(&str) -> String) -> Option<String> {
    let name = name_of(&event.sender);
    if event.event_type == "m.room.member" {
        return membership_line(event, &name_of(&event.state_key), &name);
    }
    if let Some(line) = crate::domain::state_change::describe(
        &event.event_type,
        &event.content,
        event.prev.as_ref(),
        &name,
        name_of,
    ) {
        return Some(line.text);
    }
    Some(other_line(&event.event_type).replace("{name}", &name))
}

fn membership(content: Option<&Value>) -> Option<&str> {
    content?.get("membership")?.as_str()
}

// Phrased the same way as the timeline. `actor` is the sender's name.
fn membership_line(event: &RoomEventEntry, name: &str, actor: &str) -> Option<String> {
    use crate::domain::membership_line::{sentence, transition_of};
    let by_self = event.sender == event.state_key;
    let after = membership(Some(&event.content))?;
    let Some(transition) = transition_of(membership(event.prev.as_ref()), after, by_self) else {
        let stays = membership(event.prev.as_ref()) == Some("join") && after == "join";
        return if stays {
            profile_line(event, name)
        } else {
            None
        };
    };
    let reason = event.content.get("reason").and_then(Value::as_str);
    let actor = (!by_self).then_some(actor);
    Some(sentence(transition, name, actor, reason))
}

fn profile_line(event: &RoomEventEntry, name: &str) -> Option<String> {
    let field = |content: Option<&Value>, key: &str| {
        content
            .and_then(|content| content.get(key))
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let changed = |key: &str| field(Some(&event.content), key) != field(event.prev.as_ref(), key);
    let sentence = match (changed("displayname"), changed("avatar_url")) {
        (true, true) => gettextrs::gettext("{name} changed their display name and picture"),
        (true, false) => gettextrs::gettext("{name} changed their display name"),
        (false, true) => gettextrs::gettext("{name} changed their picture"),
        (false, false) => return None,
    };
    Some(sentence.replace("{name}", name))
}

// With `{name}` for the user who made it.
fn other_line(event_type: &str) -> String {
    match event_type {
        "m.room.create" => gettextrs::gettext("{name} created the room"),
        "m.room.encryption" => gettextrs::gettext("{name} turned on encryption"),
        "m.room.tombstone" => gettextrs::gettext("{name} upgraded the room"),
        "m.room.name" => gettextrs::gettext("{name} changed the room name"),
        "m.room.topic" => gettextrs::gettext("{name} changed the topic"),
        "m.room.power_levels" => gettextrs::gettext("{name} changed the permissions"),
        "m.room.server_acl" => gettextrs::gettext("{name} changed the server access list"),
        other => gettextrs::gettext("{name} changed {type}").replace("{type}", other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(
        event_type: &str,
        sender: &str,
        state_key: &str,
        content: Value,
        prev: Option<Value>,
    ) -> RoomEventEntry {
        RoomEventEntry {
            event_id: "$e".to_owned(),
            sender: sender.to_owned(),
            state_key: state_key.to_owned(),
            event_type: event_type.to_owned(),
            content,
            prev,
            timestamp_ms: 1,
        }
    }

    fn name(id: &str) -> String {
        match id {
            "@alice:example.org" => "Ana".to_owned(),
            "@bob:example.org" => "Bo".to_owned(),
            other => other.to_owned(),
        }
    }

    fn member(sender: &str, key: &str, now: &str, before: Option<&str>) -> Option<String> {
        line(
            &event(
                "m.room.member",
                sender,
                key,
                serde_json::json!({ "membership": now }),
                before.map(|before| serde_json::json!({ "membership": before })),
            ),
            &name,
        )
    }

    #[test]
    fn membership_names_member() {
        assert_eq!(
            member("@alice:example.org", "@alice:example.org", "join", None).as_deref(),
            Some("Ana joined")
        );
        assert_eq!(
            member(
                "@alice:example.org",
                "@alice:example.org",
                "join",
                Some("invite")
            )
            .as_deref(),
            Some("Ana accepted the invite")
        );
        assert_eq!(
            member(
                "@alice:example.org",
                "@alice:example.org",
                "leave",
                Some("join")
            )
            .as_deref(),
            Some("Ana left")
        );
        assert_eq!(
            member(
                "@bob:example.org",
                "@alice:example.org",
                "leave",
                Some("join")
            )
            .as_deref(),
            Some("Bo removed Ana")
        );
        assert_eq!(
            member(
                "@bob:example.org",
                "@alice:example.org",
                "ban",
                Some("join")
            )
            .as_deref(),
            Some("Bo removed and banned Ana")
        );
        assert_eq!(
            member(
                "@bob:example.org",
                "@alice:example.org",
                "leave",
                Some("ban")
            )
            .as_deref(),
            Some("Bo unbanned Ana")
        );
        assert_eq!(
            member("@bob:example.org", "@alice:example.org", "invite", None).as_deref(),
            Some("Bo invited Ana")
        );
        assert_eq!(
            member(
                "@alice:example.org",
                "@alice:example.org",
                "leave",
                Some("invite")
            )
            .as_deref(),
            Some("Ana declined the invite")
        );
        assert_eq!(
            member("@alice:example.org", "@alice:example.org", "nonsense", None),
            None
        );
    }

    #[test]
    fn membership_carries_its_reason() {
        let removed = event(
            "m.room.member",
            "@bob:example.org",
            "@alice:example.org",
            serde_json::json!({"membership": "leave", "reason": "spam\nagain"}),
            Some(serde_json::json!({"membership": "join"})),
        );
        assert_eq!(
            line(&removed, &name).as_deref(),
            Some("Bo removed Ana. Reason: spam again")
        );
        let left = event(
            "m.room.member",
            "@alice:example.org",
            "@alice:example.org",
            serde_json::json!({"membership": "leave", "reason": ""}),
            Some(serde_json::json!({"membership": "join"})),
        );
        assert_eq!(line(&left, &name).as_deref(), Some("Ana left"));
    }

    #[test]
    fn profile_change_says_what_changed() {
        let rename = event(
            "m.room.member",
            "@alice:example.org",
            "@alice:example.org",
            serde_json::json!({"membership": "join", "displayname": "Ana B"}),
            Some(serde_json::json!({"membership": "join", "displayname": "Ana"})),
        );
        assert_eq!(
            line(&rename, &name).as_deref(),
            Some("Ana changed their display name")
        );
        let same = event(
            "m.room.member",
            "@alice:example.org",
            "@alice:example.org",
            serde_json::json!({"membership": "join"}),
            Some(serde_json::json!({"membership": "join"})),
        );
        assert_eq!(line(&same, &name), None);
    }

    #[test]
    fn other_state_has_general_line() {
        let created = event(
            "m.room.create",
            "@alice:example.org",
            "",
            serde_json::json!({}),
            None,
        );
        assert_eq!(
            line(&created, &name).as_deref(),
            Some("Ana created the room")
        );
        let custom = event(
            "org.example.x",
            "@bob:example.org",
            "",
            serde_json::json!({}),
            None,
        );
        assert_eq!(
            line(&custom, &name).as_deref(),
            Some("Bo changed org.example.x")
        );
    }
}
