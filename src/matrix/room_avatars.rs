//! Keeps per-room avatars and names across an account avatar change, which homeservers write into
//! every member event. [`keep`] restores them and watches [`LATE_WRITE_WAIT`] for late writes.

use crate::support::generation::SharedGeneration;
use std::sync::Mutex;
use std::time::Duration;

use matrix_sdk::event_handler::EventHandlerHandle;
use matrix_sdk::ruma::events::room::member::{
    MembershipState, OriginalSyncRoomMemberEvent, RoomMemberEventContent,
};
use matrix_sdk::ruma::{MxcUri, OwnedMxcUri, OwnedRoomId};
use matrix_sdk::{Client, Room};

const LATE_WRITE_WAIT: Duration = Duration::from_secs(120);

// A new `keep` ends the previous watch so two watches don't write against each other.
static WATCH: Mutex<Option<(u64, Client, EventHandlerHandle)>> = Mutex::new(None);
static WATCH_NUMBER: SharedGeneration = SharedGeneration::new();

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KeptProfile {
    pub room_id: OwnedRoomId,
    pub room_name: String,
    pub avatar: OwnedMxcUri,
    pub name: Option<String>,
}

fn has_own_avatar(member: Option<&MxcUri>, account: Option<&MxcUri>) -> bool {
    member.is_some_and(|member| Some(member) != account)
}

fn restored(
    mut current: RoomMemberEventContent,
    kept: &KeptProfile,
) -> Option<RoomMemberEventContent> {
    if current.avatar_url.as_ref() == Some(&kept.avatar) && current.displayname == kept.name {
        return None;
    }
    current.avatar_url = Some(kept.avatar.clone());
    current.displayname.clone_from(&kept.name);
    Some(current)
}

// Homeserver reads at once, for rooms the store can't answer for.
const AT_ONCE: usize = 8;

/// Rooms whose avatar differs from the account avatar. Errors if either avatar can't be read.
pub(crate) async fn own_room_avatars(client: &Client) -> Result<Vec<KeptProfile>, String> {
    use futures_util::StreamExt;
    let Some(me) = client.user_id().map(ToOwned::to_owned) else {
        return Ok(Vec::new());
    };
    let account = super::account::account_avatar_url(client)
        .await
        .map_err(|error| crate::support::net::describe_sdk(&error))?;
    let mut found = Vec::new();
    let mut unstored = Vec::new();
    for room in client.joined_rooms() {
        match room.get_member_no_sync(&me).await {
            Ok(Some(member)) if *member.membership() == MembershipState::Join => found.push((
                room,
                member.avatar_url().map(ToOwned::to_owned),
                member.display_name().map(ToOwned::to_owned),
            )),
            // A skipped room would lose its picture, so the homeserver answers for it. A joined
            // room can still hold the invite or the old leave it was joined from.
            _ => unstored.push(room),
        }
    }
    let asked: Vec<_> = futures_util::stream::iter(unstored)
        .map(|room| {
            let me = &me;
            async move {
                let content = own_member(&room, me).await;
                (room, content)
            }
        })
        .buffer_unordered(AT_ONCE)
        .collect()
        .await;
    for (room, content) in asked {
        if let Some(content) = content? {
            found.push((room, content.avatar_url, content.displayname));
        }
    }
    let mut kept: Vec<KeptProfile> = found
        .into_iter()
        .filter_map(|(room, avatar, name)| {
            let avatar =
                avatar.filter(|avatar| has_own_avatar(Some(avatar), account.as_deref()))?;
            Some(KeptProfile {
                room_id: room.room_id().to_owned(),
                room_name: super::requests::room_label(&room),
                avatar,
                name,
            })
        })
        .collect();
    kept.sort_by(|a, b| a.room_name.cmp(&b.room_name));
    Ok(kept)
}

// `None` where the account has no joined member event: none at all (`M_NOT_FOUND`), a room it
// may no longer read (`M_FORBIDDEN`, a leave sync hasn't brought yet), or a leave or ban.
async fn own_member(
    room: &Room,
    me: &matrix_sdk::ruma::UserId,
) -> Result<Option<RoomMemberEventContent>, String> {
    use matrix_sdk::ruma::api::client::state::get_state_event_for_key;
    use matrix_sdk::ruma::api::error::ErrorKind;
    use matrix_sdk::ruma::events::StateEventType;
    let request = get_state_event_for_key::v3::Request::new(
        room.room_id().to_owned(),
        StateEventType::RoomMember,
        me.to_string(),
    );
    match room.client().send(request).await {
        Ok(response) => {
            serde_json::from_str::<RoomMemberEventContent>(response.event_or_content.get())
                .map(|content| (content.membership == MembershipState::Join).then_some(content))
                .map_err(|error| error.to_string())
        }
        Err(error)
            if matches!(
                error.client_api_error_kind(),
                Some(ErrorKind::NotFound | ErrorKind::Forbidden)
            ) =>
        {
            Ok(None)
        }
        Err(error) => Err(crate::support::net::describe_http(&error)),
    }
}

/// Writes each kept picture and name back, one room at a time, and returns the names of rooms it
/// couldn't write. Reads the member event from the homeserver, as the store can hold the old one.
pub(crate) async fn keep(client: &Client, kept: &[KeptProfile]) -> Vec<String> {
    // The watch starts before `keep_one` reads each member event, so no late write falls between.
    match super::account::account_avatar_url(client).await {
        Ok(Some(account)) => start_watch(client, kept.to_vec(), account),
        Ok(None) => {}
        Err(error) => {
            let error = crate::support::net::describe_sdk(&error);
            tracing::warn!(%error, "failed to read new account picture");
        }
    }
    let mut missed = Vec::new();
    for profile in kept {
        if let Err(error) = keep_one(client, profile).await {
            tracing::warn!(
                %error,
                room = crate::logging::scoped(&profile.room_id),
                "failed to keep room picture"
            );
            missed.push(profile.room_name.clone());
        }
    }
    missed
}

fn is_late_write(content: &RoomMemberEventContent, account: &MxcUri) -> bool {
    content.membership == MembershipState::Join && content.avatar_url.as_deref() == Some(account)
}

fn start_watch(client: &Client, kept: Vec<KeptProfile>, account: OwnedMxcUri) {
    let number = WATCH_NUMBER.bump();
    let handle = watch_late_writes(client, kept, account);
    let before = WATCH
        .lock()
        .map(|mut watch| watch.replace((number, client.clone(), handle)))
        .unwrap_or_default();
    if let Some((_, client, handle)) = before {
        client.remove_event_handler(handle);
    }
    crate::support::runtime::spawn_detached(async move {
        tokio::time::sleep(LATE_WRITE_WAIT).await;
        let ended = WATCH.lock().ok().and_then(|mut watch| {
            if watch.as_ref().is_some_and(|(held, _, _)| *held == number) {
                watch.take()
            } else {
                None
            }
        });
        if let Some((_, client, handle)) = ended {
            client.remove_event_handler(handle);
        }
    });
}

// The restored event starts no second write. Runs on its own task: a handler runs inside the
// sync and a request there would block it.
fn watch_late_writes(
    client: &Client,
    kept: Vec<KeptProfile>,
    account: OwnedMxcUri,
) -> EventHandlerHandle {
    client.add_event_handler(move |event: OriginalSyncRoomMemberEvent, room: Room| {
        let write = kept
            .iter()
            .find(|profile| profile.room_id == room.room_id())
            .filter(|_| event.state_key == room.own_user_id())
            .filter(|_| is_late_write(&event.content, &account))
            .and_then(|profile| {
                restored(event.content, profile).map(|content| (profile.clone(), content))
            });
        if let Some((profile, content)) = write {
            crate::support::runtime::spawn_detached(async move {
                let me = room.own_user_id().to_owned();
                if let Err(error) = room.send_state_event_for_key(&me, content).await {
                    tracing::warn!(
                        %error,
                        room = crate::logging::scoped(&profile.room_id),
                        "failed to keep room picture after late write"
                    );
                }
            });
        }
        async {}
    })
}

async fn keep_one(
    client: &Client,
    profile: &KeptProfile,
) -> Result<(), super::members::MembersError> {
    let room = client
        .get_room(&profile.room_id)
        .ok_or(super::members::MembersError::OwnMemberUnknown)?;
    let me = room.own_user_id().to_owned();
    let current = super::members::fetch_own_member(&room, &me).await?;
    if let Some(content) = restored(current, profile) {
        room.send_state_event_for_key(&me, content).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::ruma::events::room::member::MembershipState;
    use matrix_sdk::ruma::{mxc_uri, owned_mxc_uri, owned_room_id};

    fn kept() -> KeptProfile {
        KeptProfile {
            room_id: owned_room_id!("!kitchen:localhost"),
            room_name: "Kitchen Table".to_owned(),
            avatar: owned_mxc_uri!("mxc://localhost/room"),
            name: Some("Sam in the kitchen".to_owned()),
        }
    }

    fn member(avatar: &str, name: &str) -> RoomMemberEventContent {
        let mut content = RoomMemberEventContent::new(MembershipState::Join);
        content.avatar_url = Some(avatar.into());
        content.displayname = Some(name.to_owned());
        content
    }

    #[test]
    fn own_picture_differs_from_account() {
        let room = mxc_uri!("mxc://localhost/room");
        let account = mxc_uri!("mxc://localhost/account");
        assert!(has_own_avatar(Some(room), Some(account)));
        assert!(has_own_avatar(Some(room), None));
        assert!(!has_own_avatar(Some(account), Some(account)));
        assert!(!has_own_avatar(None, Some(account)));
        assert!(!has_own_avatar(None, None));
    }

    #[test]
    fn write_restores_picture_name() {
        let overwritten = member("mxc://localhost/new", "Sam");
        let back = restored(overwritten, &kept()).expect("a write");
        assert_eq!(
            back.avatar_url,
            Some(owned_mxc_uri!("mxc://localhost/room"))
        );
        assert_eq!(back.displayname.as_deref(), Some("Sam in the kitchen"));
        assert_eq!(back.membership, MembershipState::Join);
    }

    #[test]
    fn late_write_is_picture_join() {
        let account = mxc_uri!("mxc://localhost/new");
        assert!(is_late_write(
            &member("mxc://localhost/new", "Sam"),
            account
        ));
        assert!(!is_late_write(
            &member("mxc://localhost/mine", "Sam"),
            account
        ));
        let mut leave = member("mxc://localhost/new", "Sam");
        leave.membership = MembershipState::Leave;
        assert!(!is_late_write(&leave, account));
        let mut bare = member("mxc://localhost/new", "Sam");
        bare.avatar_url = None;
        assert!(!is_late_write(&bare, account));
    }

    #[test]
    fn unwritten_room_needs_no_write() {
        let untouched = member("mxc://localhost/room", "Sam in the kitchen");
        assert!(restored(untouched, &kept()).is_none());
    }

    #[test]
    fn nameless_room_restores_no_name() {
        let profile = KeptProfile {
            name: None,
            ..kept()
        };
        let back = restored(member("mxc://localhost/new", "Sam"), &profile).expect("a write");
        assert_eq!(back.displayname, None);
    }

    mod with_a_homeserver {
        use matrix_sdk::ruma::events::room::member::{MembershipState, RoomMemberEventContent};
        use matrix_sdk::ruma::events::StateEventType;
        use matrix_sdk::ruma::{owned_event_id, owned_mxc_uri, room_id};
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use matrix_sdk_test::event_factory::EventFactory;
        use matrix_sdk_test::{async_test, JoinedRoomBuilder};
        use wiremock::matchers::{method, path_regex};
        use wiremock::{Mock, ResponseTemplate};

        use super::super::{keep, own_room_avatars, KeptProfile};

        fn answer_member(avatar: &str, name: &str) -> Mock {
            Mock::given(method("GET"))
                .and(path_regex(r"/state/m\.room\.member/"))
                .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "membership": "join",
                    "displayname": name,
                    "avatar_url": avatar,
                })))
        }

        async fn answer_account(server: &MatrixMockServer, avatar: &str) {
            Mock::given(method("GET"))
                .and(path_regex(r"/profile/.*/avatar_url"))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_json(serde_json::json!({ "avatar_url": avatar })),
                )
                .mount(server.server())
                .await;
        }

        async fn member_puts(server: &MatrixMockServer, at_least: usize) -> usize {
            let count = || async {
                server
                    .server()
                    .received_requests()
                    .await
                    .unwrap_or_default()
                    .iter()
                    .filter(|request| {
                        request.method.as_str() == "PUT"
                            && request.url.path().contains("/state/m.room.member/")
                    })
                    .count()
            };
            for _ in 0..50 {
                if count().await >= at_least.max(1) {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            count().await
        }

        fn own_member(
            room: &matrix_sdk::ruma::RoomId,
            me: &matrix_sdk::ruma::UserId,
            avatar: &str,
            membership: MembershipState,
        ) -> matrix_sdk::ruma::serde::Raw<matrix_sdk::ruma::events::AnySyncStateEvent> {
            let mut content = RoomMemberEventContent::new(membership);
            content.avatar_url = Some(avatar.into());
            content.displayname = Some("Sam".to_owned());
            EventFactory::new()
                .room(room)
                .event(content)
                .sender(me)
                .state_key(me.as_str())
                .into_raw()
        }

        fn kitchen() -> KeptProfile {
            KeptProfile {
                room_id: room_id!("!kitchen:localhost").to_owned(),
                room_name: "Kitchen Table".to_owned(),
                avatar: owned_mxc_uri!("mxc://localhost/room"),
                name: Some("Sam in the kitchen".to_owned()),
            }
        }

        #[async_test]
        async fn test_homeserver_write_restores_picture() {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            server
                .sync_joined_room(&client, room_id!("!kitchen:localhost"))
                .await;
            answer_member("mxc://localhost/new", "Sam")
                .mount(server.server())
                .await;
            server
                .mock_room_send_state()
                .for_type(StateEventType::RoomMember)
                .body_matches_partial_json(serde_json::json!({
                    "membership": "join",
                    "displayname": "Sam in the kitchen",
                    "avatar_url": "mxc://localhost/room",
                }))
                .ok(owned_event_id!("$member"))
                .mock_once()
                .mount()
                .await;

            assert!(keep(&client, &[kitchen()]).await.is_empty());
        }

        #[async_test]
        async fn test_unwritten_room_sends_no_event() {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            server
                .sync_joined_room(&client, room_id!("!kitchen:localhost"))
                .await;
            answer_member("mxc://localhost/room", "Sam in the kitchen")
                .mount(server.server())
                .await;
            server
                .mock_room_send_state()
                .ok(owned_event_id!("$member"))
                .never()
                .mount()
                .await;

            assert!(keep(&client, &[kitchen()]).await.is_empty());
        }

        #[async_test]
        async fn test_late_homeserver_write_restores_picture() {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            let me = client.user_id().expect("signed in").to_owned();
            let kitchen_id = room_id!("!kitchen:localhost");
            server.sync_joined_room(&client, kitchen_id).await;
            answer_member("mxc://localhost/room", "Sam in the kitchen")
                .mount(server.server())
                .await;
            server
                .mock_room_send_state()
                .for_type(StateEventType::RoomMember)
                .body_matches_partial_json(serde_json::json!({
                    "displayname": "Sam in the kitchen",
                    "avatar_url": "mxc://localhost/room",
                }))
                .ok(owned_event_id!("$member"))
                .mock_once()
                .mount()
                .await;

            answer_account(&server, "mxc://localhost/new").await;
            assert!(keep(&client, &[kitchen()]).await.is_empty());

            let late = own_member(
                kitchen_id,
                &me,
                "mxc://localhost/new",
                MembershipState::Join,
            );
            server
                .sync_room(
                    &client,
                    JoinedRoomBuilder::new(kitchen_id).add_state_event(late),
                )
                .await;
            assert_eq!(member_puts(&server, 1).await, 1);
        }

        #[async_test]
        async fn test_own_leave_picture_sends_nothing() {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            let me = client.user_id().expect("signed in").to_owned();
            let kitchen_id = room_id!("!kitchen:localhost");
            server.sync_joined_room(&client, kitchen_id).await;
            answer_member("mxc://localhost/room", "Sam in the kitchen")
                .mount(server.server())
                .await;
            answer_account(&server, "mxc://localhost/new").await;
            server
                .mock_room_send_state()
                .ok(owned_event_id!("$member"))
                .mount()
                .await;

            assert!(keep(&client, &[kitchen()]).await.is_empty());
            for (avatar, membership) in [
                ("mxc://localhost/mine", MembershipState::Join),
                ("mxc://localhost/new", MembershipState::Leave),
            ] {
                let event = own_member(kitchen_id, &me, avatar, membership);
                server
                    .sync_room(
                        &client,
                        JoinedRoomBuilder::new(kitchen_id).add_state_event(event),
                    )
                    .await;
            }
            assert_eq!(member_puts(&server, 0).await, 0);
        }

        #[async_test]
        async fn test_other_member_event_no_write() {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            let kitchen_id = room_id!("!kitchen:localhost");
            server.sync_joined_room(&client, kitchen_id).await;
            answer_member("mxc://localhost/room", "Sam in the kitchen")
                .mount(server.server())
                .await;
            server
                .mock_room_send_state()
                .ok(owned_event_id!("$member"))
                .never()
                .mount()
                .await;

            assert!(keep(&client, &[kitchen()]).await.is_empty());

            let other = matrix_sdk::ruma::user_id!("@alice:localhost");
            let mut content = RoomMemberEventContent::new(MembershipState::Join);
            content.avatar_url = Some("mxc://localhost/alice".into());
            let event = EventFactory::new()
                .room(kitchen_id)
                .event(content)
                .sender(other)
                .state_key(other.as_str())
                .into_raw();
            server
                .sync_room(
                    &client,
                    JoinedRoomBuilder::new(kitchen_id).add_state_event(event),
                )
                .await;
        }

        #[async_test]
        async fn test_room_that_refuses_is_named() {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            server
                .sync_joined_room(&client, room_id!("!kitchen:localhost"))
                .await;
            Mock::given(method("GET"))
                .and(path_regex(r"/state/m\.room\.member/"))
                .respond_with(ResponseTemplate::new(500))
                .mount(server.server())
                .await;
            let gone = KeptProfile {
                room_id: room_id!("!gone:localhost").to_owned(),
                room_name: "Gone".to_owned(),
                ..kitchen()
            };

            assert_eq!(
                keep(&client, &[kitchen(), gone]).await,
                vec!["Kitchen Table".to_owned(), "Gone".to_owned()]
            );
        }

        #[async_test]
        async fn test_only_differing_picture_is_kept() {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            let me = client.user_id().expect("signed in").to_owned();
            let own = room_id!("!own:localhost");
            let same = room_id!("!same:localhost");
            for (room, avatar) in [
                (own, "mxc://localhost/room"),
                (same, "mxc://localhost/account"),
            ] {
                let mut content = RoomMemberEventContent::new(MembershipState::Join);
                content.avatar_url = Some(avatar.into());
                content.displayname = Some("Sam".to_owned());
                let member = EventFactory::new()
                    .room(room)
                    .event(content)
                    .sender(&me)
                    .state_key(me.as_str())
                    .into_raw();
                server
                    .sync_room(
                        &client,
                        JoinedRoomBuilder::new(room).add_state_event(member),
                    )
                    .await;
            }
            Mock::given(method("GET"))
                .and(path_regex(r"/profile/.*/avatar_url"))
                .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "avatar_url": "mxc://localhost/account",
                })))
                .mount(server.server())
                .await;

            let kept = own_room_avatars(&client).await.unwrap();
            assert_eq!(kept.len(), 1, "{kept:?}");
            assert_eq!(kept[0].room_id, own);
            assert_eq!(kept[0].avatar, owned_mxc_uri!("mxc://localhost/room"));
            assert_eq!(kept[0].name.as_deref(), Some("Sam"));
        }

        #[async_test]
        async fn test_unstored_member_asks_homeserver() {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            let room = room_id!("!own:localhost");
            server.sync_joined_room(&client, room).await;
            answer_account(&server, "mxc://localhost/account").await;
            answer_member("mxc://localhost/room", "Sam")
                .mount(server.server())
                .await;

            let kept = own_room_avatars(&client).await.unwrap();
            assert_eq!(kept.len(), 1, "{kept:?}");
            assert_eq!(kept[0].avatar, owned_mxc_uri!("mxc://localhost/room"));
            assert_eq!(kept[0].name.as_deref(), Some("Sam"));
        }

        // A joined room can still hold the invite it was joined from, so the homeserver supplies
        // the answer.
        #[async_test]
        async fn test_stale_invite_asks_homeserver() {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            let me = client.user_id().expect("signed in").to_owned();
            let room = room_id!("!own:localhost");
            let invite = own_member(
                room,
                &me,
                "mxc://localhost/account",
                MembershipState::Invite,
            );
            server
                .sync_room(
                    &client,
                    JoinedRoomBuilder::new(room).add_state_event(invite),
                )
                .await;
            answer_account(&server, "mxc://localhost/account").await;
            answer_member("mxc://localhost/room", "Sam")
                .mount(server.server())
                .await;

            let kept = own_room_avatars(&client).await.unwrap();
            assert_eq!(kept.len(), 1, "{kept:?}");
            assert_eq!(kept[0].avatar, owned_mxc_uri!("mxc://localhost/room"));
        }

        #[async_test]
        async fn test_missing_member_event_skipped() {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            server
                .sync_joined_room(&client, room_id!("!gone:localhost"))
                .await;
            answer_account(&server, "mxc://localhost/account").await;
            Mock::given(method("GET"))
                .and(path_regex(r"/state/m\.room\.member/"))
                .respond_with(ResponseTemplate::new(404).set_body_json(serde_json::json!({
                    "errcode": "M_NOT_FOUND",
                    "error": "Event not found.",
                })))
                .mount(server.server())
                .await;

            assert_eq!(own_room_avatars(&client).await, Ok(Vec::new()));
        }

        #[async_test]
        async fn test_forbidden_member_read_skipped() {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            server
                .sync_joined_room(&client, room_id!("!left:localhost"))
                .await;
            answer_account(&server, "mxc://localhost/account").await;
            Mock::given(method("GET"))
                .and(path_regex(r"/state/m\.room\.member/"))
                .respond_with(ResponseTemplate::new(403).set_body_json(serde_json::json!({
                    "errcode": "M_FORBIDDEN",
                    "error": "You are not in the room.",
                })))
                .mount(server.server())
                .await;

            assert_eq!(own_room_avatars(&client).await, Ok(Vec::new()));
        }

        #[async_test]
        async fn test_left_member_not_kept() {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            server
                .sync_joined_room(&client, room_id!("!left:localhost"))
                .await;
            answer_account(&server, "mxc://localhost/account").await;
            Mock::given(method("GET"))
                .and(path_regex(r"/state/m\.room\.member/"))
                .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "membership": "leave",
                    "avatar_url": "mxc://localhost/room",
                })))
                .mount(server.server())
                .await;

            assert_eq!(own_room_avatars(&client).await, Ok(Vec::new()));
        }

        #[async_test]
        async fn test_unreadable_member_errors() {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            server
                .sync_joined_room(&client, room_id!("!own:localhost"))
                .await;
            answer_account(&server, "mxc://localhost/account").await;
            Mock::given(method("GET"))
                .and(path_regex(r"/state/m\.room\.member/"))
                .respond_with(ResponseTemplate::new(500))
                .mount(server.server())
                .await;

            assert!(own_room_avatars(&client).await.is_err());
        }

        #[async_test]
        async fn test_unknown_account_picture_errors() {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            server
                .sync_joined_room(&client, room_id!("!own:localhost"))
                .await;
            Mock::given(method("GET"))
                .and(path_regex(r"/profile/"))
                .respond_with(ResponseTemplate::new(500))
                .mount(server.server())
                .await;

            assert!(own_room_avatars(&client).await.is_err());
        }
    }
}
