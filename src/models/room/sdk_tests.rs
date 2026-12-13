use matrix_sdk::ruma::room_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::async_test;

use super::RoomObject;

#[async_test]
async fn test_from_room_reads_sync_fields() {
    let room_id = room_id!("!room:localhost");
    let server = MatrixMockServer::new().await;
    let room = crate::test_support::mock_joined_room(&server, room_id).await;

    let obj = RoomObject::from_room(&room);
    assert_eq!(obj.room_id(), room_id.as_str());
    assert!(!obj.is_direct());
    assert_eq!(obj.unread_count(), 0);
    assert!(!obj.display_name().is_empty());
}

#[test]
fn room_picture_fetch_runs_once() {
    use gtk::subclass::prelude::ObjectSubclassIsExt;
    let (_server, room) = crate::test_support::mock_room_on_worker();
    crate::matrix::set_session_active(true);
    let obj = RoomObject::from_room(&room);
    obj.fetch_avatar();
    assert!(obj.imp().avatar_fetching.get(), "a fetch runs");
    let attempts = obj.imp().avatar_attempts.get();
    obj.fetch_avatar();
    assert_eq!(obj.imp().avatar_attempts.get(), attempts, "no second fetch");
    assert!(
        crate::test_support::pump_until(|| !obj.imp().avatar_fetching.get()),
        "the fetch ends"
    );
    crate::matrix::set_session_active(false);
}

#[test]
fn changed_picture_refetched_after_fetch() {
    use gtk::subclass::prelude::ObjectSubclassIsExt;
    let (_server, room) = crate::test_support::mock_room_on_worker();
    crate::matrix::set_session_active(true);
    let obj = RoomObject::from_room(&room);
    obj.fetch_avatar();
    let first = obj.imp().avatar_attempts.get();
    obj.imp()
        .avatar_url
        .replace(Some("mxc://localhost/new".to_owned()));
    obj.fetch_avatar();
    assert!(
        crate::test_support::pump_until(|| obj.imp().avatar_attempts.get() > first),
        "new URL fetched"
    );
    assert!(crate::test_support::pump_until(|| !obj
        .imp()
        .avatar_fetching
        .get()));
    assert!(
        obj.imp().avatar_attempts.get() <= first + 1,
        "one fetch only"
    );
    crate::matrix::set_session_active(false);
}

#[test]
fn invite_refresh_skips_avatar_download() {
    use matrix_sdk_test::event_factory::EventFactory;
    let room_id = room_id!("!invite:localhost");
    let (server, room) = crate::support::runtime::block_on_worker(async move {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let factory = EventFactory::new().room(room_id);
        let invite = matrix_sdk_test::InvitedRoomBuilder::new(room_id).add_state_event(
            factory
                .room_avatar()
                .url(matrix_sdk::ruma::mxc_uri!("mxc://localhost/picture"))
                .sender(matrix_sdk::ruma::user_id!("@inviter:localhost")),
        );
        server.sync_room(&client, invite).await;
        server
            .mock_authed_media_download()
            .ok_bytes(b"a picture".to_vec())
            .never()
            .mount()
            .await;
        let room = client.get_room(room_id).expect("the invite");
        (server, room)
    });
    crate::matrix::set_session_active(true);
    let obj = RoomObject::from_room(&room);
    assert!(obj.is_invite());
    obj.refresh();
    crate::test_support::pump_for(std::time::Duration::from_secs(1));
    crate::matrix::set_session_active(false);
    // The mock checks on drop that no download came.
    crate::support::runtime::block_on_worker(async move { drop(server) });
}
