//! Checks a power-level change before it goes out: a refusal blocks it, a risk asks the user.
//! Old values come from the event JSON, as the spec compares stated levels.

use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevels;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::UserId;
use serde_json::{Map, Value};

use super::bot::bot_needs;
use super::{flatten, mute, patch, Resolved, Rule};

/// The homeserver rejects events above 65536 bytes, and the rest of the event needs space.
pub(crate) const SIZE_LIMIT: usize = 60_000;

pub(crate) const MAX_LEVEL: i64 = 9_007_199_254_740_991;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    NotAllowed,
    Creator,
    /// The map names a creator, which the spec refuses. Only a creator can remove the entry.
    OwnerListed,
    /// The map gives the target the user's level or higher.
    NotBelowYou,
    AboveYou {
        own: i64,
    },
    OutOfRange,
    TooLarge,
    LeavesNobody,
    CannotCheck,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Risk {
    LowersYou {
        from: i64,
        to: i64,
    },
    /// The user can no longer change power levels, but another member can.
    LosesControl,
    /// The target gets the user's level, which the user can't take back.
    MatchesYou,
    /// A mute takes the target's role, and an unmute gives only the default level.
    LosesRole,
    /// Members at the default level can remove people or messages.
    EveryoneModerates,
    DefaultIsSilent,
    WeakensBot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Others {
    Keep,
    Nobody,
    Unknown,
}

pub(crate) struct Facts<'a> {
    pub before: &'a RoomPowerLevels,
    pub content: &'a Map<String, Value>,
    pub after: &'a RoomPowerLevels,
    pub own: &'a UserId,
    pub size_before: usize,
    pub size_after: usize,
    /// Read only where [`loses_control`] is true.
    pub others: Others,
    pub bot: Option<&'a UserId>,
}

pub(crate) fn loses_control(
    before: &RoomPowerLevels,
    after: &RoomPowerLevels,
    own: &UserId,
) -> bool {
    let can =
        |levels: &RoomPowerLevels| levels.user_can_send_state(own, StateEventType::RoomPowerLevels);
    can(before) && !can(after)
}

pub(crate) fn assess(facts: &Facts<'_>, change: &Resolved) -> Result<Vec<Risk>, Refusal> {
    let before = facts.before;
    let own = flatten(before.for_user(facts.own));
    if !before.user_can_send_state(facts.own, StateEventType::RoomPowerLevels) {
        return Err(Refusal::NotAllowed);
    }
    if own != i64::MAX && lists_a_creator(facts) {
        return Err(Refusal::OwnerListed);
    }
    let mut risks = Vec::new();
    match change {
        Resolved::Person { user_id, level } => {
            risks.extend(check_user(facts, user_id, *level, own)?);
            // A group mute asks its own question, which names everyone with a role.
            let was = flatten(before.for_user(user_id));
            if was > i64::from(before.users_default)
                && super::mute::is_muted(before, *level)
                && user_id != facts.own
            {
                risks.push(Risk::LosesRole);
            }
        }
        Resolved::People(people) => {
            for (user_id, level) in people {
                risks.extend(check_user(facts, user_id, *level, own)?);
            }
            // `MatchesYou` is the only risk of one person, and one warning covers everyone.
            risks.dedup();
        }
        Resolved::Rules(rules) => check_rules(facts.content, rules, own)?,
    }
    if facts.size_after > SIZE_LIMIT && facts.size_after > facts.size_before {
        return Err(Refusal::TooLarge);
    }
    if loses_control(before, facts.after, facts.own) {
        match facts.others {
            Others::Keep => risks.push(Risk::LosesControl),
            Others::Nobody => return Err(Refusal::LeavesNobody),
            Others::Unknown => return Err(Refusal::CannotCheck),
        }
    }
    risks.extend(after_risks(facts, own));
    risks.sort_by_key(|risk| match risk {
        Risk::LowersYou { .. } => 0,
        Risk::LosesControl => 1,
        Risk::MatchesYou => 2,
        Risk::LosesRole => 3,
        Risk::EveryoneModerates => 4,
        Risk::DefaultIsSilent => 5,
        Risk::WeakensBot => 6,
    });
    Ok(risks)
}

fn lists_a_creator(facts: &Facts<'_>) -> bool {
    patch::listed_users(facts.content).into_iter().any(|id| {
        <&UserId>::try_from(id).is_ok_and(|id| flatten(facts.before.for_user(id)) == i64::MAX)
    })
}

fn check_user(
    facts: &Facts<'_>,
    user_id: &UserId,
    level: i64,
    own: i64,
) -> Result<Option<Risk>, Refusal> {
    in_range(level)?;
    if flatten(facts.before.for_user(user_id)) == i64::MAX {
        return Err(Refusal::Creator);
    }
    if level > own {
        return Err(Refusal::AboveYou { own });
    }
    if user_id == facts.own {
        return Ok(None);
    }
    let listed = patch::listed_level(facts.content, user_id.as_str());
    if listed.is_some_and(|listed| listed >= own) {
        return Err(Refusal::NotBelowYou);
    }
    Ok((level == own).then_some(Risk::MatchesYou))
}

fn check_rules(
    content: &Map<String, Value>,
    rules: &[(Rule, i64)],
    own: i64,
) -> Result<(), Refusal> {
    for (rule, level) in rules {
        in_range(*level)?;
        let old = patch::stated(content, rule);
        if old == Some(*level) {
            continue;
        }
        if *level > own || old.is_some_and(|old| old > own) {
            return Err(Refusal::AboveYou { own });
        }
    }
    Ok(())
}

fn in_range(level: i64) -> Result<(), Refusal> {
    // `abs` of `i64::MIN` overflows, so use `unsigned_abs`.
    if level.unsigned_abs() > MAX_LEVEL.unsigned_abs() {
        return Err(Refusal::OutOfRange);
    }
    Ok(())
}

/// The typed read of a patched event fails on an out-of-range level with no usable message.
pub(super) fn resolved_in_range(resolved: &Resolved) -> Result<(), Refusal> {
    match resolved {
        Resolved::Person { level, .. } => in_range(*level),
        Resolved::People(people) => people.iter().try_for_each(|(_, level)| in_range(*level)),
        Resolved::Rules(rules) => rules.iter().try_for_each(|(_, level)| in_range(*level)),
    }
}

fn after_risks(facts: &Facts<'_>, own: i64) -> Vec<Risk> {
    let (before, after) = (facts.before, facts.after);
    let mut risks = Vec::new();
    let own_after = flatten(after.for_user(facts.own));
    if own_after < own {
        risks.push(Risk::LowersYou {
            from: own,
            to: own_after,
        });
    }
    let floor = |levels: &RoomPowerLevels| {
        i64::from(levels.kick)
            .min(levels.ban.into())
            .min(levels.redact.into())
    };
    let default = |levels: &RoomPowerLevels| i64::from(levels.users_default);
    if default(after) >= floor(after) && default(before) < floor(before) {
        risks.push(Risk::EveryoneModerates);
    }
    let silent = |levels: &RoomPowerLevels| default(levels) < mute::talk_level(levels);
    if silent(after) && !silent(before) {
        risks.push(Risk::DefaultIsSilent);
    }
    if let Some(bot) = facts.bot.filter(|bot| *bot != facts.own) {
        if bot_needs(before, bot).loses_to(bot_needs(after, bot)) {
            risks.push(Risk::WeakensBot);
        }
    }
    risks
}
