//! An `Override` push rule per room keyword. [`apply`] writes the mode first and the keywords
//! second, as a mode change deletes all of a room's rules. A removal only turns its rule off.

use matrix_sdk::notification_settings::NotificationSettings;
use matrix_sdk::ruma::push::{
    Action, EventMatchConditionData, HighlightTweakValue, PushCondition, RuleKind, Ruleset,
    SoundTweakValue, Tweak,
};
use matrix_sdk::ruma::RoomId;
use matrix_sdk::Room;

use super::room_settings::{NotifMode, RoomSettingsError};

// The leading `!` keeps these rules out of the Server Rules list (`server_rules::rules_of`).
fn prefix() -> String {
    format!("!{}.keyword.", crate::config::APP_ID)
}

// Serializes a room's rule writes so mode and keyword changes can't overwrite each other.
static RULES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub(super) async fn one_at_a_time() -> tokio::sync::MutexGuard<'static, ()> {
    RULES.lock().await
}

fn rules_of_room<'a>(
    ruleset: &'a Ruleset,
    room_id: &'a RoomId,
) -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
    let prefix = prefix();
    ruleset
        .override_
        .iter()
        .filter(move |rule| rule.enabled && rule.rule_id.starts_with(&prefix))
        .filter(move |rule| {
            rule.conditions.iter().any(|condition| {
                matches!(condition, PushCondition::EventMatch(data)
                    if data.key == "room_id" && data.pattern == room_id.as_str())
            })
        })
        .filter_map(|rule| {
            rule.conditions
                .iter()
                .find_map(|condition| match condition {
                    PushCondition::EventMatch(data) if data.key == "content.body" => {
                        Some((rule.rule_id.as_str(), data.pattern.as_str()))
                    }
                    _ => None,
                })
        })
}

/// Sorted and deduplicated.
pub(crate) fn of_room(ruleset: &Ruleset, room_id: &RoomId) -> Vec<String> {
    let mut found: Vec<String> = rules_of_room(ruleset, room_id)
        .map(|(_, keyword)| keyword.to_owned())
        .collect();
    found.sort();
    found.dedup();
    found
}

// Servers match `content.body` on word boundaries, like an account keyword.
fn conditions(room_id: &RoomId, keyword: &str) -> Vec<PushCondition> {
    vec![
        PushCondition::EventMatch(EventMatchConditionData::new(
            "room_id".to_owned(),
            room_id.to_string(),
        )),
        PushCondition::EventMatch(EventMatchConditionData::new(
            "content.body".to_owned(),
            keyword.to_owned(),
        )),
    ]
}

// A muted room's keyword notifies nobody. Mute wins whatever the order of the rules.
fn actions(mode: NotifMode) -> Vec<Action> {
    if mode == NotifMode::Mute {
        return Vec::new();
    }
    vec![
        Action::Notify,
        Action::SetTweak(Tweak::Sound(SoundTweakValue::Default)),
        Action::SetTweak(Tweak::Highlight(HighlightTweakValue::Yes)),
    ]
}

/// Applies `add` and `remove`. The result is trimmed, sorted and free of repeats and blanks.
pub(crate) fn changed(
    mut keywords: Vec<String>,
    add: Option<&str>,
    remove: Option<&str>,
) -> Vec<String> {
    if let Some(word) = add.map(str::trim).filter(|word| !word.is_empty()) {
        keywords.push(word.to_owned());
    }
    if let Some(word) = remove {
        keywords.retain(|kept| kept != word);
    }
    keywords.sort();
    keywords.dedup();
    keywords
}

/// Writes `mode`, then `keywords` again: a mode change deletes their rules, so pass all of the
/// room's keywords. An unchanged mode writes nothing. The caller holds [`one_at_a_time`].
pub(crate) async fn apply(
    settings: &NotificationSettings,
    room_id: &RoomId,
    mode: NotifMode,
    keywords: &[String],
) -> Result<(), RoomSettingsError> {
    let wanted = mode.to_sdk();
    // The keywords already carry the actions of an unchanged mode.
    if settings
        .get_user_defined_room_notification_mode(room_id)
        .await
        == wanted
    {
        return Ok(());
    }
    // A new mode deletes the room's other rules itself.
    match wanted {
        Some(wanted) => settings.set_room_notification_mode(room_id, wanted).await?,
        None => settings.delete_user_defined_room_rules(room_id).await?,
    }
    for keyword in keywords {
        create(settings, room_id, keyword, mode).await?;
    }
    Ok(())
}

async fn create(
    settings: &NotificationSettings,
    room_id: &RoomId,
    keyword: &str,
    mode: NotifMode,
) -> Result<(), RoomSettingsError> {
    let id = format!("{}{}", prefix(), matrix_sdk::ruma::TransactionId::new());
    settings
        .create_custom_conditional_push_rule(
            id,
            RuleKind::Override,
            actions(mode),
            conditions(room_id, keyword),
        )
        .await?;
    Ok(())
}

pub(crate) async fn room_keywords(room: &Room) -> Vec<String> {
    let settings = super::notification_rules::settings(&room.client()).await;
    of_room(&settings.ruleset().await, room.room_id())
}

pub(crate) async fn change_room_keyword(
    room: &Room,
    add: Option<&str>,
    remove: Option<&str>,
) -> Result<Vec<String>, RoomSettingsError> {
    let _alone = one_at_a_time().await;
    let settings = super::notification_rules::settings(&room.client()).await;
    let before = of_room(&settings.ruleset().await, room.room_id());
    let after = changed(before.clone(), add, remove);
    if after != before {
        if let Some(word) = remove {
            let ruleset = settings.ruleset().await;
            let ids: Vec<String> = rules_of_room(&ruleset, room.room_id())
                .filter(|(_, keyword)| *keyword == word)
                .map(|(id, _)| id.to_owned())
                .collect();
            for id in ids {
                settings
                    .set_push_rule_enabled(RuleKind::Override, &id, false)
                    .await?;
            }
        }
        if let Some(word) = add.map(str::trim).filter(|word| !word.is_empty()) {
            let mode = super::room_settings::room_notif_mode(room).await;
            create(&settings, room.room_id(), word, mode).await?;
        }
    }
    Ok(of_room(&settings.ruleset().await, room.room_id()))
}

#[cfg(test)]
#[path = "room_keywords_tests.rs"]
mod tests;
