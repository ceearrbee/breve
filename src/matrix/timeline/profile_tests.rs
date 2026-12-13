//! Sender names in a room whose member list the homeserver lazy-loads.

use std::time::Duration;

use crate::support::test_users::ALICE;
use matrix_sdk::ruma::{room_id, OwnedRoomId};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_test::JoinedRoomBuilder;
use matrix_sdk_ui::eyeball_im::VectorDiff;
use matrix_sdk_ui::timeline::{TimelineDetails, TimelineItem};
use std::sync::Arc;

use super::TimelineDiffReceiver;

// A joined room with no member event for Alice.
async fn joined(server: &MatrixMockServer, id: &OwnedRoomId) -> matrix_sdk::Room {
    let client = server.client_builder().build().await;
    server.mock_room_state_encryption().plain().mount().await;
    let summary = serde_json::json!({"m.joined_member_count": 2});
    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(id).set_room_summary(summary),
        )
        .await
}

async fn alice_says(server: &MatrixMockServer, room: &matrix_sdk::Room, text: &str) {
    server
        .sync_room(
            &room.client(),
            JoinedRoomBuilder::new(room.room_id())
                .add_timeline_event(EventFactory::new().text_msg(text).sender(*ALICE)),
        )
        .await;
}

fn alice_profile(batch: &[VectorDiff<Arc<TimelineItem>>]) -> Option<TimelineDetails<String>> {
    let items: Vec<&Arc<TimelineItem>> = batch
        .iter()
        .flat_map(|diff| match diff {
            VectorDiff::Reset { values } | VectorDiff::Append { values } => values.iter().collect(),
            VectorDiff::Set { value, .. }
            | VectorDiff::PushBack { value }
            | VectorDiff::PushFront { value }
            | VectorDiff::Insert { value, .. } => vec![value],
            _ => Vec::new(),
        })
        .collect();
    items.into_iter().rev().find_map(|item| {
        let event = item.as_event().filter(|event| event.sender() == *ALICE)?;
        Some(match event.sender_profile() {
            TimelineDetails::Ready(profile) => {
                TimelineDetails::Ready(profile.display_name.clone().unwrap_or_default())
            }
            TimelineDetails::Unavailable => TimelineDetails::Unavailable,
            TimelineDetails::Pending => TimelineDetails::Pending,
            TimelineDetails::Error(error) => TimelineDetails::Error(error.clone()),
        })
    })
}

async fn settled_profile(diffs: &mut TimelineDiffReceiver) -> Option<TimelineDetails<String>> {
    let mut last = None;
    let read = async {
        while let Some(batch) = diffs.recv().await {
            if let Some(profile) = alice_profile(&batch) {
                let done = matches!(
                    profile,
                    TimelineDetails::Ready(_) | TimelineDetails::Error(_)
                );
                last = Some(profile);
                if done {
                    break;
                }
            }
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(10), read).await;
    last
}

#[test]
fn lazy_sender_gets_name() {
    let context = glib::MainContext::new();
    let profile = context.block_on(crate::test_support::on_runtime(async {
        let id = room_id!("!lazy:localhost").to_owned();
        let server = MatrixMockServer::new().await;
        let room = joined(&server, &id).await;
        let member = EventFactory::new()
            .member(*ALICE)
            .display_name("Alice")
            .room(&id)
            .into_raw();
        server.mock_get_members().ok(vec![member]).mount().await;

        let (mut diffs, _command, _status) =
            super::open(room.clone()).await.expect("the timeline opens");
        alice_says(&server, &room, "hello").await;
        settled_profile(&mut diffs).await
    }));
    assert!(
        matches!(&profile, Some(TimelineDetails::Ready(name)) if name == "Alice"),
        "Alice's name, got {profile:?}"
    );
}

#[test]
fn failed_member_list_leaves_timeline_live() {
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    let context = glib::MainContext::new();
    let (profile, live) = context.block_on(crate::test_support::on_runtime(async {
        let id = room_id!("!down:localhost").to_owned();
        let server = MatrixMockServer::new().await;
        let room = joined(&server, &id).await;
        Mock::given(method("GET"))
            .and(path_regex(r"/members$"))
            .respond_with(ResponseTemplate::new(500))
            .mount(server.server())
            .await;

        let (mut diffs, _command, _status) =
            super::open(room.clone()).await.expect("the timeline opens");
        alice_says(&server, &room, "hello").await;
        let profile = settled_profile(&mut diffs).await;
        alice_says(&server, &room, "again").await;
        let live = tokio::time::timeout(Duration::from_secs(10), diffs.recv())
            .await
            .ok()
            .flatten()
            .is_some();
        (profile, live)
    }));
    assert!(
        matches!(profile, Some(TimelineDetails::Error(_))),
        "error marks profile, got {profile:?}"
    );
    assert!(live, "later message arrives");
}
