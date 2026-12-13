//! The ban bot of one room. It names the bot, where its commands go and the default command text.
//! It is stored device-local in gsettings, beside `src/settings/room_look.rs`, and holds no secret.

use serde::{Deserialize, Serialize};

use super::template::{self, BotAction, Preset, TemplateError, Values};

/// The settings of one room. A missing field reads as empty and an unknown one is ignored.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct BotConfig {
    /// Send Bot Ban is on for this room. Off keeps the other fields, but no menu offers the ban.
    pub enabled: bool,
    pub preset: String,
    pub custom: String,
    /// The user's unban command. Empty means the custom bot offers no unban.
    pub custom_unban: String,
    /// The user's kick command. Empty means the custom bot offers no kick.
    pub custom_kick: String,
    pub bot_room: String,
    /// The ban list, as the bot names it. Empty means the bot chooses.
    pub list: String,
    pub reason: String,
    /// The bot's user ID. A power-level change that weakens it asks first, and an empty ID skips
    /// the check.
    pub bot_account: String,
    /// The ban list room the bot watches, by ID or alias. Add to Ban List writes a rule there.
    /// Empty means no menu offers it.
    pub list_room: String,
}

impl BotConfig {
    pub(crate) fn preset(&self) -> Preset {
        Preset::from_key(&self.preset).unwrap_or_default()
    }

    pub(crate) fn is_set_up(&self) -> bool {
        !self.bot_room.trim().is_empty()
    }

    fn custom_for(&self, action: BotAction) -> &str {
        match action {
            BotAction::Ban => &self.custom,
            BotAction::Unban => &self.custom_unban,
            BotAction::Kick => &self.custom_kick,
        }
    }

    pub(crate) fn template(&self, action: BotAction) -> Result<String, TemplateError> {
        if let Some(preset) = self.preset().template(action) {
            return Ok(preset.to_owned());
        }
        let custom = self.custom_for(action);
        template::validate(custom)?;
        Ok(custom.trim().to_owned())
    }

    pub(crate) fn has_list(&self) -> bool {
        !self.list_room.trim().is_empty()
    }

    pub(crate) fn account(&self) -> Option<matrix_sdk::ruma::OwnedUserId> {
        matrix_sdk::ruma::OwnedUserId::try_from(self.bot_account.trim()).ok()
    }

    pub(crate) fn offers(&self, action: BotAction) -> bool {
        self.template(action).is_ok()
    }

    pub(crate) fn command(
        &self,
        action: BotAction,
        user: &str,
        reason: &str,
        room: &str,
    ) -> Result<String, TemplateError> {
        let template = self.template(action)?;
        if !template::is_single_user(user) {
            return Err(TemplateError::UnsafeUser);
        }
        let values = Values {
            user,
            list: self.list.trim(),
            reason: reason.trim(),
            room,
        };
        if template::reason_takes_the_list(&template, &values) {
            return Err(TemplateError::NoList);
        }
        Ok(template::render(&template, &values))
    }
}

const EXAMPLE_USER: &str = "@spammer:example.org";
const EXAMPLE_REASON: &str = "spam";

impl BotConfig {
    pub(crate) fn preview(&self, action: BotAction) -> Result<String, TemplateError> {
        let reason = if self.reason.trim().is_empty() {
            EXAMPLE_REASON
        } else {
            &self.reason
        };
        // With no list, a ban with a reason isn't sent, so the example has none.
        let reason = if self.list.trim().is_empty() {
            ""
        } else {
            reason
        };
        self.command(action, EXAMPLE_USER, reason, "!room:example.org")
    }
}

pub(crate) fn load(room_id: &str) -> Option<BotConfig> {
    decode(&crate::settings::room_bot_ban(room_id)?)
}

pub(crate) fn all() -> Vec<(String, BotConfig)> {
    crate::settings::room_bot_bans()
        .into_iter()
        .filter_map(|(room, text)| Some((room, decode(&text)?)))
        .collect()
}

pub(crate) fn save(room_id: &str, config: &BotConfig) {
    crate::settings::set_room_bot_ban(room_id, Some(&encode(config)));
}

pub(crate) fn clear(room_id: &str) {
    crate::settings::set_room_bot_ban(room_id, None);
}

fn encode(config: &BotConfig) -> String {
    serde_json::to_string(config).unwrap_or_default()
}

fn decode(text: &str) -> Option<BotConfig> {
    serde_json::from_str(text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(preset: &str) -> BotConfig {
        BotConfig {
            preset: preset.to_owned(),
            bot_room: "#spambot:example.org".to_owned(),
            list: "spam".to_owned(),
            ..BotConfig::default()
        }
    }

    #[test]
    fn config_round_trips_through_encode() {
        let mut written = config("mjolnir");
        written.reason = "scams".to_owned();
        assert_eq!(decode(&encode(&written)), Some(written));
    }

    #[test]
    fn value_with_extra_fields_loads() {
        let later = r#"{"preset":"plain","bot_room":"!a:b","from_a_later_version":1}"#;
        let read = decode(later).expect("loads");
        assert_eq!(read.preset(), Preset::Plain);
        assert_eq!(read.bot_room, "!a:b");
        assert_eq!(read.list, "");
    }

    #[test]
    fn non_config_text_decodes_none() {
        assert_eq!(decode(""), None);
        assert_eq!(decode("not json"), None);
        assert_eq!(decode("[1,2]"), None);
    }

    #[test]
    fn preview_uses_example_user_reason() {
        let mut held = config("draupnir");
        assert_eq!(
            held.preview(BotAction::Ban).as_deref(),
            Ok("!draupnir ban @spammer:example.org spam spam")
        );
        held.reason = "scams".to_owned();
        assert_eq!(
            held.preview(BotAction::Ban).as_deref(),
            Ok("!draupnir ban @spammer:example.org spam scams")
        );
        held.preset = "custom".to_owned();
        assert_eq!(held.preview(BotAction::Ban), Err(TemplateError::Empty));
    }

    #[test]
    fn unknown_preset_reads_as_first() {
        assert_eq!(config("no-such-bot").preset(), Preset::Draupnir);
        assert_eq!(BotConfig::default().preset(), Preset::Draupnir);
    }

    #[test]
    fn config_is_off_until_enabled() {
        assert!(!BotConfig::default().enabled);
        assert!(!config("draupnir").enabled);
        let old = r#"{"preset":"plain","bot_room":"!a:b"}"#;
        assert!(!decode(old).expect("loads").enabled);
        let on = BotConfig {
            enabled: true,
            ..config("draupnir")
        };
        assert_eq!(decode(&encode(&on)), Some(on));
    }

    #[test]
    fn set_up_needs_bot_room() {
        assert!(config("draupnir").is_set_up());
        assert!(!BotConfig::default().is_set_up());
        let blank = BotConfig {
            bot_room: "   ".to_owned(),
            ..BotConfig::default()
        };
        assert!(!blank.is_set_up());
    }

    #[test]
    fn preset_makes_its_bot_command() {
        let command = config("draupnir")
            .command(
                BotAction::Ban,
                "@spam:example.org",
                "scams",
                "!room:example.org",
            )
            .expect("a command");
        assert_eq!(command, "!draupnir ban @spam:example.org spam scams");
    }

    #[test]
    fn custom_command_is_checked() {
        let mut custom = config("custom");
        assert_eq!(custom.template(BotAction::Ban), Err(TemplateError::Empty));
        custom.custom = "!mod ban {user} {reason}".to_owned();
        assert_eq!(
            custom
                .command(BotAction::Ban, "@a:b", "spam", "!r:b")
                .as_deref(),
            Ok("!mod ban @a:b spam")
        );
        custom.custom = "!mod ban".to_owned();
        assert_eq!(custom.template(BotAction::Ban), Err(TemplateError::NoUser));
    }

    #[test]
    fn preset_ignores_custom_text() {
        let mut held = config("plain");
        held.custom = "not even a template {".to_owned();
        assert_eq!(
            held.template(BotAction::Ban).as_deref(),
            Ok("!ban {user} {list} {reason}")
        );
    }

    #[test]
    fn custom_bot_offers_user_text() {
        let mut custom = config("custom");
        custom.custom = "!mod ban {user}".to_owned();
        assert!(custom.offers(BotAction::Ban));
        assert!(!custom.offers(BotAction::Unban));
        assert!(!custom.offers(BotAction::Kick));
        custom.custom_kick = "!mod kick {user} {reason}".to_owned();
        assert!(custom.offers(BotAction::Kick));
        assert_eq!(
            custom
                .command(BotAction::Kick, "@a:b", "spam", "!r:b")
                .as_deref(),
            Ok("!mod kick @a:b spam")
        );
        assert!(config("mjolnir").offers(BotAction::Unban));
    }

    #[test]
    fn old_config_loads_without_unban() {
        let old = r#"{"enabled":true,"preset":"custom","custom":"!x {user}","bot_room":"!a:b"}"#;
        let read = decode(old).expect("loads");
        assert_eq!(read.custom_unban, "");
        assert!(read.offers(BotAction::Ban));
        assert!(!read.offers(BotAction::Unban));
    }

    #[test]
    fn bot_account_needs_matrix_id() {
        let mut held = config("draupnir");
        assert_eq!(held.account(), None);
        held.bot_account = " @draupnir:example.org ".to_owned();
        assert_eq!(
            held.account().map(|id| id.to_string()).as_deref(),
            Some("@draupnir:example.org")
        );
        held.bot_account = "draupnir".to_owned();
        assert_eq!(held.account(), None);
    }
}
