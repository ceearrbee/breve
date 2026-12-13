use matrix_sdk::ruma::{room_id, user_id};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_test::{async_test, JoinedRoomBuilder};
use serde_json::json;
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, ResponseTemplate};

#[async_test]
async fn test_id_search_downloads_no_picture() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    Mock::given(method("GET"))
        .and(path_regex(r"/profile/"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"displayname": "Ana", "avatar_url": "mxc://localhost/face"})),
        )
        .mount(server.server())
        .await;
    Mock::given(method("POST"))
        .and(path_regex(r"/user_directory/search"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"limited": false, "results": []})),
        )
        .mount(server.server())
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"/media/"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(server.server())
        .await;

    let found = super::find_users(&client, "@alice:localhost").await;
    assert_eq!(found.found_users[0].display_name, "Ana");
    server.server().verify().await;
}

#[async_test]
async fn test_existing_direct_message_is_reused() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let bo = user_id!("@bob:localhost");
    let dm = room_id!("!dm:localhost");
    let f = EventFactory::new().sender(user_id!("@example:localhost"));
    server
        .mock_sync()
        .ok_and_run(&client, |builder| {
            builder
                .add_joined_room(JoinedRoomBuilder::new(dm).add_state_event(f.member(bo)))
                .add_global_account_data(f.direct().add_user(bo.to_owned(), dm));
        })
        .await;
    server.mock_create_room().ok().never().mount().await;

    let room = super::open_or_create_dm(&client, bo.as_str())
        .await
        .expect("the room");
    assert_eq!(room.room_id(), dm);
}

#[async_test]
async fn test_bad_user_id_creates_nothing() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server.mock_create_room().ok().never().mount().await;
    let error = super::open_or_create_dm(&client, "bo")
        .await
        .expect_err("bad id");
    assert!(matches!(error, super::CreateError::UserId));
}

#[tokio::test(start_paused = true)]
async fn unanswered_call_times_out() {
    let never = std::future::pending::<Result<(), super::CreateError>>();
    let error = super::bounded(never).await.expect_err("it times out");
    assert!(matches!(error, super::CreateError::TimedOut));
}
