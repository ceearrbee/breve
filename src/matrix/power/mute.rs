//! The protocol has no mute, so Breve mutes through power levels. A muted user is below every
//! `SPOKEN` type. `SPOKEN` is explicit, as `events` can hold state types ruma can't tell apart.

use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevels;
use matrix_sdk::ruma::events::MessageLikeEventType;

const SPOKEN: [&str; 8] = [
    "m.room.message",
    "m.room.encrypted",
    "m.sticker",
    "m.reaction",
    "m.poll.start",
    "m.poll.response",
    "org.matrix.msc3381.poll.start",
    "org.matrix.msc3381.poll.response",
];

fn send_level(levels: &RoomPowerLevels, kind: &str) -> i64 {
    levels.for_message(MessageLikeEventType::from(kind)).into()
}

/// Lowest level that can send a message, plain or encrypted.
pub(crate) fn talk_level(levels: &RoomPowerLevels) -> i64 {
    send_level(levels, "m.room.message").min(send_level(levels, "m.room.encrypted"))
}

/// Where the default can't talk, a user at the default is not muted.
pub(crate) fn is_muted(levels: &RoomPowerLevels, level: i64) -> bool {
    muted_at(level, talk_level(levels), levels.users_default.into())
}

/// [`is_muted`] from plain levels, where `talk` is the lowest level that may send a message.
pub(crate) fn muted_at(level: i64, talk: i64, users_default: i64) -> bool {
    level < talk.min(users_default)
}

/// Returns a level below every spoken type and the default. A user already lower keeps their level.
pub(crate) fn mute_level(levels: &RoomPowerLevels, current: i64) -> i64 {
    let lowest = SPOKEN
        .iter()
        .map(|kind| send_level(levels, kind))
        .chain([i64::from(levels.users_default)])
        .min()
        .unwrap_or(0);
    current.min(lowest.saturating_sub(1))
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::room::power_levels::{
        RoomPowerLevels, RoomPowerLevelsEventContent, RoomPowerLevelsSource,
    };
    use matrix_sdk::ruma::events::MessageLikeEventType;
    use matrix_sdk::ruma::room_version_rules::AuthorizationRules;
    use matrix_sdk::ruma::{int, Int};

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

    fn with_event(kind: &str, level: Int) -> RoomPowerLevels {
        levels(|c| {
            c.events
                .insert(MessageLikeEventType::from(kind).into(), level);
        })
    }

    #[test]
    fn default_room_mutes_below_zero() {
        let plain = levels(|_| {});
        assert_eq!(talk_level(&plain), 0);
        assert_eq!(mute_level(&plain, 0), -1);
        assert!(is_muted(&plain, -1));
        assert!(!is_muted(&plain, 0));
    }

    #[test]
    fn mute_also_stops_encrypted_message() {
        let room = with_event("m.room.message", int!(10));
        assert_eq!(talk_level(&room), 0, "encrypted at 0");
        assert!(!is_muted(&room, 5));
        assert_eq!(mute_level(&room, 5), -1);
    }

    #[test]
    fn mute_stops_reaction_by_level() {
        assert_eq!(mute_level(&with_event("m.reaction", int!(-10)), 0), -11);
    }

    #[test]
    fn mute_stops_poll_by_level() {
        let room = with_event("org.matrix.msc3381.poll.response", int!(-5));
        assert_eq!(mute_level(&room, 0), -6);
    }

    #[test]
    fn state_type_leaves_mute_alone() {
        let room = levels(|c| {
            c.events
                .insert("im.vector.modular.widgets".into(), int!(-30));
        });
        assert_eq!(mute_level(&room, 0), -1);
    }

    #[test]
    fn person_already_lower_unchanged() {
        assert_eq!(mute_level(&levels(|_| {}), -50), -50);
    }

    #[test]
    fn announcement_room_no_muted_member() {
        let room = levels(|c| c.events_default = int!(50));
        assert!(!is_muted(&room, 0));
        assert_eq!(mute_level(&room, 0), -1, "mute below default");
        assert!(is_muted(&room, -1));
    }

    #[test]
    fn high_default_mutes_below_talk() {
        let room = levels(|c| c.users_default = int!(5));
        assert!(!is_muted(&room, 2), "talking level not muted");
        assert_eq!(mute_level(&room, 5), -1);
    }

    #[test]
    fn mute_at_lowest_no_overflow() {
        let room = levels(|c| c.events_default = Int::MIN);
        assert_eq!(
            mute_level(&room, 0),
            i64::from(Int::MIN) - 1,
            "level out of range"
        );
    }
}
