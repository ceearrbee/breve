//! The account's push rules for Server Rules, minus single-room rules and keywords.
//! The spec lets a client change a default rule's actions but not its conditions.

use matrix_sdk::ruma::push::{
    Action, AnyPushRuleRef, HighlightTweakValue, RuleKind, Ruleset, SoundTweakValue, Tweak,
};
use matrix_sdk::Client;

use crate::domain::error_text::Failure;

#[derive(Clone, Debug)]
pub(crate) struct ServerRule {
    pub(crate) kind: RuleKind,
    pub(crate) id: String,
    pub(crate) enabled: bool,
    pub(crate) actions: RuleActions,
    /// A write keeps the sound name (a call rule rings) and any action the switches don't show.
    pub(crate) held: Vec<Action>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RuleActions {
    pub(crate) notify: bool,
    pub(crate) sound: bool,
    pub(crate) highlight: bool,
}

impl RuleActions {
    pub(crate) fn of(actions: &[Action]) -> Self {
        Self {
            notify: actions.iter().any(Action::should_notify),
            sound: actions.iter().any(|action| action.sound().is_some()),
            highlight: actions.iter().any(Action::is_highlight),
        }
    }

    /// The switches as [`Self::actions`] writes them, where no notification turns the other two
    /// off.
    pub(crate) fn written(self) -> Self {
        if self.notify {
            self
        } else {
            Self::default()
        }
    }

    /// Without notify there is no action: sound and highlight need it.
    pub(crate) fn actions(self, held: &[Action]) -> Vec<Action> {
        if !self.notify {
            return Vec::new();
        }
        let mut actions = vec![Action::Notify];
        if self.sound {
            let sound = held
                .iter()
                .find_map(Action::sound)
                .map_or(SoundTweakValue::Default, |sound| {
                    SoundTweakValue::from(sound.as_str())
                });
            actions.push(Action::SetTweak(Tweak::Sound(sound)));
        }
        if self.highlight {
            actions.push(Action::SetTweak(Tweak::Highlight(HighlightTweakValue::Yes)));
        }
        actions.extend(held.iter().filter(|action| !shown(action)).cloned());
        actions
    }
}

// Whether a switch controls `action`. A write sets it from the switch.
fn shown(action: &Action) -> bool {
    action.should_notify()
        || action.sound().is_some()
        || matches!(action, Action::SetTweak(Tweak::Highlight(_)))
}

// Default rules that keep events quiet. Their switch is all they have.
const QUIET_RULES: [&str; 6] = [
    ".m.rule.master",
    ".m.rule.suppress_notices",
    ".m.rule.member_event",
    ".m.rule.reaction",
    ".m.rule.room.server_acl",
    ".m.rule.suppress_edits",
];

pub(crate) fn has_actions(id: &str) -> bool {
    !QUIET_RULES.contains(&id)
}

/// Skips single-room rules (an ID that is a room ID) and keyword rules.
pub(crate) fn rules_of(ruleset: &Ruleset) -> Vec<ServerRule> {
    ruleset
        .iter()
        .filter_map(|rule| {
            let id = rule.rule_id();
            let kind = match rule {
                AnyPushRuleRef::Override(_) => RuleKind::Override,
                AnyPushRuleRef::Underride(_) => RuleKind::Underride,
                // A keyword has its own group, while a predefined content rule is listed.
                AnyPushRuleRef::Content(_) if id.starts_with('.') => RuleKind::Content,
                // The rule of one room or one person, and kinds Breve does not show.
                _ => return None,
            };
            (!id.starts_with('!')).then(|| ServerRule {
                kind,
                id: id.to_owned(),
                enabled: rule.enabled(),
                actions: RuleActions::of(rule.actions()),
                held: rule.actions().to_vec(),
            })
        })
        .collect()
}

pub(crate) async fn server_rules(client: &Client) -> Vec<ServerRule> {
    let settings = crate::matrix::notification_rules::settings(client).await;
    rules_of(&settings.ruleset().await)
}

/// The SDK call also switches the legacy mention rules beside `.m.rule.is_user_mention`.
pub(crate) async fn set_server_rule(
    client: &Client,
    rule: &ServerRule,
    enabled: bool,
) -> Result<(), Failure> {
    use matrix_sdk::ruma::api::client::push::set_pushrule_enabled;
    let request =
        set_pushrule_enabled::v3::Request::new(rule.kind.clone(), rule.id.clone(), enabled);
    client
        .send(request)
        .with_request_config(matrix_sdk::config::RequestConfig::short_retry())
        .await
        .map(|_| ())
        .map_err(Failure::from)
}

/// The SDK has a call for underride rules only.
pub(crate) async fn set_rule_actions(
    client: &Client,
    rule: &ServerRule,
    wanted: RuleActions,
) -> Result<(), Failure> {
    use matrix_sdk::ruma::api::client::push::set_pushrule_actions;
    let request = set_pushrule_actions::v3::Request::new(
        rule.kind.clone(),
        rule.id.clone(),
        wanted.actions(&rule.held),
    );
    // Short retry: the row waits for the answer.
    client
        .send(request)
        .with_request_config(matrix_sdk::config::RequestConfig::short_retry())
        .await
        .map(|_| ())
        .map_err(Failure::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::ruma::push::{
        EventMatchConditionData, NewConditionalPushRule, NewPushRule, PushCondition,
    };
    use matrix_sdk::ruma::{owned_room_id, user_id};

    // With no notification the rule has no action, so sound and highlight read off.
    #[test]
    fn written_switches_match_written_actions() {
        for bits in 0..8_u8 {
            let wanted = RuleActions {
                notify: bits & 1 != 0,
                sound: bits & 2 != 0,
                highlight: bits & 4 != 0,
            };
            assert_eq!(wanted.written(), RuleActions::of(&wanted.actions(&[])));
        }
    }

    fn defaults() -> Ruleset {
        Ruleset::server_default(user_id!("@me:example.org"))
    }

    #[test]
    fn master_rule_first_disabled() {
        let rules = rules_of(&defaults());
        let first = rules.first().expect("a rule");
        assert_eq!(first.id, ".m.rule.master");
        assert!(!first.enabled);
        assert!(rules
            .iter()
            .any(|rule| rule.id == ".m.rule.is_user_mention"));
        assert!(rules.iter().any(|rule| rule.kind == RuleKind::Underride));
    }

    #[test]
    fn room_keyword_rules_not_listed() {
        let mut ruleset = defaults();
        let room = owned_room_id!("!quiet:example.org");
        ruleset
            .insert(
                NewPushRule::Override(NewConditionalPushRule::new(
                    room.to_string(),
                    vec![PushCondition::EventMatch(EventMatchConditionData::new(
                        "room_id".to_owned(),
                        room.to_string(),
                    ))],
                    vec![],
                )),
                None,
                None,
            )
            .expect("an override");
        ruleset
            .insert(
                NewPushRule::Content(matrix_sdk::ruma::push::NewPatternedPushRule::new(
                    "breve".to_owned(),
                    "breve".to_owned(),
                    vec![],
                )),
                None,
                None,
            )
            .expect("a keyword");
        let rules = rules_of(&ruleset);
        assert!(rules.iter().all(|rule| !rule.id.starts_with('!')));
        assert!(rules.iter().all(|rule| rule.id != "breve"));
    }

    #[test]
    fn default_actions_read_as_switches() {
        let rules = rules_of(&defaults());
        let find = |id: &str| rules.iter().find(|rule| rule.id == id).expect(id).clone();
        let mention = find(".m.rule.is_user_mention");
        assert_eq!(
            mention.actions,
            RuleActions {
                notify: true,
                sound: true,
                highlight: true
            }
        );
        let call = find(".m.rule.call");
        assert_eq!(
            call.held
                .iter()
                .find_map(Action::sound)
                .map(|s| s.as_str().to_owned()),
            Some("ring".to_owned())
        );
        assert!(!has_actions(".m.rule.master"));
        assert!(has_actions(".m.rule.message"));
    }

    #[test]
    fn rule_actions_retain_sound_name() {
        let all = RuleActions {
            notify: true,
            sound: true,
            highlight: true,
        };
        let ring = [Action::SetTweak(Tweak::Sound(SoundTweakValue::from(
            "ring",
        )))];
        let written = all.actions(&ring);
        assert_eq!(RuleActions::of(&written), all);
        let sound = written.iter().find_map(Action::sound).expect("a sound");
        assert_eq!(sound.as_str(), "ring");
        let quiet = RuleActions {
            notify: false,
            sound: true,
            highlight: true,
        };
        assert!(quiet.actions(&[]).is_empty());
        let plain = RuleActions {
            notify: true,
            ..RuleActions::default()
        };
        let written = serde_json::to_value(plain.actions(&[])).expect("json");
        assert_eq!(written, serde_json::json!(["notify"]));
        assert_eq!(RuleActions::of(&all.actions(&[])), all);
    }

    #[test]
    fn unknown_tweak_survives_write() {
        let held: Vec<Action> = serde_json::from_value(serde_json::json!([
            "notify",
            {"set_tweak": "org.example.colour", "value": "red"}
        ]))
        .expect("actions");
        let wanted = RuleActions {
            notify: true,
            highlight: true,
            ..RuleActions::default()
        };
        let written = serde_json::to_value(wanted.actions(&held)).expect("json");
        assert_eq!(
            written,
            serde_json::json!([
                "notify",
                {"set_tweak": "highlight"},
                {"set_tweak": "org.example.colour", "value": "red"}
            ])
        );
    }

    #[matrix_sdk_test::async_test]
    async fn test_switch_writes_one_rule() {
        use wiremock::matchers::{method, path, path_regex};
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        wiremock::Mock::given(method("PUT"))
            .and(path(
                "/_matrix/client/v3/pushrules/global/override/.m.rule.is_user_mention/enabled",
            ))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(1)
            .with_priority(1)
            .mount(server.server())
            .await;
        wiremock::Mock::given(method("PUT"))
            .and(path_regex("/enabled$"))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(0)
            .with_priority(2)
            .mount(server.server())
            .await;
        let rule = rules_of(&defaults())
            .into_iter()
            .find(|rule| rule.id == ".m.rule.is_user_mention")
            .expect("the mention rule");
        set_server_rule(&client, &rule, false)
            .await
            .expect("written");
    }

    #[matrix_sdk_test::async_test]
    async fn test_actions_go_to_rule() {
        use wiremock::matchers::{body_json, method, path};
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        wiremock::Mock::given(method("PUT"))
            .and(path(
                "/_matrix/client/v3/pushrules/global/override/.m.rule.is_user_mention/actions",
            ))
            .and(body_json(serde_json::json!({ "actions": ["notify"] })))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(1)
            .mount(server.server())
            .await;
        let rule = ServerRule {
            kind: RuleKind::Override,
            id: ".m.rule.is_user_mention".to_owned(),
            enabled: true,
            actions: RuleActions::default(),
            held: Vec::new(),
        };
        let wanted = RuleActions {
            notify: true,
            ..RuleActions::default()
        };
        set_rule_actions(&client, &rule, wanted)
            .await
            .expect("written");
    }
}
