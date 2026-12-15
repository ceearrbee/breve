use matrix_sdk::ruma::events::room::power_levels::{
    RoomPowerLevels, RoomPowerLevelsEventContent, RoomPowerLevelsSource, UserPowerLevel,
};
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::room_version_rules::AuthorizationRules;
use matrix_sdk::ruma::{int, owned_user_id, user_id, OwnedUserId};
use serde_json::{json, Map, Value};

use super::guard::{assess, Facts, Others, Refusal, Risk, MAX_LEVEL, SIZE_LIMIT};
use super::*;

const ME: &str = "@me:example.org";

struct Room {
    levels: RoomPowerLevels,
    content: Map<String, Value>,
}

fn room_of(rules: &AuthorizationRules, creators: Vec<OwnedUserId>, content: Value) -> Room {
    let map = content.as_object().expect("an object").clone();
    let typed: RoomPowerLevelsEventContent =
        serde_json::from_value(content).expect("a power levels content");
    Room {
        levels: RoomPowerLevels::new(RoomPowerLevelsSource::Original(typed), rules, creators),
        content: map,
    }
}

fn room(content: Value) -> Room {
    room_of(&AuthorizationRules::V11, Vec::new(), content)
}

fn facts<'a>(before: &'a Room, after: &'a Room, others: Others) -> Facts<'a> {
    Facts {
        before: &before.levels,
        content: &before.content,
        after: &after.levels,
        own: user_id!("@me:example.org"),
        size_before: 100,
        size_after: 100,
        others,
        bot: None,
    }
}

fn check(before: &Room, after: &Room, change: &Resolved) -> Result<Vec<Risk>, Refusal> {
    assess(&facts(before, after, Others::Keep), change)
}

fn person(user: &str, level: i64) -> Resolved {
    Resolved::Person {
        user_id: OwnedUserId::try_from(user).expect("a user id"),
        level,
    }
}

fn level_of(change: &Change, held: &RoomPowerLevels) -> i64 {
    match resolve(change, held) {
        Resolved::Person { level, .. } => level,
        Resolved::People(_) | Resolved::Rules(_) => panic!("a person change"),
    }
}

fn to(level: UserLevel) -> Change {
    Change::Person {
        user_id: owned_user_id!("@alice:example.org"),
        to: level,
    }
}

#[test]
fn default_is_room_default() {
    let held = room(json!({"users_default": 10})).levels;
    assert_eq!(level_of(&to(UserLevel::Default), &held), 10);
    assert_eq!(level_of(&to(UserLevel::Unmute), &held), 10);
}

#[test]
fn exact_level_is_taken_literally() {
    assert_eq!(
        level_of(&to(UserLevel::Exact(25)), &room(json!({})).levels),
        25
    );
}

#[test]
fn mute_reads_current_level() {
    let held = room(json!({"users": {"@alice:example.org": -20}})).levels;
    assert_eq!(level_of(&to(UserLevel::Mute), &held), -20);
    assert_eq!(level_of(&to(UserLevel::Mute), &room(json!({})).levels), -1);
}

#[test]
fn unmute_leaves_unmuted_person_level() {
    let levels = room(json!({"users": {"@mod:example.org": 50, "@quiet:example.org": -1}})).levels;
    let unmute = |user: &str| {
        resolve(
            &Change::Person {
                user_id: OwnedUserId::try_from(user).expect("a user ID"),
                to: UserLevel::Unmute,
            },
            &levels,
        )
    };
    assert_eq!(
        unmute("@mod:example.org"),
        Resolved::Person {
            user_id: owned_user_id!("@mod:example.org"),
            level: 50
        }
    );
    assert_eq!(
        unmute("@quiet:example.org"),
        Resolved::Person {
            user_id: owned_user_id!("@quiet:example.org"),
            level: 0
        }
    );
}

#[test]
fn out_of_range_refused() {
    let person = |level| Resolved::Person {
        user_id: owned_user_id!("@carol:example.org"),
        level,
    };
    assert_eq!(
        super::guard::resolved_in_range(&person(i64::MIN)),
        Err(Refusal::OutOfRange)
    );
    assert_eq!(
        super::guard::resolved_in_range(&person(MAX_LEVEL + 1)),
        Err(Refusal::OutOfRange)
    );
    assert_eq!(super::guard::resolved_in_range(&person(-MAX_LEVEL)), Ok(()));
}

#[test]
fn rule_change_resolves_to_given_levels() {
    let rules = vec![(Rule::Ban, 75)];
    assert_eq!(
        resolve(&Change::Rules(rules.clone()), &room(json!({})).levels),
        Resolved::Rules(rules)
    );
}

#[test]
fn creator_is_above_each_level() {
    assert_eq!(flatten(UserPowerLevel::Infinite), i64::MAX);
    assert_eq!(flatten(UserPowerLevel::Int(int!(50))), 50);
}

#[test]
fn plain_promotion_has_no_risk() {
    let before = room(json!({"users": {ME: 100}}));
    let after = room(json!({"users": {ME: 100, "@alice:example.org": 50}}));
    assert_eq!(
        check(&before, &after, &person("@alice:example.org", 50)),
        Ok(vec![])
    );
}

#[test]
fn powerless_member_refused() {
    let before = room(json!({}));
    assert_eq!(
        check(&before, &before, &person("@alice:example.org", 0)),
        Err(Refusal::NotAllowed)
    );
}

#[test]
fn level_above_user_is_refused() {
    let before = room(json!({"users": {ME: 50}}));
    assert_eq!(
        check(&before, &before, &person("@alice:example.org", 51)),
        Err(Refusal::AboveYou { own: 50 })
    );
}

#[test]
fn own_level_person_refused() {
    let before = room(json!({"users": {ME: 50, "@alice:example.org": 50}}));
    assert_eq!(
        check(&before, &before, &person("@alice:example.org", 0)),
        Err(Refusal::NotBelowYou)
    );
}

#[test]
fn unlisted_lowered_under_high_default() {
    let before = room(json!({"users_default": 50, "users": {ME: 50}}));
    let after = room(json!({"users_default": 50, "users": {ME: 50, "@alice:example.org": 0}}));
    assert_eq!(
        check(&before, &after, &person("@alice:example.org", 0)),
        Ok(vec![])
    );
}

#[test]
fn own_level_promotion_asks() {
    let before = room(json!({"users": {ME: 100}}));
    let after = room(json!({"users": {ME: 100, "@alice:example.org": 100}}));
    assert_eq!(
        check(&before, &after, &person("@alice:example.org", 100)),
        Ok(vec![Risk::MatchesYou])
    );
}

#[test]
fn muting_moderator_asks() {
    let levels = |alice: i64| {
        room(json!({"users_default": 0, "users": {ME: 100, "@alice:example.org": alice}}))
    };
    let mute = person("@alice:example.org", -1);
    assert_eq!(
        check(&levels(50), &levels(-1), &mute),
        Ok(vec![Risk::LosesRole])
    );
    assert_eq!(check(&levels(0), &levels(-1), &mute), Ok(vec![]));
    assert_eq!(
        check(&levels(50), &levels(0), &person("@alice:example.org", 0)),
        Ok(vec![]),
        "a chosen role asks nothing"
    );
}

#[test]
fn demotion_flags_lowering_and_control_loss() {
    let before = room(json!({"users": {ME: 100, "@bob:example.org": 100}}));
    let after = room(json!({"users": {"@bob:example.org": 100}}));
    assert_eq!(
        assess(&facts(&before, &after, Others::Keep), &person(ME, 0)),
        Ok(vec![
            Risk::LowersYou { from: 100, to: 0 },
            Risk::LosesControl
        ])
    );
}

#[test]
fn demotion_leaving_no_control_refused() {
    let before = room(json!({"users": {ME: 100}}));
    let after = room(json!({}));
    assert_eq!(
        assess(&facts(&before, &after, Others::Nobody), &person(ME, 0)),
        Err(Refusal::LeavesNobody)
    );
    assert_eq!(
        assess(&facts(&before, &after, Others::Unknown), &person(ME, 0)),
        Err(Refusal::CannotCheck)
    );
}

#[test]
fn small_demotion_risks_only_lowering() {
    let before = room(json!({"users": {ME: 100}}));
    let after = room(json!({"users": {ME: 60}}));
    assert_eq!(
        assess(&facts(&before, &after, Others::Nobody), &person(ME, 60)),
        Ok(vec![Risk::LowersYou { from: 100, to: 60 }])
    );
}

#[test]
fn user_cannot_raise_own_level() {
    let before = room(json!({"users": {ME: 50}}));
    assert_eq!(
        check(&before, &before, &person(ME, 100)),
        Err(Refusal::AboveYou { own: 50 })
    );
}

#[test]
fn v12_creator_is_refused() {
    let before = room_of(
        &AuthorizationRules::V12,
        vec![owned_user_id!("@root:example.org")],
        json!({"users": {ME: 100}}),
    );
    assert_eq!(
        check(&before, &before, &person("@root:example.org", 0)),
        Err(Refusal::Creator)
    );
}

#[test]
fn creator_can_change_anyone_else() {
    let creators = || vec![owned_user_id!("@me:example.org")];
    let before = room_of(
        &AuthorizationRules::V12,
        creators(),
        json!({"users": {"@alice:example.org": 100}}),
    );
    let after = room_of(&AuthorizationRules::V12, creators(), json!({}));
    assert_eq!(
        check(&before, &after, &person("@alice:example.org", 0)),
        Ok(vec![])
    );
}

#[test]
fn creator_listing_needs_creator() {
    let content = json!({"users": {ME: 100, "@root:example.org": 100}});
    let held = room_of(
        &AuthorizationRules::V12,
        vec![owned_user_id!("@root:example.org")],
        content.clone(),
    );
    assert_eq!(
        check(&held, &held, &person("@alice:example.org", 50)),
        Err(Refusal::OwnerListed)
    );
    let mine = room_of(
        &AuthorizationRules::V12,
        vec![
            owned_user_id!("@me:example.org"),
            owned_user_id!("@root:example.org"),
        ],
        json!({"users": {"@root:example.org": 100}}),
    );
    assert_eq!(
        check(&mine, &mine, &person("@alice:example.org", 50)),
        Ok(vec![])
    );
}

#[test]
fn level_out_of_range_refused() {
    let before = room(json!({"users": {ME: 100}}));
    assert_eq!(
        check(
            &before,
            &before,
            &person("@alice:example.org", -MAX_LEVEL - 1)
        ),
        Err(Refusal::OutOfRange)
    );
    assert_eq!(
        check(
            &before,
            &before,
            &Resolved::Rules(vec![(Rule::Ban, -MAX_LEVEL - 1)])
        ),
        Err(Refusal::OutOfRange)
    );
}

#[test]
fn rule_above_user_refused() {
    let before = room(json!({
        "users": {ME: 50},
        "events": {"m.room.tombstone": 100}
    }));
    assert_eq!(
        check(&before, &before, &Resolved::Rules(vec![(Rule::Kick, 60)])),
        Err(Refusal::AboveYou { own: 50 })
    );
    assert_eq!(
        check(
            &before,
            &before,
            &Resolved::Rules(vec![(Rule::Event("m.room.tombstone".to_owned()), 0)])
        ),
        Err(Refusal::AboveYou { own: 50 })
    );
}

#[test]
fn unstated_rule_checks_new_value() {
    // The ban key is absent, so the homeserver checks only the new value, not the default of 50.
    let before = room(json!({
        "users": {ME: 40},
        "events": {"m.room.power_levels": 40}
    }));
    assert_eq!(
        check(&before, &before, &Resolved::Rules(vec![(Rule::Ban, 40)])),
        Ok(vec![])
    );
}

#[test]
fn moderator_default_risks_everyone_moderating() {
    let before = room(json!({"users": {ME: 100}}));
    let after = room(json!({"users": {ME: 100}, "users_default": 50}));
    assert_eq!(
        check(
            &before,
            &after,
            &Resolved::Rules(vec![(Rule::UsersDefault, 50)])
        ),
        Ok(vec![Risk::EveryoneModerates])
    );
}

#[test]
fn silent_default_flagged_only_on_change() {
    let before = room(json!({"users": {ME: 100}}));
    let after = room(json!({"users": {ME: 100}, "events_default": 10}));
    let change = Resolved::Rules(vec![(Rule::EventsDefault, 10)]);
    assert_eq!(
        check(&before, &after, &change),
        Ok(vec![Risk::DefaultIsSilent])
    );
    assert_eq!(check(&after, &after, &change), Ok(vec![]));
}

#[test]
fn lower_default_demotes_unlisted_user() {
    let before = room(json!({
        "users_default": 50,
        "events": {"m.room.power_levels": 50}
    }));
    let after = room(json!({"events": {"m.room.power_levels": 50}}));
    let risks = check(
        &before,
        &after,
        &Resolved::Rules(vec![(Rule::UsersDefault, 0)]),
    )
    .expect("a risk, not a refusal");
    assert!(risks.contains(&Risk::LowersYou { from: 50, to: 0 }));
    assert!(risks.contains(&Risk::LosesControl));
}

#[test]
fn oversize_refused_unless_shrinks() {
    let before = room(json!({"users": {ME: 100}}));
    let sized = |size_before, size_after| Facts {
        size_before,
        size_after,
        ..facts(&before, &before, Others::Keep)
    };
    assert_eq!(
        assess(
            &sized(59_990, SIZE_LIMIT + 10),
            &person("@alice:example.org", 50)
        ),
        Err(Refusal::TooLarge)
    );
    assert_eq!(
        assess(
            &sized(SIZE_LIMIT + 50, SIZE_LIMIT + 10),
            &person("@alice:example.org", 0)
        ),
        Ok(vec![])
    );
}

#[test]
fn typed_room_matches_json() {
    let held = room(json!({"users": {ME: 100}, "ban": "60"}));
    assert_eq!(i64::from(held.levels.ban), 60);
    assert!(held
        .levels
        .user_can_send_state(user_id!("@me:example.org"), StateEventType::RoomPowerLevels));
}

#[test]
fn bot_weakening_flagged_for_known_bot() {
    let before = room(json!({
        "users": {ME: 100, "@bot:example.org": 90},
        "events": {"m.room.server_acl": 90}
    }));
    let after = room(json!({
        "users": {ME: 100, "@bot:example.org": 50},
        "events": {"m.room.server_acl": 90}
    }));
    let with_bot = Facts {
        bot: Some(user_id!("@bot:example.org")),
        ..facts(&before, &after, Others::Keep)
    };
    assert_eq!(
        assess(&with_bot, &person("@bot:example.org", 50)),
        Ok(vec![Risk::WeakensBot])
    );
    assert_eq!(
        check(&before, &after, &person("@bot:example.org", 50)),
        Ok(vec![])
    );
}
