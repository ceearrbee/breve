//! Room access settings and whether the user may change each one.
//! Writes go through the SDK privacy settings.

use matrix_sdk::ruma::api::client::room::Visibility;
use matrix_sdk::ruma::events::room::guest_access::{GuestAccess, RoomGuestAccessEventContent};
use matrix_sdk::ruma::events::room::history_visibility::{
    HistoryVisibility, RoomHistoryVisibilityEventContent,
};
use matrix_sdk::ruma::events::room::join_rules::{
    AllowRule, JoinRule, Restricted, RoomJoinRulesEventContent,
};
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::Room;

use super::state_fetch::{fetch, Fetched};
use super::RoomSettingsError;
use crate::domain::join_rule::{self, JoinKind, Support};

pub(crate) fn join_kind_of_room(room: &Room) -> JoinKind {
    join_kind_of(room.join_rule().as_ref())
}

fn join_kind_of(rule: Option<&JoinRule>) -> JoinKind {
    match rule {
        Some(JoinRule::Public) => JoinKind::Public,
        Some(JoinRule::Knock) => JoinKind::Knock,
        Some(JoinRule::Restricted(_)) => JoinKind::Space,
        Some(JoinRule::KnockRestricted(_)) => JoinKind::KnockOrSpace,
        _ => JoinKind::Invite,
    }
}

/// Join rules the room version allows, in menu order. A non-numeric version (a draft) or a
/// missing one gets the three rules every room has. The current rule is always listed.
pub(crate) fn offered_joins(version: Option<&str>, current: JoinKind) -> Vec<JoinKind> {
    let all = [
        JoinKind::Invite,
        JoinKind::Knock,
        JoinKind::Public,
        JoinKind::Space,
        JoinKind::KnockOrSpace,
    ];
    let known = version.is_some_and(|v| v.parse::<u32>().is_ok());
    all.into_iter()
        .filter(|kind| {
            *kind == current
                || if known {
                    join_rule::support(*kind, version, &[], None) == Support::Yes
                } else {
                    !kind.uses_spaces()
                }
        })
        .collect()
}

/// `None` for a space rule with no spaces, which would let nobody in.
pub(crate) fn join_rule_for(kind: JoinKind, spaces: &[OwnedRoomId]) -> Option<JoinRule> {
    let allow = || {
        Restricted::new(
            spaces
                .iter()
                .cloned()
                .map(AllowRule::room_membership)
                .collect(),
        )
    };
    match kind {
        JoinKind::Invite => Some(JoinRule::Invite),
        JoinKind::Knock => Some(JoinRule::Knock),
        JoinKind::Public => Some(JoinRule::Public),
        JoinKind::Space if !spaces.is_empty() => Some(JoinRule::Restricted(allow())),
        JoinKind::KnockOrSpace if !spaces.is_empty() => Some(JoinRule::KnockRestricted(allow())),
        JoinKind::Space | JoinKind::KnockOrSpace => None,
    }
}

// Only `m.room_membership` entries count. The spec defines no other kind, and a write drops
// them.
fn allowed_spaces(rule: Option<&JoinRule>) -> Vec<OwnedRoomId> {
    let Some(JoinRule::Restricted(restricted) | JoinRule::KnockRestricted(restricted)) = rule
    else {
        return Vec::new();
    };
    restricted
        .allow
        .iter()
        .filter_map(|entry| match entry {
            AllowRule::RoomMembership(membership) => Some(membership.room_id.clone()),
            _ => None,
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SpaceOption {
    pub id: OwnedRoomId,
    pub name: String,
    pub holds_room: bool,
    pub allowed: bool,
}

/// Same order as [`join_rule::space_choices`].
pub(crate) fn space_options(
    joined: &[(OwnedRoomId, String, bool)],
    allow: &[OwnedRoomId],
) -> Vec<SpaceOption> {
    let parents: Vec<String> = joined
        .iter()
        .filter(|j| j.2)
        .map(|j| j.0.to_string())
        .collect();
    let all: Vec<String> = joined.iter().map(|j| j.0.to_string()).collect();
    let listed: Vec<String> = allow.iter().map(ToString::to_string).collect();
    join_rule::space_choices(&parents, &all, &listed)
        .into_iter()
        .filter_map(|id| {
            let id = OwnedRoomId::try_from(id).ok()?;
            let known = joined.iter().find(|j| j.0 == id);
            Some(SpaceOption {
                name: known.map_or_else(|| id.to_string(), |j| j.1.clone()),
                holds_room: known.is_some_and(|j| j.2),
                allowed: allow.contains(&id),
                id,
            })
        })
        .collect()
}

/// Allowed spaces, else the spaces that hold the room. It is the starting set for a new space rule.
pub(crate) fn first_spaces(options: &[SpaceOption]) -> Vec<OwnedRoomId> {
    let allowed: Vec<OwnedRoomId> = options
        .iter()
        .filter(|option| option.allowed)
        .map(|option| option.id.clone())
        .collect();
    if !allowed.is_empty() {
        return allowed;
    }
    options
        .iter()
        .filter(|option| option.holds_room)
        .map(|option| option.id.clone())
        .collect()
}

/// `None` if toggling would leave no space.
pub(crate) fn toggled_spaces(
    options: &[SpaceOption],
    id: &OwnedRoomId,
    on: bool,
) -> Option<Vec<OwnedRoomId>> {
    let out: Vec<OwnedRoomId> = options
        .iter()
        .filter(|option| if &option.id == id { on } else { option.allowed })
        .map(|option| option.id.clone())
        .collect();
    (!out.is_empty()).then_some(out)
}

/// Toggles `id` in the homeserver's current allow list, keeping changes made since the page loaded.
/// `BadInput` if it would leave no space.
pub(crate) async fn set_join_space(
    room: &Room,
    choice: JoinKind,
    id: &OwnedRoomId,
    on: bool,
) -> Result<(), RoomSettingsError> {
    let held = match fetch::<RoomJoinRulesEventContent>(room).await {
        Fetched::Present(content) => content.join_rule,
        Fetched::Absent => return Err(RoomSettingsError::Changed),
        Fetched::Unknown => return Err(RoomSettingsError::NotRead),
    };
    // Leave the rule alone if its kind changed or another admin emptied the list.
    if join_kind_of(Some(&held)) != choice {
        return Err(RoomSettingsError::Changed);
    }
    let mut spaces = allowed_spaces(Some(&held));
    spaces.retain(|space| space != id);
    if on {
        spaces.push(id.clone());
    }
    let rule = join_rule_for(choice, &spaces).ok_or(RoomSettingsError::Changed)?;
    super::set_join_rule(room, rule).await
}

// Writes `rule` only while the server still holds the kind the page showed. The widening prompt
// compared against that kind, so a change by another admin since then must be re-asked.
pub(crate) async fn set_join_rule_from(
    room: &Room,
    shown: JoinKind,
    rule: JoinRule,
) -> Result<(), RoomSettingsError> {
    let held = match fetch::<RoomJoinRulesEventContent>(room).await {
        Fetched::Present(content) => join_kind_of(Some(&content.join_rule)),
        Fetched::Absent => join_kind_of(None),
        Fetched::Unknown => return Err(RoomSettingsError::NotRead),
    };
    if held != shown {
        return Err(RoomSettingsError::Changed);
    }
    super::set_join_rule(room, rule).await
}

pub(crate) const HISTORY_OFFERED: [HistoryVisibility; 4] = [
    HistoryVisibility::Joined,
    HistoryVisibility::Invited,
    HistoryVisibility::Shared,
    HistoryVisibility::WorldReadable,
];

pub(crate) fn history_index(visibility: &HistoryVisibility) -> u32 {
    HISTORY_OFFERED
        .iter()
        .position(|offered| offered == visibility)
        .and_then(|index| u32::try_from(index).ok())
        .unwrap_or(2)
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools)]
pub(crate) struct Access {
    pub join: JoinKind,
    pub offered: Vec<JoinKind>,
    /// Joined spaces, plus any space the current rule lists.
    pub spaces: Vec<SpaceOption>,
    pub history: HistoryVisibility,
    /// `None` when the homeserver didn't say.
    pub published: Option<bool>,
    pub guests: bool,
    /// `None` when the state didn't load.
    pub encrypted: Option<bool>,
    pub version: Option<String>,
    /// The room version the homeserver uses for new rooms.
    pub recommended: Option<String>,
    pub can_join_rule: bool,
    pub can_history: bool,
    pub can_guests: bool,
    pub can_encrypt: bool,
    pub can_publish: bool,
    pub can_upgrade: bool,
}

pub(crate) async fn access(room: &Room) -> Access {
    let power = room.power_levels_or_default().await;
    let me = room.own_user_id();
    let can = |kind: StateEventType| power.user_can_send_state(me, kind);
    let published = room
        .privacy_settings()
        .get_room_visibility()
        .await
        .ok()
        .map(|visibility| visibility == Visibility::Public);
    let recommended = room
        .client()
        .homeserver_capabilities()
        .room_versions()
        .await
        .ok()
        .map(|versions| versions.default.to_string());
    // Sliding sync doesn't have guest access. The store never has it.
    let (guests, rule, history) = tokio::join!(
        fetch::<RoomGuestAccessEventContent>(room),
        fetch::<RoomJoinRulesEventContent>(room),
        fetch::<RoomHistoryVisibilityEventContent>(room),
    );
    let guests = match guests {
        Fetched::Present(content) => Some(content.guest_access == GuestAccess::CanJoin),
        Fetched::Absent => Some(false),
        Fetched::Unknown => None,
    };
    // The store gets a write back only with a later sync, and the page reloads before that.
    let rule = match rule {
        Fetched::Present(content) => Some(content.join_rule),
        Fetched::Absent | Fetched::Unknown => room.join_rule(),
    };
    let history = match history {
        Fetched::Present(content) => content.history_visibility,
        Fetched::Absent | Fetched::Unknown => room.history_visibility_or_default(),
    };
    let join = join_kind_of(rule.as_ref());
    let holding = super::spaces::spaces_holding(room).await;
    Access {
        join,
        offered: offered_joins(
            room.version()
                .as_ref()
                .map(matrix_sdk::ruma::RoomVersionId::as_str),
            join,
        ),
        spaces: space_options(&holding, &allowed_spaces(rule.as_ref())),
        history,
        published,
        guests: guests.unwrap_or(false),
        encrypted: super::encryption_of(room).await,
        version: room.version().map(|version| version.to_string()),
        recommended,
        can_join_rule: can(StateEventType::RoomJoinRules),
        can_history: can(StateEventType::RoomHistoryVisibility),
        can_guests: guests.is_some() && can(StateEventType::RoomGuestAccess),
        can_encrypt: can(StateEventType::RoomEncryption),
        // The homeserver enforces its own directory rule. Alias permission is the closest local
        // check.
        can_publish: can(StateEventType::RoomCanonicalAlias),
        can_upgrade: can(StateEventType::RoomTombstone),
    }
}

pub(crate) async fn set_guest_access(room: &Room, allowed: bool) -> Result<(), RoomSettingsError> {
    let access = if allowed {
        GuestAccess::CanJoin
    } else {
        GuestAccess::Forbidden
    };
    room.send_state_event(RoomGuestAccessEventContent::new(access))
        .await?;
    Ok(())
}

pub(crate) fn upgrade_offered(version: Option<&str>, recommended: Option<&str>) -> bool {
    let (Some(now), Some(new)) = (version, recommended) else {
        return false;
    };
    match (now.parse::<u32>(), new.parse::<u32>()) {
        (Ok(now), Ok(new)) => new > now,
        _ => now != new,
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::room::history_visibility::HistoryVisibility;
    use matrix_sdk::ruma::events::room::join_rules::{JoinRule, Restricted};

    use matrix_sdk::ruma::events::room::join_rules::AllowRule;
    use matrix_sdk::ruma::{owned_room_id, OwnedRoomId};

    use super::{
        allowed_spaces, first_spaces, history_index, join_kind_of, join_rule_for, offered_joins,
        space_options, toggled_spaces, upgrade_offered, JoinKind,
    };

    fn ids(list: &[&str]) -> Vec<OwnedRoomId> {
        list.iter()
            .map(|id| OwnedRoomId::try_from(*id).unwrap())
            .collect()
    }

    #[test]
    fn join_choice_round_trips_rule() {
        let spaces = ids(&["!s:example.org"]);
        for choice in offered_joins(Some("11"), JoinKind::Invite) {
            let rule = join_rule_for(choice, &spaces).expect("a choice with a space has a rule");
            assert_eq!(join_kind_of(Some(&rule)), choice);
            if choice.uses_spaces() {
                assert_eq!(allowed_spaces(Some(&rule)), spaces);
            }
        }
    }

    #[test]
    fn no_space_gives_no_rule() {
        assert_eq!(join_rule_for(JoinKind::Space, &[]), None);
        assert_eq!(join_rule_for(JoinKind::KnockOrSpace, &[]), None);
        assert_eq!(join_kind_of(None), JoinKind::Invite);
    }

    #[test]
    fn room_version_decides_space_choices() {
        let six = offered_joins(Some("6"), JoinKind::Invite);
        assert_eq!(six, [JoinKind::Invite, JoinKind::Public]);
        let seven = offered_joins(Some("7"), JoinKind::Invite);
        assert!(seven.contains(&JoinKind::Knock) && !seven.contains(&JoinKind::Space));
        let eight = offered_joins(Some("8"), JoinKind::Invite);
        assert!(eight.contains(&JoinKind::Space));
        assert!(!eight.contains(&JoinKind::KnockOrSpace));
        let ten = offered_joins(Some("10"), JoinKind::Invite);
        assert!(ten.contains(&JoinKind::KnockOrSpace));
    }

    #[test]
    fn current_rule_stays_listed() {
        let none = offered_joins(None, JoinKind::KnockOrSpace);
        assert!(none.contains(&JoinKind::KnockOrSpace) && none.contains(&JoinKind::Knock));
        assert!(!none.contains(&JoinKind::Space));
        let draft = offered_joins(Some("org.example.draft"), JoinKind::Invite);
        assert_eq!(draft.len(), 3);
        let six = offered_joins(Some("6"), JoinKind::Knock);
        assert!(six.contains(&JoinKind::Knock));
    }

    #[test]
    fn other_allow_entries_not_spaces() {
        let rule = JoinRule::Restricted(Restricted::new(vec![
            AllowRule::room_membership(owned_room_id!("!a:example.org")),
            serde_json::from_value::<AllowRule>(serde_json::json!({"type": "org.example.other"}))
                .unwrap(),
        ]));
        assert_eq!(allowed_spaces(Some(&rule)), ids(&["!a:example.org"]));
        assert!(allowed_spaces(Some(&JoinRule::Public)).is_empty());
    }

    #[test]
    fn holding_spaces_first_unjoined_last() {
        let joined = vec![
            (owned_room_id!("!a:example.org"), "Alpha".to_owned(), false),
            (owned_room_id!("!b:example.org"), "beta".to_owned(), true),
            (owned_room_id!("!c:example.org"), "Gamma".to_owned(), false),
        ];
        let options = space_options(&joined, &ids(&["!c:example.org", "!gone:example.org"]));
        let order: Vec<&str> = options.iter().map(|o| o.id.as_str()).collect();
        assert_eq!(
            order,
            [
                "!b:example.org",
                "!a:example.org",
                "!c:example.org",
                "!gone:example.org"
            ]
        );
        assert!(options[2].allowed && !options[1].allowed);
        let gone = &options[3];
        assert!(gone.allowed && gone.name == "!gone:example.org");
    }

    #[test]
    fn new_rule_starts_holding_spaces() {
        let joined = vec![
            (owned_room_id!("!a:example.org"), "A".to_owned(), true),
            (owned_room_id!("!b:example.org"), "B".to_owned(), false),
        ];
        assert_eq!(
            first_spaces(&space_options(&joined, &[])),
            ids(&["!a:example.org"])
        );
        assert_eq!(
            first_spaces(&space_options(&joined, &ids(&["!b:example.org"]))),
            ids(&["!b:example.org"])
        );
        let lone = vec![(owned_room_id!("!b:example.org"), "B".to_owned(), false)];
        assert!(first_spaces(&space_options(&lone, &[])).is_empty());
    }

    #[test]
    fn last_space_cannot_go() {
        let joined = vec![
            (owned_room_id!("!a:example.org"), "A".to_owned(), false),
            (owned_room_id!("!b:example.org"), "B".to_owned(), false),
        ];
        let options = space_options(&joined, &ids(&["!a:example.org"]));
        let a = owned_room_id!("!a:example.org");
        let b = owned_room_id!("!b:example.org");
        assert_eq!(toggled_spaces(&options, &a, false), None);
        assert_eq!(
            toggled_spaces(&options, &b, true),
            Some(ids(&["!a:example.org", "!b:example.org"]))
        );
    }

    #[test]
    fn history_positions_follow_offer_order() {
        assert_eq!(history_index(&HistoryVisibility::Joined), 0);
        assert_eq!(history_index(&HistoryVisibility::WorldReadable), 3);
        assert_eq!(history_index(&HistoryVisibility::Shared), 2);
    }

    #[test]
    fn upgrade_offered_off_recommended_version() {
        assert!(upgrade_offered(Some("9"), Some("11")));
        assert!(!upgrade_offered(Some("11"), Some("11")));
        assert!(!upgrade_offered(None, Some("11")));
        assert!(!upgrade_offered(Some("9"), None));
    }

    #[test]
    fn newer_room_not_downgraded() {
        assert!(!upgrade_offered(Some("12"), Some("11")));
    }
}

#[cfg(test)]
mod sdk_tests {
    use matrix_sdk::ruma::events::room::history_visibility::HistoryVisibility;
    use matrix_sdk::ruma::events::room::join_rules::JoinRule;
    use matrix_sdk::ruma::{owned_room_id, room_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;

    // The store gets a write back only with a later sync.
    #[async_test]
    async fn test_access_read_from_homeserver() {
        let server = MatrixMockServer::new().await;
        let room =
            crate::test_support::mock_joined_room(&server, room_id!("!here:localhost")).await;
        let state = |kind: &str, content: serde_json::Value| {
            wiremock::Mock::given(wiremock::matchers::method("GET"))
                .and(wiremock::matchers::path_regex(format!(
                    "/rooms/.*/state/{kind}"
                )))
                .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(content))
        };
        let stored = super::access(&room).await;
        assert_eq!(stored.join, super::join_kind_of_room(&room), "not read");
        let rule = serde_json::json!({"join_rule": "restricted", "allow": [
            {"type": "m.room_membership", "room_id": "!s:example.org"}
        ]});
        let history = serde_json::json!({"history_visibility": "world_readable"});
        let join = state("m.room.join_rules", rule);
        join.mount(server.server()).await;
        let readers = state("m.room.history_visibility", history);
        readers.mount(server.server()).await;
        let access = super::access(&room).await;
        assert_eq!(access.join, super::JoinKind::Space);
        assert!(access.spaces.iter().any(|space| space.allowed));
        assert_eq!(access.history, HistoryVisibility::WorldReadable);
    }

    #[async_test]
    async fn test_space_switch_includes_new_space() {
        let server = MatrixMockServer::new().await;
        let room =
            crate::test_support::mock_joined_room(&server, room_id!("!here:localhost")).await;
        let entry = |id: &str| serde_json::json!({"type": "m.room_membership", "room_id": id});
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path_regex(
                r"/rooms/.*/state/m\.room\.join_rules",
            ))
            .respond_with(
                wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "join_rule": "restricted", "allow": [entry("!a:example.org"), entry("!c:example.org")]
                })),
            )
            .mount(server.server())
            .await;
        server
            .mock_room_send_state()
            .for_type(matrix_sdk::ruma::events::StateEventType::RoomJoinRules)
            .body_matches_partial_json(serde_json::json!({
                "allow": [entry("!a:example.org"), entry("!c:example.org"), entry("!b:example.org")]
            }))
            .ok(matrix_sdk::ruma::owned_event_id!("$rule"))
            .expect(1)
            .mount()
            .await;
        super::set_join_space(
            &room,
            super::JoinKind::Space,
            &owned_room_id!("!b:example.org"),
            true,
        )
        .await
        .expect("the rule is written");
    }

    #[async_test]
    async fn test_rule_change_refuses_stale() {
        let server = MatrixMockServer::new().await;
        let room =
            crate::test_support::mock_joined_room(&server, room_id!("!here:localhost")).await;
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path_regex(
                r"/rooms/.*/state/m\.room\.join_rules",
            ))
            .respond_with(
                wiremock::ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"join_rule": "invite"})),
            )
            .mount(server.server())
            .await;
        server
            .mock_room_send_state()
            .ok(matrix_sdk::ruma::owned_event_id!("$rule"))
            .never()
            .mount()
            .await;
        let written =
            super::set_join_rule_from(&room, super::JoinKind::Public, JoinRule::Knock).await;
        assert!(
            matches!(written, Err(super::RoomSettingsError::Changed)),
            "{written:?}"
        );
    }

    #[async_test]
    async fn test_space_switch_skips_other_kind() {
        let server = MatrixMockServer::new().await;
        let room =
            crate::test_support::mock_joined_room(&server, room_id!("!here:localhost")).await;
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path_regex(
                r"/rooms/.*/state/m\.room\.join_rules",
            ))
            .respond_with(
                wiremock::ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"join_rule": "public"})),
            )
            .mount(server.server())
            .await;
        server
            .mock_room_send_state()
            .ok(matrix_sdk::ruma::owned_event_id!("$rule"))
            .never()
            .mount()
            .await;
        let written = super::set_join_space(
            &room,
            super::JoinKind::Space,
            &owned_room_id!("!b:example.org"),
            true,
        )
        .await;
        assert!(
            matches!(written, Err(super::RoomSettingsError::Changed)),
            "{written:?}"
        );
    }
}
