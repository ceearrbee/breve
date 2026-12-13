//! Moderation policy list rules, enforced by a bot (Draupnir, Mjolnir). A state key can't start
//! with `@`, so Breve uses `rule:<user ID>`, and removal sends empty content.

use matrix_sdk::ruma::events::policy::rule::user::PolicyRuleUserEventContent;
use matrix_sdk::ruma::events::policy::rule::{PolicyRuleEventContent, Recommendation};
use matrix_sdk::ruma::UserId;
use matrix_sdk::Room;
use serde_json::Value;

use crate::domain::invite_risk::{server_rule_matches, user_rule_match, RuleMatch};

/// The spec type, then older ones Mjolnir still reads.
pub(crate) const USER_RULE_TYPES: [&str; 3] = [
    "m.policy.rule.user",
    "m.room.rule.user",
    "org.matrix.mjolnir.rule.user",
];

pub(crate) const SERVER_RULE_TYPES: [&str; 3] = [
    "m.policy.rule.server",
    "m.room.rule.server",
    "org.matrix.mjolnir.rule.server",
];

pub(crate) const ROOM_RULE_TYPES: [&str; 3] = [
    "m.policy.rule.room",
    "m.room.rule.room",
    "org.matrix.mjolnir.rule.room",
];

const BAN_RECOMMENDATIONS: [&str; 2] = ["m.ban", "org.matrix.mjolnir.ban"];

const KEY_LIMIT: usize = 255;

#[derive(Debug, thiserror::Error)]
pub(crate) enum PolicyError {
    /// Rules read `*` and `?` as a glob with no escape, so the rule would ban more users.
    #[error("the user ID contains a glob character")]
    Glob,
    #[error("the user ID is too long for a rule")]
    TooLong,
    #[error(transparent)]
    Sdk(#[from] matrix_sdk::Error),
    #[error(transparent)]
    Http(#[from] matrix_sdk::HttpError),
}

from_panicked!(PolicyError, |panicked| Self::Sdk(panicked.into()));

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FoundRule {
    pub event_type: String,
    pub state_key: String,
}

pub(crate) fn rule_key(entity: &str) -> Result<String, PolicyError> {
    if entity.contains(['*', '?']) {
        return Err(PolicyError::Glob);
    }
    let key = format!("rule:{entity}");
    if key.len() > KEY_LIMIT {
        return Err(PolicyError::TooLong);
    }
    Ok(key)
}

pub(crate) async fn add_user_ban_rule(
    list: &Room,
    user: &UserId,
    reason: &str,
) -> Result<(), PolicyError> {
    let key = rule_key(user.as_str())?;
    let content = PolicyRuleUserEventContent(PolicyRuleEventContent::new(
        user.to_string(),
        Recommendation::Ban,
        reason.to_owned(),
    ));
    list.send_state_event_for_key(&key, content).await?;
    Ok(())
}

/// Rules that ban `user` by exact ID. A matching glob is excluded: it bans others too. Reads room
/// state from the homeserver, as sliding sync keeps none.
pub(crate) async fn find_user_rules(
    list: &Room,
    user: &UserId,
) -> Result<Vec<FoundRule>, PolicyError> {
    let events: Vec<Value> = super::state_fetch::room_state_of(list, &USER_RULE_TYPES)
        .await?
        .iter()
        .filter_map(|raw| serde_json::from_str(raw.json().get()).ok())
        .collect();
    Ok(matching(&events, user.as_str()))
}

fn matching(events: &[Value], user: &str) -> Vec<FoundRule> {
    events
        .iter()
        .filter_map(|event| {
            let content = event.get("content")?;
            let entity = content.get("entity")?.as_str()?;
            let recommendation = content.get("recommendation")?.as_str()?;
            if entity != user || !BAN_RECOMMENDATIONS.contains(&recommendation) {
                return None;
            }
            Some(FoundRule {
                event_type: event.get("type")?.as_str()?.to_owned(),
                state_key: event.get("state_key")?.as_str()?.to_owned(),
            })
        })
        .collect()
}

pub(crate) fn hits_in(
    events: &[Value],
    user: &str,
    server: &str,
) -> Vec<(String, RuleMatch, Option<String>)> {
    events
        .iter()
        .filter_map(|event| {
            let kind = event.get("type")?.as_str()?;
            let content = event.get("content")?;
            let entity = content.get("entity")?.as_str()?;
            let recommendation = content.get("recommendation")?.as_str()?;
            if !BAN_RECOMMENDATIONS.contains(&recommendation) {
                return None;
            }
            let found = if USER_RULE_TYPES.contains(&kind) {
                user_rule_match(entity, user)?
            } else if SERVER_RULE_TYPES.contains(&kind) && server_rule_matches(entity, server) {
                RuleMatch::Server
            } else {
                return None;
            };
            let reason = content.get("reason").and_then(Value::as_str);
            Some((
                entity.to_owned(),
                found,
                crate::domain::membership_line::clean_reason(reason),
            ))
        })
        .collect()
}

pub(crate) fn room_hits_in(
    events: &[Value],
    room_id: &str,
    aliases: &[String],
) -> Vec<(String, RuleMatch, Option<String>)> {
    use crate::domain::directory::ban_match::{room_rule_matches, server_rule_names_room};
    events
        .iter()
        .filter_map(|event| {
            let kind = event.get("type")?.as_str()?;
            let content = event.get("content")?;
            let entity = content.get("entity")?.as_str()?;
            let recommendation = content.get("recommendation")?.as_str()?;
            if !BAN_RECOMMENDATIONS.contains(&recommendation) {
                return None;
            }
            let found =
                if ROOM_RULE_TYPES.contains(&kind) && room_rule_matches(entity, room_id, aliases) {
                    if entity.contains(['*', '?']) {
                        RuleMatch::Glob
                    } else {
                        RuleMatch::Exact
                    }
                } else if SERVER_RULE_TYPES.contains(&kind)
                    && server_rule_names_room(entity, room_id, aliases)
                {
                    RuleMatch::Server
                } else {
                    return None;
                };
            let reason = content.get("reason").and_then(Value::as_str);
            Some((
                entity.to_owned(),
                found,
                crate::domain::membership_line::clean_reason(reason),
            ))
        })
        .collect()
}

pub(crate) async fn remove_rule(list: &Room, rule: &FoundRule) -> Result<(), PolicyError> {
    list.send_state_event_raw(
        &rule.event_type,
        &rule.state_key,
        Value::Object(serde_json::Map::new()),
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn rule_key_prefixed_no_glob() {
        assert_eq!(
            rule_key("@spam:example.org").expect("a key"),
            "rule:@spam:example.org"
        );
        assert!(matches!(
            rule_key("@sp*m:example.org"),
            Err(PolicyError::Glob)
        ));
        assert!(matches!(
            rule_key("@sp?m:example.org"),
            Err(PolicyError::Glob)
        ));
        let long = format!("@{}:example.org", "a".repeat(260));
        assert!(matches!(rule_key(&long), Err(PolicyError::TooLong)));
    }

    fn rule(kind: &str, key: &str, entity: &str, recommendation: &str) -> Value {
        json!({
            "type": kind,
            "state_key": key,
            "content": {"entity": entity, "recommendation": recommendation, "reason": "spam"}
        })
    }

    #[test]
    fn rule_matches_exact_user_ban() {
        let events = [
            rule(
                "m.policy.rule.user",
                "rule:@spam:example.org",
                "@spam:example.org",
                "m.ban",
            ),
            rule(
                "m.policy.rule.user",
                "_spam:example.org",
                "@spam:example.org",
                "org.matrix.mjolnir.ban",
            ),
            rule(
                "m.policy.rule.user",
                "rule:@other:example.org",
                "@other:example.org",
                "m.ban",
            ),
            rule("m.policy.rule.user", "glob", "@spam*:example.org", "m.ban"),
            rule(
                "m.policy.rule.user",
                "takedown",
                "@spam:example.org",
                "m.takedown",
            ),
        ];
        assert_eq!(
            matching(&events, "@spam:example.org"),
            [
                FoundRule {
                    event_type: "m.policy.rule.user".to_owned(),
                    state_key: "rule:@spam:example.org".to_owned()
                },
                FoundRule {
                    event_type: "m.policy.rule.user".to_owned(),
                    state_key: "_spam:example.org".to_owned()
                },
            ]
        );
    }

    #[test]
    fn invite_hits_match_user_server() {
        let events = [
            rule("m.policy.rule.user", "a", "@spam:example.org", "m.ban"),
            rule(
                "org.matrix.mjolnir.rule.user",
                "b",
                "@*:example.org",
                "org.matrix.mjolnir.ban",
            ),
            rule("m.policy.rule.server", "c", "example.org", "m.ban"),
            rule("m.room.rule.server", "d", "*.other", "m.ban"),
            rule("m.policy.rule.user", "e", "@spam:example.org", "m.takedown"),
            json!({"type": "m.policy.rule.user", "state_key": "g", "content": {}}),
        ];
        let hits = hits_in(&events, "@spam:example.org", "example.org");
        let kinds: Vec<RuleMatch> = hits.iter().map(|(_, kind, _)| *kind).collect();
        assert_eq!(
            kinds,
            [RuleMatch::Exact, RuleMatch::Glob, RuleMatch::Server]
        );
        assert_eq!(hits[0].2.as_deref(), Some("spam"));
        assert!(hits_in(&events, "@alice:good", "good").is_empty());
    }

    #[test]
    fn room_rules_match_rooms_only() {
        let aliases = vec!["#spam:bad.org".to_owned()];
        let events = [
            rule("m.policy.rule.room", "a", "!r:example.org", "m.ban"),
            rule(
                "org.matrix.mjolnir.rule.room",
                "b",
                "#spam*",
                "org.matrix.mjolnir.ban",
            ),
            rule("m.policy.rule.server", "c", "bad.org", "m.ban"),
            rule("m.policy.rule.room", "d", "!r:example.org", "m.takedown"),
            rule("m.policy.rule.user", "e", "!r:example.org", "m.ban"),
            rule("m.policy.rule.room", "f", "*", "m.ban"),
            json!({"type": "m.policy.rule.room", "state_key": "g", "content": {}}),
        ];
        let hits = room_hits_in(&events, "!r:example.org", &aliases);
        let kinds: Vec<RuleMatch> = hits.iter().map(|(_, kind, _)| *kind).collect();
        assert_eq!(
            kinds,
            [RuleMatch::Exact, RuleMatch::Glob, RuleMatch::Server]
        );
        assert_eq!(hits[0].2.as_deref(), Some("spam"));
        assert!(room_hits_in(&events, "!other:good.org", &[]).is_empty());
    }

    #[test]
    fn room_rule_no_person_hit() {
        let events = [rule(
            "m.policy.rule.room",
            "f",
            "@spam:example.org",
            "m.ban",
        )];
        assert!(hits_in(&events, "@spam:example.org", "example.org").is_empty());
    }

    #[test]
    fn removed_or_broken_rule_inert() {
        let events = [
            json!({"type": "m.policy.rule.user", "state_key": "rule:@spam:example.org", "content": {}}),
            json!({"type": "m.policy.rule.user", "content": {"entity": "@spam:example.org", "recommendation": "m.ban"}}),
        ];
        assert!(matching(&events, "@spam:example.org").is_empty());
    }

    #[test]
    fn key_limit_exact_then_over() {
        let room = KEY_LIMIT - "rule:".len();
        let at_limit = "a".repeat(room);
        assert_eq!(rule_key(&at_limit).expect("a key").len(), KEY_LIMIT);
        let over = "a".repeat(room + 1);
        assert!(matches!(rule_key(&over), Err(PolicyError::TooLong)));
        // The limit counts bytes, and "é" is two.
        let wide = format!("{}é", "a".repeat(room - 1));
        assert!(matches!(rule_key(&wide), Err(PolicyError::TooLong)));
    }
}

#[cfg(test)]
mod sdk_tests {
    use matrix_sdk::ruma::events::StateEventType;
    use matrix_sdk::ruma::{owned_event_id, room_id, user_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;
    use serde_json::json;
    use wiremock::matchers::{body_json, method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;

    #[async_test]
    async fn test_ban_rule_sent_under_key() {
        let server = MatrixMockServer::new().await;
        let list =
            crate::test_support::mock_joined_room(&server, room_id!("!list:localhost")).await;
        server
            .mock_room_send_state()
            .for_type(StateEventType::PolicyRuleUser)
            .for_key("rule:@spam:localhost".to_owned())
            .body_matches_partial_json(json!({
                "entity": "@spam:localhost",
                "recommendation": "m.ban",
                "reason": "scams"
            }))
            .ok(owned_event_id!("$rule"))
            .mock_once()
            .mount()
            .await;

        add_user_ban_rule(&list, user_id!("@spam:localhost"), "scams")
            .await
            .expect("the rule goes out");
    }

    #[async_test]
    async fn test_rule_removed_with_empty_content() {
        let server = MatrixMockServer::new().await;
        let list =
            crate::test_support::mock_joined_room(&server, room_id!("!list:localhost")).await;
        Mock::given(method("GET"))
            .and(path_regex(r"/rooms/.*/state$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {
                    "type": "m.policy.rule.user",
                    "state_key": "rule:@spam:localhost",
                    "sender": "@mod:localhost",
                    "event_id": "$a",
                    "origin_server_ts": 1,
                    "content": {"entity": "@spam:localhost", "recommendation": "m.ban", "reason": "x"}
                },
                {
                    "type": "m.room.name",
                    "state_key": "",
                    "sender": "@mod:localhost",
                    "event_id": "$b",
                    "origin_server_ts": 1,
                    "content": {"name": "Ban list"}
                }
            ])))
            .mount(server.server())
            .await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"/state/m\.policy\.rule\.user/rule:@spam:localhost",
            ))
            .and(body_json(json!({})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"event_id": "$gone"})))
            .expect(1)
            .mount(server.server())
            .await;

        let found = find_user_rules(&list, user_id!("@spam:localhost"))
            .await
            .expect("the state reads");
        assert_eq!(found.len(), 1);
        remove_rule(&list, &found[0]).await.expect("the rule goes");
    }

    async fn list(server: &MatrixMockServer) -> Room {
        let client = server.client_builder().build().await;
        server
            .sync_joined_room(&client, room_id!("!list:localhost"))
            .await
    }

    fn refusal() -> ResponseTemplate {
        ResponseTemplate::new(403).set_body_json(json!({
            "errcode": "M_FORBIDDEN",
            "error": "You are not in this room"
        }))
    }

    fn user_rule(kind: &str, key: &str, entity: &str) -> Value {
        json!({
            "type": kind,
            "state_key": key,
            "sender": "@mod:localhost",
            "event_id": format!("${key}"),
            "origin_server_ts": 1,
            "content": {"entity": entity, "recommendation": "m.ban", "reason": "x"}
        })
    }

    #[async_test]
    async fn test_refused_state_read_is_error() {
        let server = MatrixMockServer::new().await;
        let list = list(&server).await;
        Mock::given(method("GET"))
            .and(path_regex(r"/rooms/.*/state$"))
            .respond_with(refusal())
            .mount(server.server())
            .await;

        let found = find_user_rules(&list, user_id!("@spam:localhost")).await;
        assert!(
            matches!(found, Err(PolicyError::Http(_))),
            "refusal is an error: {found:?}"
        );
    }

    #[async_test]
    async fn test_refused_rule_write_is_error() {
        let server = MatrixMockServer::new().await;
        let list = list(&server).await;
        server
            .mock_room_send_state()
            .for_type(StateEventType::PolicyRuleUser)
            .respond_with(refusal())
            .mount()
            .await;

        let written = add_user_ban_rule(&list, user_id!("@spam:localhost"), "scams").await;
        assert!(matches!(written, Err(PolicyError::Sdk(_))), "{written:?}");
    }

    #[async_test]
    async fn test_user_rules_removed_glob_stays() {
        let server = MatrixMockServer::new().await;
        let list = list(&server).await;
        Mock::given(method("GET"))
            .and(path_regex(r"/rooms/.*/state$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                user_rule(
                    "m.policy.rule.user",
                    "rule:@spam:localhost",
                    "@spam:localhost"
                ),
                user_rule("org.matrix.mjolnir.rule.user", "old", "@spam:localhost"),
                user_rule("m.policy.rule.user", "glob", "@spam*:localhost"),
            ])))
            .mount(server.server())
            .await;
        for route in [
            r"/state/m\.policy\.rule\.user/rule:@spam:localhost$",
            r"/state/org\.matrix\.mjolnir\.rule\.user/old$",
        ] {
            Mock::given(method("PUT"))
                .and(path_regex(route))
                .and(body_json(json!({})))
                .respond_with(
                    ResponseTemplate::new(200).set_body_json(json!({"event_id": "$gone"})),
                )
                .expect(1)
                .mount(server.server())
                .await;
        }
        Mock::given(method("PUT"))
            .and(path_regex(r"/state/m\.policy\.rule\.user/glob$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"event_id": "$no"})))
            .expect(0)
            .mount(server.server())
            .await;

        let found = find_user_rules(&list, user_id!("@spam:localhost"))
            .await
            .expect("the state reads");
        assert_eq!(found.len(), 2);
        for rule in &found {
            remove_rule(&list, rule).await.expect("the rule goes");
        }
    }
}
