//! Knocks and invites, sent and received. A knock is `m.room.member` with membership `knock`,
//! answered by an invite or a kick. Sweeps across rooms read the store.

use matrix_sdk::ruma::events::room::member::{MembershipState, OriginalSyncRoomMemberEvent};
use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevels;
use matrix_sdk::ruma::{OwnedUserId, UserId};
use matrix_sdk::{Client, Room, RoomMemberships, RoomState};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

use super::members::MembersError;

#[derive(Clone, Debug)]
pub(crate) struct Knock {
    pub room_id: String,
    pub room_name: String,
    pub user_id: OwnedUserId,
    pub display_name: String,
    pub reason: Option<String>,
    pub can_accept: bool,
    pub can_decline: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct SentKnock {
    pub room_id: String,
    /// For a room the user isn't in this can be only the ID, and the room summary fills in the
    /// rest.
    pub name: String,
}

#[derive(Clone, Debug)]
pub(crate) struct SentInvite {
    pub room_id: String,
    pub room_name: String,
    pub user_id: OwnedUserId,
    pub display_name: String,
    pub can_cancel: bool,
}

/// Syncs the member list first: a room from the room list can have no members synced yet.
pub(crate) async fn room_knocks(room: &Room) -> Vec<Knock> {
    if let Err(error) = room.sync_members().await {
        tracing::warn!(%error, "failed to sync members before reading knocks");
    }
    let members = match room.members(RoomMemberships::KNOCK).await {
        Ok(members) => members,
        Err(error) => {
            tracing::warn!(%error, "failed to read room knocks");
            return Vec::new();
        }
    };
    knocks_from(room, &members).await
}

pub(crate) async fn all_knocks(client: &Client) -> Vec<Knock> {
    let mut out = Vec::new();
    for room in client.joined_rooms() {
        let Ok(members) = room.members_no_sync(RoomMemberships::KNOCK).await else {
            continue;
        };
        if members.is_empty() {
            continue;
        }
        out.extend(knocks_from(&room, &members).await);
    }
    sort_knocks(&mut out);
    out
}

pub(crate) async fn answerable_knocks(client: &Client) -> Vec<Knock> {
    all_knocks(client)
        .await
        .into_iter()
        .filter(|knock| knock.can_accept || knock.can_decline)
        .collect()
}

pub(crate) fn watch_knocks(client: &Client) -> UnboundedReceiver<()> {
    let (tx, rx) = unbounded_channel();
    client.add_event_handler(move |event: OriginalSyncRoomMemberEvent| {
        let tx = tx.clone();
        async move {
            let before = event
                .unsigned
                .prev_content
                .as_ref()
                .map(|content| &content.membership);
            if touches_knock(&event.content.membership, before) {
                tx.send(()).ok();
            }
        }
    });
    rx
}

fn touches_knock(now: &MembershipState, before: Option<&MembershipState>) -> bool {
    *now == MembershipState::Knock || before == Some(&MembershipState::Knock)
}

async fn knocks_from(room: &Room, members: &[matrix_sdk::room::RoomMember]) -> Vec<Knock> {
    if members.is_empty() {
        return Vec::new();
    }
    let power_levels = room.power_levels_or_default().await;
    let own = room.own_user_id().to_owned();
    let room_name = room_label(room);
    members
        .iter()
        .map(|member| {
            let target = member.user_id();
            Knock {
                room_id: room.room_id().to_string(),
                room_name: room_name.clone(),
                user_id: target.to_owned(),
                display_name: super::name_or_id(member.display_name(), target.as_str()),
                reason: reason_of(member.event().reason()),
                can_accept: can_invite(&power_levels, &own),
                can_decline: power_levels.user_can_kick_user(&own, target),
            }
        })
        .collect()
}

pub(crate) fn sent_knocks(client: &Client) -> Vec<SentKnock> {
    let mut out: Vec<SentKnock> = client
        .rooms()
        .into_iter()
        .filter(|room| room.state() == RoomState::Knocked)
        .map(|room| SentKnock {
            room_id: room.room_id().to_string(),
            name: room_label(&room),
        })
        .collect();
    out.sort_by_cached_key(|knock| knock.name.to_lowercase());
    out
}

pub(crate) async fn sent_invites(client: &Client) -> Vec<SentInvite> {
    let mut out = Vec::new();
    for room in client.joined_rooms() {
        let Ok(members) = room.members_no_sync(RoomMemberships::INVITE).await else {
            continue;
        };
        if members.is_empty() {
            continue;
        }
        let power_levels = room.power_levels_or_default().await;
        let own = room.own_user_id().to_owned();
        let room_name = room_label(&room);
        for member in members {
            let target = member.user_id();
            // Someone else's pending invite is withdrawn with a kick. Power decides.
            out.push(SentInvite {
                room_id: room.room_id().to_string(),
                room_name: room_name.clone(),
                user_id: target.to_owned(),
                display_name: super::name_or_id(member.display_name(), target.as_str()),
                can_cancel: power_levels.user_can_kick_user(&own, target),
            });
        }
    }
    out.sort_by(|a, b| {
        by_room_then_name(
            (&a.room_name, &a.display_name),
            (&b.room_name, &b.display_name),
        )
    });
    out
}

pub(crate) async fn containing_spaces(client: &Client, room_id: &str) -> Vec<String> {
    let mut names = Vec::new();
    for space in client
        .joined_rooms()
        .into_iter()
        .filter(|room| room.is_space())
    {
        if super::spaces::child_ids(&space).await.contains(room_id) {
            names.push(room_label(&space));
        }
    }
    names.sort_by_cached_key(|name| name.to_lowercase());
    names
}

pub(crate) async fn accept_knock(room: &Room, user_id: &UserId) -> Result<(), MembersError> {
    room.invite_user_by_id(user_id).await?;
    Ok(())
}

/// Refuses a knock or takes back an invite with a kick, as the spec does, so the user can ask
/// again. `Ok(false)`: it was already answered and nothing was sent.
pub(crate) async fn withdraw(room: &Room, user_id: &UserId) -> Result<bool, MembersError> {
    let answered = room
        .get_member_no_sync(user_id)
        .await?
        .is_some_and(|member| {
            !matches!(
                member.membership(),
                MembershipState::Invite | MembershipState::Knock
            )
        });
    if answered {
        return Ok(false);
    }
    room.kick_user(user_id, None).await?;
    Ok(true)
}

// Accepting a knock is an invitation, so this gates the accept button.
fn can_invite(power_levels: &RoomPowerLevels, user: &UserId) -> bool {
    power_levels.user_can_invite(user)
}

/// Falls back to the room ID, so the label is never empty and the row can be acted on.
pub(crate) fn room_label(room: &Room) -> String {
    let id = room.room_id().to_string();
    let name = room
        .cached_display_name()
        .map(|name| name.to_string())
        .or_else(|| room.name());
    super::room_name_or(name.as_deref().unwrap_or_default(), &id)
}

// The reason is trimmed and an empty one becomes `None`, so the row shows no empty line.
fn reason_of(reason: Option<&str>) -> Option<String> {
    reason
        .map(str::trim)
        .filter(|reason| !reason.is_empty())
        .map(ToOwned::to_owned)
}

fn by_room_then_name(a: (&str, &str), b: (&str, &str)) -> std::cmp::Ordering {
    a.0.to_lowercase()
        .cmp(&b.0.to_lowercase())
        .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
}

fn sort_knocks(knocks: &mut [Knock]) {
    knocks.sort_by(|a, b| {
        by_room_then_name(
            (&a.room_name, &a.display_name),
            (&b.room_name, &b.display_name),
        )
    });
}

#[cfg(test)]
mod tests {
    use super::{by_room_then_name, reason_of, sort_knocks, touches_knock, Knock};
    use matrix_sdk::ruma::events::room::member::MembershipState;

    #[test]
    fn knock_and_answer_touch_count() {
        assert!(touches_knock(&MembershipState::Knock, None));
        assert!(touches_knock(
            &MembershipState::Invite,
            Some(&MembershipState::Knock)
        ));
        assert!(touches_knock(
            &MembershipState::Leave,
            Some(&MembershipState::Knock)
        ));
        assert!(!touches_knock(
            &MembershipState::Join,
            Some(&MembershipState::Invite)
        ));
        assert!(!touches_knock(&MembershipState::Join, None));
    }
    use matrix_sdk::ruma::owned_user_id;

    fn knock(room: &str, name: &str) -> Knock {
        Knock {
            room_id: format!("!{room}:hs"),
            room_name: room.to_owned(),
            user_id: owned_user_id!("@alice:example.org"),
            display_name: name.to_owned(),
            reason: None,
            can_accept: true,
            can_decline: true,
        }
    }

    #[test]
    fn reason_trimmed_empty_is_none() {
        assert_eq!(
            reason_of(Some("  Let me in  ")).as_deref(),
            Some("Let me in")
        );
        assert_eq!(reason_of(Some("   ")), None);
        assert_eq!(reason_of(Some("")), None);
        assert_eq!(reason_of(None), None);
    }

    #[test]
    fn knocks_sort_by_room_person() {
        let mut knocks = vec![
            knock("Books", "Zoe"),
            knock("apples", "Bob"),
            knock("Books", "ana"),
        ];
        sort_knocks(&mut knocks);
        let order: Vec<_> = knocks
            .iter()
            .map(|k| format!("{}/{}", k.room_name, k.display_name))
            .collect();
        assert_eq!(order, ["apples/Bob", "Books/ana", "Books/Zoe"]);
    }

    #[test]
    fn invites_sort_by_room_person() {
        let mut sent = [("Books", "Zoe"), ("apples", "Bob"), ("Books", "ana")];
        sent.sort_by(|a, b| by_room_then_name(*a, *b));
        let order: Vec<_> = sent
            .iter()
            .map(|(room, name)| format!("{room}/{name}"))
            .collect();
        assert_eq!(order, ["apples/Bob", "Books/ana", "Books/Zoe"]);
    }

    #[test]
    fn one_room_orders_by_person() {
        assert_eq!(
            by_room_then_name(("Books", "ana"), ("Books", "Zoe")),
            std::cmp::Ordering::Less
        );
        assert_eq!(
            by_room_then_name(("Books", "ana"), ("books", "ana")),
            std::cmp::Ordering::Equal
        );
    }
}

#[cfg(test)]
mod sdk_tests {
    use std::collections::BTreeMap;

    use matrix_sdk::ruma::events::room::member::{MembershipState, RoomMemberEventContent};
    use matrix_sdk::ruma::{int, room_id, user_id, RoomVersionId};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::{async_test, JoinedRoomBuilder};

    use super::room_knocks;

    #[async_test]
    async fn test_knock_reads_reason_answer_power() {
        let room_id = room_id!("!room:localhost");
        let stranger = user_id!("@stranger:localhost");

        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let own = client
            .user_id()
            .expect("the client is signed in")
            .to_owned();
        let room = server.sync_joined_room(&client, room_id).await;

        let f = EventFactory::new().room(room_id);
        let mut levels = BTreeMap::from([(own.clone(), int!(100))]);
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(room_id)
                    .add_state_event(f.create(&own, RoomVersionId::V11))
                    .add_state_event(
                        f.power_levels()
                            .set_users(std::mem::take(&mut levels))
                            .sender(&own),
                    ),
            )
            .await;

        let mut content = RoomMemberEventContent::new(MembershipState::Knock);
        content.reason = Some("  I read the topic  ".to_owned());
        content.displayname = Some("Stranger".to_owned());
        let knocking = f
            .event(content)
            .sender(stranger)
            .state_key(stranger)
            .into_raw();
        let joined = f
            .event(RoomMemberEventContent::new(MembershipState::Join))
            .sender(&own)
            .state_key(own.as_str())
            .into_raw();
        server
            .mock_get_members()
            .ok(vec![joined, knocking])
            .mount()
            .await;

        let knocks = room_knocks(&room).await;

        assert_eq!(knocks.len(), 1);
        let knock = &knocks[0];
        assert_eq!(knock.user_id, stranger);
        assert_eq!(knock.display_name, "Stranger");
        assert_eq!(knock.reason.as_deref(), Some("I read the topic"));
        assert!(knock.can_accept, "an administrator can invite");
        assert!(knock.can_decline, "an administrator can kick");
    }

    #[async_test]
    async fn test_powerless_member_cannot_answer() {
        let room_id = room_id!("!room:localhost");
        let stranger = user_id!("@stranger:localhost");
        let admin = user_id!("@admin:localhost");

        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room = server.sync_joined_room(&client, room_id).await;

        let f = EventFactory::new().room(room_id);
        let mut levels = BTreeMap::from([(admin.to_owned(), int!(100))]);
        let mut power_levels = f.power_levels().set_users(std::mem::take(&mut levels));
        power_levels = power_levels.sender(admin);
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(room_id)
                    .add_state_event(f.create(admin, RoomVersionId::V11))
                    .add_state_event(power_levels),
            )
            .await;

        let knocking = f
            .event(RoomMemberEventContent::new(MembershipState::Knock))
            .sender(stranger)
            .state_key(stranger)
            .into_raw();
        server.mock_get_members().ok(vec![knocking]).mount().await;

        let knocks = room_knocks(&room).await;
        assert_eq!(knocks.len(), 1);
        // The row still shows so the user knows someone is waiting, but without buttons.
        assert!(!knocks[0].can_decline, "a member can't kick");
        assert_eq!(knocks[0].display_name, "@stranger:localhost");
    }

    #[async_test]
    async fn test_joined_invitee_not_kicked() {
        let room_id = room_id!("!room:localhost");
        let friend = user_id!("@bob:localhost");
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let f = EventFactory::new().room(room_id);
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(room_id).add_state_event(
                    f.event(RoomMemberEventContent::new(MembershipState::Join))
                        .sender(friend)
                        .state_key(friend),
                ),
            )
            .await;
        let room = client.get_room(room_id).expect("the room");
        server.mock_kick_user().ok().expect(0).mount().await;

        // Nothing is left to take back: no kick, and `false` tells the row nothing was sent.
        assert!(matches!(super::withdraw(&room, friend).await, Ok(false)));
    }

    #[async_test]
    async fn test_pending_invite_kicked() {
        let room_id = room_id!("!room:localhost");
        let friend = user_id!("@bob:localhost");
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let f = EventFactory::new().room(room_id);
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(room_id).add_state_event(
                    f.event(RoomMemberEventContent::new(MembershipState::Invite))
                        .sender(friend)
                        .state_key(friend),
                ),
            )
            .await;
        let room = client.get_room(room_id).expect("the room");
        server.mock_kick_user().ok().expect(1).mount().await;

        assert!(matches!(super::withdraw(&room, friend).await, Ok(true)));
    }
}
