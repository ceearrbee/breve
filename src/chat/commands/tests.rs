use super::{avatar_refusal, AvatarScope, BAD_MXC, NO_SOURCE, ROOM_AVATAR_NEEDS_A_FILE};
use super::{dispatch_room, dispatch_room_admin, dispatch_room_basic, dispatch_user_action};
use super::{refused, SlashAction, MISROUTED};

#[test]
fn refusal_shows_in_words() {
    assert_eq!(
        refused(std::io::Error::other(
            "[403 / M_FORBIDDEN] You are not allowed to ban"
        )),
        crate::domain::error_text::reason("M_FORBIDDEN")
    );
    let unknown = refused(std::io::Error::other("the store said no: 0x1f"));
    assert!(!unknown.contains("0x1f"), "{unknown}");
}

#[tokio::test]
async fn misrouted_action_is_error() {
    let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = matrix_sdk::ruma::room_id!("!room:localhost");
    let room = server.sync_joined_room(&client, room_id).await;

    let misrouted = Err(gettextrs::gettext(MISROUTED));
    assert_eq!(
        dispatch_user_action(&room, &client, SlashAction::Help).await,
        misrouted
    );
    assert_eq!(
        dispatch_room(&room, &client, SlashAction::Help).await,
        misrouted
    );
    assert_eq!(
        dispatch_room_basic(&room, &client, SlashAction::Help).await,
        misrouted
    );
    assert_eq!(
        dispatch_room_admin(&room, &client, SlashAction::Help).await,
        misrouted
    );
}

#[test]
fn avatar_refusal_skips_confirmation() {
    assert_eq!(avatar_refusal(AvatarScope::Room, None), Some(NO_SOURCE));
    assert_eq!(
        avatar_refusal(AvatarScope::Room, Some("mxc://example.org/abc")),
        Some(ROOM_AVATAR_NEEDS_A_FILE)
    );
    assert_eq!(
        avatar_refusal(AvatarScope::Room, Some("/tmp/room.png")),
        None
    );
}

#[test]
fn broken_mxc_address_is_refused() {
    for scope in [AvatarScope::Global, AvatarScope::RoomMember] {
        assert_eq!(avatar_refusal(scope, Some("mxc://junk")), Some(BAD_MXC));
        assert_eq!(avatar_refusal(scope, Some("mxc://hs/a b")), Some(BAD_MXC));
        assert_eq!(avatar_refusal(scope, Some("mxc://example.org/abc")), None);
    }
}

#[test]
fn other_picture_scopes_keep_rules() {
    assert_eq!(avatar_refusal(AvatarScope::RoomMember, None), None);
    assert_eq!(
        avatar_refusal(AvatarScope::RoomMember, Some("mxc://example.org/abc")),
        None
    );
    assert_eq!(avatar_refusal(AvatarScope::Global, None), Some(NO_SOURCE));
    assert_eq!(
        avatar_refusal(AvatarScope::Global, Some("mxc://example.org/abc")),
        None
    );
}

#[tokio::test]
async fn group_not_made_direct() {
    use matrix_sdk_test::JoinedRoomBuilder;
    let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = matrix_sdk::ruma::room_id!("!room:localhost");
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id).set_joined_members_count(3),
        )
        .await;

    assert_eq!(
        dispatch_room(&room, &client, SlashAction::ConvertToDm(true)).await,
        Err("Only a room with two members can be a direct message.".to_owned())
    );
}
