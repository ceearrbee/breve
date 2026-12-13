//! Room settings against a mock homeserver: server ACL, room aliases, the user's member event.

use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::{owned_event_id, owned_user_id, room_id};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk::Room;
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_test::{async_test, JoinedRoomBuilder};
use serde_json::json;
use wiremock::ResponseTemplate;

use super::room_settings::{set_room_alias, RoomSettingsError};
use super::server_acl::{set_server_acl, AclRefusal, ServerAcl};

const ROOM: &str = "!room:localhost";

async fn holds_addresses(server: &MatrixMockServer, alt: &[&str]) {
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path_regex(
            r"/rooms/.*/state/m\.room\.canonical_alias",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "alt_aliases": alt })))
        .mount(server.server())
        .await;
}

async fn room(server: &MatrixMockServer) -> Room {
    crate::test_support::mock_joined_room(server, room_id!("!room:localhost")).await
}

fn acl(allow: &[&str], deny: &[&str]) -> ServerAcl {
    let list = |patterns: &[&str]| patterns.iter().map(|p| (*p).to_owned()).collect();
    ServerAcl {
        allow: list(allow),
        deny: list(deny),
        ip_literals: false,
        present: true,
        known: true,
        can_edit: true,
    }
}

fn forbidden() -> ResponseTemplate {
    ResponseTemplate::new(403).set_body_json(json!({
        "errcode": "M_FORBIDDEN",
        "error": "You can't do this"
    }))
}

#[async_test]
async fn test_self_lockout_acl_sends_nothing() {
    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::RoomServerAcl)
        .ok(owned_event_id!("$acl"))
        .never()
        .mount()
        .await;

    let result = set_server_acl(&room, acl(&["other.org"], &[])).await;
    assert!(matches!(
        result,
        Err(RoomSettingsError::Acl(AclRefusal::LocksYouOut))
    ));
}

#[async_test]
async fn test_good_list_sent_as_given() {
    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::RoomServerAcl)
        .body_matches_partial_json(json!({
            "allow": ["*"],
            "deny": ["evil.org"],
            "allow_ip_literals": false
        }))
        .ok(owned_event_id!("$acl"))
        .mock_once()
        .mount()
        .await;

    set_server_acl(&room, acl(&["*"], &["evil.org"]))
        .await
        .expect("the list goes out");
}

#[async_test]
async fn test_bad_address_sends_nothing() {
    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    server
        .mock_room_directory_resolve_alias()
        .not_found()
        .never()
        .mount()
        .await;
    server
        .mock_room_directory_create_room_alias()
        .ok()
        .never()
        .mount()
        .await;

    assert!(matches!(
        set_room_alias(&room, "two words").await,
        Err(RoomSettingsError::Alias)
    ));
}

#[async_test]
async fn test_other_room_address_refused() {
    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    server
        .mock_room_directory_resolve_alias()
        .ok("!other:localhost", vec!["localhost".to_owned()])
        .mount()
        .await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::RoomCanonicalAlias)
        .ok(owned_event_id!("$alias"))
        .never()
        .mount()
        .await;

    assert!(matches!(
        set_room_alias(&room, "team").await,
        Err(RoomSettingsError::AliasTaken)
    ));
}

#[async_test]
async fn test_alias_set_retains_other_aliases() {
    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    holds_addresses(&server, &["#other:localhost"]).await;
    server
        .mock_room_directory_resolve_alias()
        .ok(ROOM, vec!["localhost".to_owned()])
        .mount()
        .await;
    server
        .mock_room_directory_create_room_alias()
        .ok()
        .never()
        .mount()
        .await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::RoomCanonicalAlias)
        .body_matches_partial_json(
            json!({"alias": "#team:localhost", "alt_aliases": ["#other:localhost"]}),
        )
        .ok(owned_event_id!("$alias"))
        .mock_once()
        .mount()
        .await;

    set_room_alias(&room, "team").await.expect("the address");
}

#[async_test]
async fn test_taken_alias_errors_sets_nothing() {
    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    server
        .mock_room_directory_resolve_alias()
        .not_found()
        .mount()
        .await;
    server
        .mock_room_directory_create_room_alias()
        .respond_with(ResponseTemplate::new(409).set_body_json(json!({
            "errcode": "M_UNKNOWN",
            "error": "Room alias already exists"
        })))
        .mount()
        .await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::RoomCanonicalAlias)
        .ok(owned_event_id!("$alias"))
        .never()
        .mount()
        .await;

    assert!(set_room_alias(&room, "team").await.is_err());
}

#[async_test]
async fn test_refused_alias_removes_directory_entry() {
    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    // Free at the first look, and then this room's own.
    server
        .mock_room_directory_resolve_alias()
        .not_found()
        .mock_once()
        .mount()
        .await;
    server
        .mock_room_directory_resolve_alias()
        .ok(ROOM, vec!["localhost".to_owned()])
        .mount()
        .await;
    server
        .mock_room_directory_create_room_alias()
        .ok()
        .mock_once()
        .mount()
        .await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::RoomCanonicalAlias)
        .respond_with(forbidden())
        .mount()
        .await;
    server
        .mock_room_directory_remove_room_alias()
        .ok()
        .mock_once()
        .mount()
        .await;

    assert!(set_room_alias(&room, "team").await.is_err());
}

#[async_test]
async fn test_nick_change_resends_avatar() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let me = client.user_id().expect("signed in").to_owned();
    let id = room_id!("!room:localhost");
    let f = EventFactory::new().room(id);
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(id).add_state_event(
                f.member(&me)
                    .display_name("Old")
                    .avatar_url("mxc://localhost/a"),
            ),
        )
        .await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::RoomMember)
        .for_key(me.to_string())
        .body_matches_partial_json(json!({
            "displayname": "Nick",
            "avatar_url": "mxc://localhost/a",
            "membership": "join"
        }))
        .ok(owned_event_id!("$nick"))
        .mock_once()
        .mount()
        .await;

    super::members::set_room_nick(&room, "Nick")
        .await
        .expect("the nick");
}

// A member event with no name shows the user ID, and a cleared nick writes the account name back.
#[async_test]
async fn test_cleared_nick_writes_account_name() {
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let me = client.user_id().expect("signed in").to_owned();
    let id = room_id!("!room:localhost");
    let f = EventFactory::new().room(id);
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(id).add_state_event(
                f.member(&me)
                    .display_name("Nick")
                    .avatar_url("mxc://localhost/a"),
            ),
        )
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"/profile/[^/]+/displayname$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"displayname": "Ana"})))
        .mount(server.server())
        .await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::RoomMember)
        .for_key(me.to_string())
        .body_matches_partial_json(json!({
            "displayname": "Ana",
            "avatar_url": "mxc://localhost/a",
            "membership": "join"
        }))
        .ok(owned_event_id!("$clear"))
        .mock_once()
        .mount()
        .await;

    super::members::clear_room_nick(&room)
        .await
        .expect("the account name is back");
}

#[async_test]
async fn test_failed_read_skips_nick_clear() {
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let me = client.user_id().expect("signed in").to_owned();
    let id = room_id!("!room:localhost");
    let f = EventFactory::new().room(id);
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(id).add_state_event(f.member(&me).display_name("Nick")),
        )
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"/profile/[^/]+/displayname$"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "errcode": "M_UNKNOWN", "error": "down"
        })))
        .mount(server.server())
        .await;
    server
        .mock_room_send_state()
        .ok(owned_event_id!("$clear"))
        .never()
        .mount()
        .await;

    assert!(super::members::clear_room_nick(&room).await.is_err());
}

#[async_test]
async fn test_null_name_clears_room_name() {
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let me = client.user_id().expect("signed in").to_owned();
    let id = room_id!("!room:localhost");
    let f = EventFactory::new().room(id);
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(id).add_state_event(f.member(&me).display_name("Nick")),
        )
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"/profile/[^/]+/displayname$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"displayname": null})))
        .mount(server.server())
        .await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::RoomMember)
        .body_matches_partial_json(json!({"membership": "join"}))
        .ok(owned_event_id!("$clear"))
        .mock_once()
        .mount()
        .await;

    super::members::clear_room_nick(&room)
        .await
        .expect("the room name goes");
}

#[async_test]
async fn test_empty_name_writes_no_name() {
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let me = client.user_id().expect("signed in").to_owned();
    let id = room_id!("!room:localhost");
    let f = EventFactory::new().room(id);
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(id).add_state_event(f.member(&me).display_name("Nick")),
        )
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"/profile/[^/]+/displayname$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"displayname": ""})))
        .mount(server.server())
        .await;
    Mock::given(method("PUT"))
        .and(path_regex(r"/state/m\.room\.member/"))
        .and(|request: &wiremock::Request| {
            let body: serde_json::Value = request.body_json().unwrap_or_default();
            body.get("displayname").is_none() && body["membership"] == "join"
        })
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"event_id": "$clear"})))
        .expect(1)
        .mount(server.server())
        .await;

    super::members::clear_room_nick(&room)
        .await
        .expect("the room name goes");
}

#[async_test]
async fn test_missing_name_clears_room_name() {
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let me = client.user_id().expect("signed in").to_owned();
    let id = room_id!("!room:localhost");
    let f = EventFactory::new().room(id);
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(id).add_state_event(f.member(&me).display_name("Nick")),
        )
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"/profile/[^/]+/displayname$"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "errcode": "M_NOT_FOUND", "error": "no name"
        })))
        .mount(server.server())
        .await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::RoomMember)
        .body_matches_partial_json(json!({"membership": "join"}))
        .ok(owned_event_id!("$clear"))
        .mock_once()
        .mount()
        .await;

    super::members::clear_room_nick(&room)
        .await
        .expect("the room name goes");
}

#[async_test]
async fn test_refused_kick_is_error() {
    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    server
        .mock_kick_user()
        .respond_with(forbidden())
        .mount()
        .await;

    let bob = owned_user_id!("@bob:localhost");
    assert!(super::members::kick(&room, &bob, None).await.is_err());
}

#[async_test]
async fn test_favourite_removes_no_unset_tag() {
    use wiremock::matchers::{method, path_regex};
    use wiremock::Mock;

    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    Mock::given(method("PUT"))
        .and(path_regex(r"/tags/m\.favourite$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(server.server())
        .await;
    Mock::given(method("DELETE"))
        .and(path_regex(r"/tags/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(0)
        .mount(server.server())
        .await;

    super::room_settings::set_favourite(&room, true)
        .await
        .expect("the tag");
    server.server().verify().await;
}

async fn mount_upload(server: &MatrixMockServer, mxc: &str) {
    let limit = matrix_sdk::ruma::uint!(1_000_000);
    server
        .mock_authenticated_media_config()
        .ok(limit)
        .mount()
        .await;
    server.mock_media_config().ok(limit).mount().await;
    server
        .mock_upload()
        .ok(&matrix_sdk::ruma::OwnedMxcUri::from(mxc))
        .mock_once()
        .mount()
        .await;
}

async fn refuse_account_picture(server: &MatrixMockServer) {
    use wiremock::matchers::{method, path_regex};
    wiremock::Mock::given(method("PUT"))
        .and(path_regex(r"/profile/.*/avatar_url$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(0)
        .mount(server.server())
        .await;
}

#[async_test]
async fn test_room_picture_leaves_account_picture() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let me = client.user_id().expect("signed in").to_owned();
    let id = room_id!("!room:localhost");
    let f = EventFactory::new().room(id);
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(id).add_state_event(f.member(&me).display_name("Ada")),
        )
        .await;
    mount_upload(&server, "mxc://localhost/room-picture").await;
    refuse_account_picture(&server).await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::RoomMember)
        .for_key(me.to_string())
        .body_matches_partial_json(json!({
            "displayname": "Ada",
            "avatar_url": "mxc://localhost/room-picture"
        }))
        .ok(owned_event_id!("$picture"))
        .mock_once()
        .mount()
        .await;

    super::members::set_room_member_avatar_bytes(&room, "image/png", vec![0; 8])
        .await
        .expect("the room picture");
    server.server().verify().await;
}

#[async_test]
async fn test_upload_not_account_avatar() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    mount_upload(&server, "mxc://localhost/file").await;
    refuse_account_picture(&server).await;
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("me.png");
    std::fs::write(&path, [0u8; 8]).expect("a file");

    let mxc = super::account::upload_avatar_file(&client, &path)
        .await
        .expect("the upload");
    assert_eq!(mxc.as_str(), "mxc://localhost/file");
    server.server().verify().await;
}

async fn acl_answers(server: &MatrixMockServer, answer: ResponseTemplate) {
    use wiremock::matchers::{method, path_regex};
    wiremock::Mock::given(method("GET"))
        .and(path_regex(r"/state/m\.room\.server_acl/?$"))
        .respond_with(answer)
        .mount(server.server())
        .await;
}

#[async_test]
async fn test_access_list_read_from_homeserver() {
    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    acl_answers(
        &server,
        ResponseTemplate::new(200).set_body_json(json!({
            "allow": ["good.org", "localhost"],
            "deny": [],
            "allow_ip_literals": false
        })),
    )
    .await;

    let acl = super::server_acl::server_acl(&room).await;
    assert_eq!(acl.allow, ["good.org", "localhost"]);
    assert!(acl.present && acl.known);
}

#[async_test]
async fn test_unloaded_acl_cannot_be_edited() {
    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    acl_answers(&server, ResponseTemplate::new(500)).await;

    let acl = super::server_acl::server_acl(&room).await;
    assert!(!acl.known);
    assert!(!acl.can_edit);
}

#[async_test]
async fn test_room_without_acl_is_known() {
    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    acl_answers(
        &server,
        ResponseTemplate::new(404).set_body_json(json!({
            "errcode": "M_NOT_FOUND",
            "error": "Event not found"
        })),
    )
    .await;

    let acl = super::server_acl::server_acl(&room).await;
    assert!(acl.known && !acl.present);
    assert_eq!(acl.allow, ["*"]);
}

#[async_test]
async fn test_guest_access_read_from_homeserver() {
    use wiremock::matchers::{method, path_regex};
    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    wiremock::Mock::given(method("GET"))
        .and(path_regex(r"/state/m\.room\.guest_access/?$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "guest_access": "can_join"
        })))
        .mount(server.server())
        .await;

    assert!(super::access::access(&room).await.guests);
}

async fn mount_rate_limited_upload(server: &MatrixMockServer) {
    let limit = matrix_sdk::ruma::uint!(1_000_000);
    server
        .mock_authenticated_media_config()
        .ok(limit)
        .mount()
        .await;
    server.mock_media_config().ok(limit).mount().await;
    server
        .mock_upload()
        .respond_with(ResponseTemplate::new(429).set_body_json(json!({
            "errcode": "M_LIMIT_EXCEEDED",
            "error": "Too many requests",
            "retry_after_ms": 20000
        })))
        .mount()
        .await;
}

fn cooldown_is_armed() -> bool {
    super::media_limiter::cooldown_remaining().is_some_and(|left| left.as_secs() >= 10)
}

#[async_test]
async fn test_room_avatar_rate_limit_sets_cooldown() {
    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    mount_rate_limited_upload(&server).await;

    let refused = super::room_settings::set_room_avatar(&room, "image/png", vec![0; 8]).await;
    assert!(refused.is_err());
    assert!(cooldown_is_armed());
}

#[async_test]
async fn test_account_avatar_429_starts_cooldown() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    mount_rate_limited_upload(&server).await;

    let refused = super::account::set_avatar(&client, "image/png", vec![0; 8]).await;
    assert!(refused.is_err());
    assert!(cooldown_is_armed());
}

#[async_test]
async fn test_member_avatar_limit_arms_cooldown() {
    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    mount_rate_limited_upload(&server).await;

    let refused =
        super::members::set_room_member_avatar_bytes(&room, "image/png", vec![0; 8]).await;
    assert!(refused.is_err());
    assert!(cooldown_is_armed());
}

#[async_test]
async fn test_room_picture_set_from_upload() {
    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    mount_upload(&server, "mxc://localhost/room-avatar").await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::RoomAvatar)
        .body_matches_partial_json(json!({
            "url": "mxc://localhost/room-avatar",
            "info": { "mimetype": "image/png" }
        }))
        .ok(owned_event_id!("$avatar"))
        .mock_once()
        .mount()
        .await;

    super::room_settings::set_room_avatar(&room, "image/png", vec![0; 8])
        .await
        .expect("the room picture");
    server.server().verify().await;
}

// An alias on another homeserver isn't looked up in the user's directory, so it must already lead
// to this room.
#[async_test]
async fn test_other_server_alias_sets_canonical() {
    let server = MatrixMockServer::new().await;
    let room = room(&server).await;
    holds_addresses(&server, &[]).await;
    server
        .mock_room_directory_create_room_alias()
        .ok()
        .never()
        .mount()
        .await;
    server
        .mock_room_directory_resolve_alias()
        .ok(ROOM, vec!["matrix.org".to_owned()])
        .mount()
        .await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::RoomCanonicalAlias)
        .ok(owned_event_id!("$alias"))
        .expect(1)
        .mount()
        .await;

    set_room_alias(&room, "#team:matrix.org")
        .await
        .expect("an address of this room on another homeserver");
}

// The error text is logged, so a transport failure must not carry the request path (room and user
// ID).
#[async_test]
async fn test_members_error_hides_request_path() {
    let error = reqwest::Client::new()
        .get("http://127.0.0.1:1/_matrix/client/v3/rooms/!secret:example.org/state")
        .send()
        .await
        .expect_err("nothing listens on port 1");
    let sdk = matrix_sdk::Error::Http(Box::new(matrix_sdk::HttpError::Reqwest(error)));
    let text = super::members::MembersError::from(sdk).to_string();
    assert!(!text.contains("secret"), "{text}");
    assert!(!text.contains("127.0.0.1"), "{text}");
}

// Stripped invite state often lacks the inviter's member event, so the localpart stands in. A name
// of only direction marks counts as empty.
#[async_test]
async fn test_inviter_falls_back_to_localpart() {
    use matrix_sdk::ruma::user_id;
    use matrix_sdk_test::InvitedRoomBuilder;

    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let me = client.user_id().expect("signed in").to_owned();
    let bob = user_id!("@bob:localhost");

    let bare = room_id!("!bare:localhost");
    let f = EventFactory::new().room(bare);
    let room = server
        .sync_room(
            &client,
            InvitedRoomBuilder::new(bare).add_state_event(f.member(bob).invited(&me)),
        )
        .await;
    assert_eq!(
        super::members::inviter_name(&room).await.as_deref(),
        Some("bob")
    );

    let marked = room_id!("!marked:localhost");
    let f = EventFactory::new().room(marked);
    let room = server
        .sync_room(
            &client,
            InvitedRoomBuilder::new(marked)
                .add_state_event(f.member(bob).display_name("\u{202E}\u{200B}"))
                .add_state_event(f.member(bob).invited(&me)),
        )
        .await;
    assert_eq!(
        super::members::inviter_name(&room).await.as_deref(),
        Some("bob")
    );
}
