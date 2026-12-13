//! Room summary (MSC3266, stable in Matrix 1.15) of a room, joined or not.
//! The SDK has no wrapper, so this sends the ruma endpoint with `client.send`.

use matrix_sdk::ruma::api::client::room::get_summary;
use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::room::{JoinRuleSummary, RoomSummary as SdkSummary, RoomType};
use matrix_sdk::ruma::{OwnedMxcUri, OwnedServerName, RoomOrAliasId};
use matrix_sdk::Client;

use super::support::{self, Endpoint, Verdict};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts, not a state"
)]
pub(crate) struct RoomSummary {
    pub room_id: String,
    /// Name, else canonical alias, else room ID. Never empty.
    pub name: String,
    pub topic: String,
    pub avatar_url: Option<OwnedMxcUri>,
    pub members: u64,
    pub join_rule: JoinRule,
    pub is_space: bool,
    pub encrypted: bool,
    pub membership: Option<Membership>,
    pub allowed_room_ids: Vec<String>,
    pub room_version: Option<String>,
    pub guest_can_join: bool,
    pub world_readable: bool,
    pub canonical_alias: Option<String>,
}

pub(crate) use crate::domain::directory::JoinRule;
use crate::domain::directory::Membership;

impl RoomSummary {
    pub(crate) fn to_public_room(&self) -> Option<crate::domain::directory::PublicRoom> {
        let room_id = matrix_sdk::ruma::OwnedRoomId::try_from(self.room_id.as_str()).ok()?;
        Some(crate::domain::directory::PublicRoom {
            room_id,
            alias: self
                .canonical_alias
                .as_deref()
                .and_then(|alias| alias.try_into().ok()),
            display_name: self.name.clone(),
            topic: self.topic.clone(),
            members: self.members,
            avatar_url: self.avatar_url.clone(),
            world_readable: self.world_readable,
            guest_can_join: self.guest_can_join,
            join_rule: self.join_rule,
            is_space: self.is_space,
        })
    }
}

/// `Unsupported` means the homeserver has no endpoint or doesn't describe the room (not a room with
/// no topic), and the UI falls back to the plain card.
#[derive(Debug)]
pub(crate) enum SummaryResult {
    Unsupported,
    /// Failed for another reason, such as a rate limit. The next request asks again.
    Unavailable,
    Summary(Box<RoomSummary>),
}

/// `via` names servers that can peek, as in an invite to a remote room. See [`super::support`].
pub(crate) async fn room_summary(
    client: &Client,
    room_id_or_alias: &RoomOrAliasId,
    via: Vec<OwnedServerName>,
) -> SummaryResult {
    let homeserver = client.homeserver().to_string();
    if support::not_served(&homeserver, Endpoint::RoomSummary) {
        return SummaryResult::Unsupported;
    }
    let request = get_summary::v1::Request::new(room_id_or_alias.to_owned(), via);
    match client.send(request).await {
        Ok(response) => {
            support::record(&homeserver, Endpoint::RoomSummary, Verdict::Served);
            SummaryResult::Summary(Box::new(summarize(
                &response.summary,
                response.membership.as_ref(),
            )))
        }
        Err(error) => {
            use matrix_sdk::ruma::api::error::ErrorKind;
            if support::is_unrecognized(&error) {
                support::record(&homeserver, Endpoint::RoomSummary, Verdict::NotServed);
                SummaryResult::Unsupported
            } else if matches!(error.client_api_error_kind(), Some(ErrorKind::NotFound)) {
                tracing::debug!("homeserver has no summary of room");
                SummaryResult::Unsupported
            } else {
                tracing::warn!(%error, "room summary request failed");
                SummaryResult::Unavailable
            }
        }
    }
}

fn summarize(summary: &SdkSummary, membership: Option<&MembershipState>) -> RoomSummary {
    let name = super::shown_name(summary.name.as_deref())
        .or_else(|| summary.canonical_alias.as_ref().map(ToString::to_string))
        .unwrap_or_else(|| summary.room_id.to_string());
    RoomSummary {
        room_id: summary.room_id.to_string(),
        name,
        topic: super::clean_topic(summary.topic.as_deref().unwrap_or_default()),
        avatar_url: summary.avatar_url.clone(),
        members: summary.num_joined_members.into(),
        join_rule: join_rule_of(&summary.join_rule),
        is_space: summary.room_type == Some(RoomType::Space),
        encrypted: summary.encryption.is_some(),
        membership: membership.and_then(|state| Membership::from_state(state.as_str())),
        allowed_room_ids: allowed_rooms(&summary.join_rule),
        room_version: summary.room_version.as_ref().map(ToString::to_string),
        guest_can_join: summary.guest_can_join,
        world_readable: summary.world_readable,
        canonical_alias: summary.canonical_alias.as_ref().map(ToString::to_string),
    }
}

fn allowed_rooms(rule: &JoinRuleSummary) -> Vec<String> {
    match rule {
        JoinRuleSummary::Restricted(restricted) | JoinRuleSummary::KnockRestricted(restricted) => {
            restricted
                .allowed_room_ids
                .iter()
                .map(ToString::to_string)
                .collect()
        }
        _ => Vec::new(),
    }
}

fn join_rule_of(rule: &JoinRuleSummary) -> JoinRule {
    match rule {
        JoinRuleSummary::Public => JoinRule::Public,
        JoinRuleSummary::Invite => JoinRule::Invite,
        JoinRuleSummary::Knock => JoinRule::Knock,
        JoinRuleSummary::Restricted(_) => JoinRule::Restricted,
        JoinRuleSummary::KnockRestricted(_) => JoinRule::KnockRestricted,
        // "Private" is reserved and unimplemented in the spec, and a custom rule is one a later
        // spec added. No label fits either.
        _ => JoinRule::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::{join_rule_of, summarize, JoinRule};
    use matrix_sdk::ruma::room::{JoinRuleSummary, RestrictedSummary, RoomSummary as SdkSummary};
    use matrix_sdk::ruma::{owned_room_alias_id, owned_room_id, UInt};

    fn summary() -> SdkSummary {
        SdkSummary::new(
            owned_room_id!("!a:localhost"),
            JoinRuleSummary::Public,
            false,
            UInt::from(7u8),
            false,
        )
    }

    #[test]
    fn summary_copies_name_topic_members() {
        let mut sdk = summary();
        sdk.name = Some("Book club".to_owned());
        sdk.topic = Some("What we read".to_owned());
        let out = summarize(&sdk, None);
        assert_eq!(out.name, "Book club");
        assert_eq!(out.topic, "What we read");
        assert_eq!(out.members, 7);
        assert_eq!(out.join_rule, JoinRule::Public);
        assert!(!out.is_space);
        assert!(!out.encrypted);
    }

    #[test]
    fn nameless_room_alias_then_id() {
        let mut sdk = summary();
        sdk.canonical_alias = Some(owned_room_alias_id!("#books:localhost"));
        assert_eq!(summarize(&sdk, None).name, "#books:localhost");

        sdk.name = Some("   ".to_owned());
        assert_eq!(summarize(&sdk, None).name, "#books:localhost");

        let bare = summarize(&summary(), None);
        assert_eq!(bare.name, "!a:localhost");
        assert_eq!(bare.topic, "", "no topic");
        assert!(bare.avatar_url.is_none());
    }

    #[test]
    fn summary_has_membership_rooms_version() {
        use matrix_sdk::ruma::events::room::member::MembershipState;
        use matrix_sdk::ruma::RoomVersionId;
        let restricted = RestrictedSummary::new(vec![owned_room_id!("!space:localhost")]);
        let mut sdk = SdkSummary::new(
            owned_room_id!("!a:localhost"),
            JoinRuleSummary::KnockRestricted(restricted),
            true,
            UInt::from(1u8),
            true,
        );
        sdk.room_version = Some(RoomVersionId::V11);
        sdk.canonical_alias = Some(owned_room_alias_id!("#a:localhost"));
        let out = summarize(&sdk, Some(&MembershipState::Ban));
        assert_eq!(
            out.membership,
            Some(crate::domain::directory::Membership::Ban)
        );
        assert_eq!(out.allowed_room_ids, ["!space:localhost"]);
        assert_eq!(out.room_version.as_deref(), Some("11"));
        assert!(out.guest_can_join && out.world_readable);
        assert_eq!(out.canonical_alias.as_deref(), Some("#a:localhost"));
        let custom = summarize(&sdk, Some(&MembershipState::from("xyz.other")));
        assert_eq!(custom.membership, None, "unknown membership");
        assert!(summarize(&summary(), None).allowed_room_ids.is_empty());
    }

    #[test]
    fn summary_row_drops_bad_id() {
        let mut sdk = summary();
        sdk.canonical_alias = Some(owned_room_alias_id!("#a:localhost"));
        let row = summarize(&sdk, None).to_public_room().expect("a row");
        assert_eq!(row.room_id.as_str(), "!a:localhost");
        assert_eq!(
            row.alias.as_ref().map(ToString::to_string).as_deref(),
            Some("#a:localhost")
        );
        assert_eq!(row.members, 7);
        let broken = super::RoomSummary {
            room_id: "not an id".to_owned(),
            ..super::RoomSummary::default()
        };
        assert!(broken.to_public_room().is_none());
    }

    #[test]
    fn space_is_marked_as_one() {
        let mut sdk = summary();
        sdk.room_type = Some(matrix_sdk::ruma::room::RoomType::Space);
        assert!(summarize(&sdk, None).is_space);
    }

    #[test]
    fn every_join_rule_gets_words() {
        let restricted = RestrictedSummary::new(Vec::new());
        for (rule, expected) in [
            (JoinRuleSummary::Public, JoinRule::Public),
            (JoinRuleSummary::Invite, JoinRule::Invite),
            (JoinRuleSummary::Knock, JoinRule::Knock),
            (
                JoinRuleSummary::Restricted(restricted.clone()),
                JoinRule::Restricted,
            ),
            (
                JoinRuleSummary::KnockRestricted(restricted),
                JoinRule::KnockRestricted,
            ),
            (JoinRuleSummary::Private, JoinRule::Unknown),
        ] {
            assert_eq!(join_rule_of(&rule), expected);
        }
        for rule in [
            JoinRule::Public,
            JoinRule::Invite,
            JoinRule::Knock,
            JoinRule::Restricted,
            JoinRule::KnockRestricted,
            JoinRule::Unknown,
        ] {
            assert!(!rule.label().is_empty());
        }
    }
}

#[cfg(test)]
mod sdk_tests {
    use matrix_sdk::ruma::{room_id, RoomOrAliasId};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::{room_summary, SummaryResult};

    fn room() -> &'static RoomOrAliasId {
        <&RoomOrAliasId>::from(room_id!("!summary:localhost"))
    }

    #[async_test]
    async fn test_no_endpoint_asked_once() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path_regex(r"summary"))
            .respond_with(ResponseTemplate::new(404).set_body_json(serde_json::json!({
                "errcode": "M_UNRECOGNIZED",
                "error": "Unrecognized request",
            })))
            .expect(1)
            .mount(server.server())
            .await;

        for _ in 0..2 {
            let answer = room_summary(&client, room(), Vec::new()).await;
            assert!(matches!(answer, SummaryResult::Unsupported));
        }
    }

    #[async_test]
    async fn test_not_found_skips_to_next() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path_regex(r"summary"))
            .respond_with(ResponseTemplate::new(404).set_body_json(serde_json::json!({
                "errcode": "M_NOT_FOUND",
                "error": "Room not found",
            })))
            .expect(2)
            .mount(server.server())
            .await;

        for _ in 0..2 {
            let answer = room_summary(&client, room(), Vec::new()).await;
            assert!(matches!(answer, SummaryResult::Unsupported));
        }
    }

    // A server error or refusal isn't a verdict on the endpoint. The next room is still asked.
    #[async_test]
    async fn test_failed_summary_unavailable_not_kept() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path_regex(r"summary"))
            .respond_with(ResponseTemplate::new(500).set_body_json(serde_json::json!({
                "errcode": "M_UNKNOWN",
                "error": "Internal server error",
            })))
            .expect(2)
            .mount(server.server())
            .await;

        for _ in 0..2 {
            let answer = room_summary(&client, room(), Vec::new()).await;
            assert!(matches!(answer, SummaryResult::Unavailable));
        }
        let homeserver = client.homeserver().to_string();
        assert!(!crate::matrix::support::not_served(
            &homeserver,
            crate::matrix::support::Endpoint::RoomSummary
        ));
    }

    #[async_test]
    async fn test_summary_with_membership_is_read() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path_regex(r"summary"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "room_id": "!summary:localhost",
                "num_joined_members": 4,
                "world_readable": true,
                "guest_can_join": false,
                "join_rule": "restricted",
                "allowed_room_ids": ["!s:localhost"],
                "membership": "leave",
                "room_version": "10",
            })))
            .mount(server.server())
            .await;

        let SummaryResult::Summary(summary) = room_summary(&client, room(), Vec::new()).await
        else {
            panic!("a summary");
        };
        assert_eq!(
            summary.membership,
            Some(crate::domain::directory::Membership::Leave)
        );
        assert_eq!(summary.allowed_room_ids, ["!s:localhost"]);
        assert_eq!(summary.room_version.as_deref(), Some("10"));
        assert!(summary.world_readable);
    }

    #[async_test]
    async fn test_forbidden_summary_is_unavailable() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path_regex(r"summary"))
            .respond_with(ResponseTemplate::new(403).set_body_json(serde_json::json!({
                "errcode": "M_FORBIDDEN",
                "error": "You can't see this room",
            })))
            .mount(server.server())
            .await;

        let answer = room_summary(&client, room(), Vec::new()).await;
        assert!(matches!(answer, SummaryResult::Unavailable));
    }
}
