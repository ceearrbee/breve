use std::time::Duration;

use futures_util::{pin_mut, StreamExt};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_ui::eyeball_im::Vector;
use matrix_sdk_ui::RoomListService;
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, ResponseTemplate};

use super::every_room;

#[tokio::test]
async fn every_room_reaches_buddy_list() {
    const ROOMS: usize = 250;
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let rooms: serde_json::Map<String, serde_json::Value> = (0..ROOMS)
        .map(|i| {
            let room = serde_json::json!({ "initial": true, "bump_stamp": i });
            (format!("!r{i}:localhost"), room)
        })
        .collect();
    Mock::given(method("POST"))
        .and(path_regex("simplified_msc3575/sync"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "pos": "0",
            "lists": { "all_rooms": { "count": ROOMS } },
            "rooms": rooms,
        })))
        .mount(server.server())
        .await;
    let service = RoomListService::new(client).await.expect("a room list");
    let all_rooms = service.all_rooms().await.expect("all rooms");
    let (stream, _controller) = every_room(&all_rooms);
    let sync = service.sync();
    pin_mut!(sync);
    sync.next()
        .await
        .expect("one sync")
        .expect("a sync response");

    pin_mut!(stream);
    let mut shown = Vector::new();
    while let Ok(Some(diffs)) =
        tokio::time::timeout(Duration::from_millis(500), stream.next()).await
    {
        for diff in diffs {
            diff.apply(&mut shown);
        }
    }
    assert_eq!(shown.len(), ROOMS);
}
