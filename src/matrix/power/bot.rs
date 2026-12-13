//! A moderation bot (Draupnir, Mjolnir) needs to ban, redact and edit the server ACL in a room.
//! A bot that loses one of these powers stops that work and says so only in its own room.

use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevels;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::UserId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BotNeeds {
    pub ban: bool,
    pub redact: bool,
    pub server_acl: bool,
}

impl BotNeeds {
    pub(crate) fn loses_to(self, after: Self) -> bool {
        (self.ban && !after.ban)
            || (self.redact && !after.redact)
            || (self.server_acl && !after.server_acl)
    }
}

pub(crate) fn bot_needs(levels: &RoomPowerLevels, bot: &UserId) -> BotNeeds {
    BotNeeds {
        ban: levels.user_can_ban(bot),
        redact: levels.user_can_redact_event_of_other(bot),
        server_acl: levels.user_can_send_state(bot, StateEventType::RoomServerAcl),
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::room::power_levels::{
        RoomPowerLevelsEventContent, RoomPowerLevelsSource,
    };
    use matrix_sdk::ruma::room_version_rules::AuthorizationRules;
    use matrix_sdk::ruma::{int, owned_user_id, user_id, Int};

    use super::*;

    fn levels(bot: Int) -> RoomPowerLevels {
        let mut content = RoomPowerLevelsEventContent::new(&AuthorizationRules::V11);
        content
            .users
            .insert(owned_user_id!("@bot:example.org"), bot);
        content
            .events
            .insert(StateEventType::RoomServerAcl.into(), int!(100));
        RoomPowerLevels::new(
            RoomPowerLevelsSource::Original(content),
            &AuthorizationRules::V11,
            Vec::new(),
        )
    }

    #[test]
    fn bot_at_100_has_powers() {
        let needs = bot_needs(&levels(int!(100)), user_id!("@bot:example.org"));
        assert_eq!(
            needs,
            BotNeeds {
                ban: true,
                redact: true,
                server_acl: true
            }
        );
    }

    #[test]
    fn bot_at_50_misses_powers() {
        let needs = bot_needs(&levels(int!(50)), user_id!("@bot:example.org"));
        assert!(needs.ban && needs.redact && !needs.server_acl);
    }

    #[test]
    fn loss_is_power_that_goes() {
        let full = bot_needs(&levels(int!(100)), user_id!("@bot:example.org"));
        let half = bot_needs(&levels(int!(50)), user_id!("@bot:example.org"));
        assert!(full.loses_to(half));
        assert!(!half.loses_to(full), "gain is no loss");
        assert!(!half.loses_to(half));
    }
}
