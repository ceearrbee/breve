use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::async_test;

#[async_test]
async fn test_two_calls_one_direct_message() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server.mock_create_room().ok().expect(1).mount().await;
    let (first, second) = tokio::join!(
        super::open_or_create_dm(&client, "@alice:example.org"),
        super::open_or_create_dm(&client, "@alice:example.org"),
    );
    let (first, second) = (first.expect("a room"), second.expect("a room"));
    assert_eq!(first.room_id(), second.room_id());
}
