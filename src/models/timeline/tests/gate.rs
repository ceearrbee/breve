//! The Show button belongs to one image, video or link. An edit or deletion that removes
//! that media removes the button.

use std::sync::Arc;

use crate::support::test_users::ALICE;
use matrix_sdk::ruma::events::room::message::{
    ImageMessageEventContent, MessageType, RoomMessageEventContent, VideoMessageEventContent,
};
use matrix_sdk::ruma::{event_id, mxc_uri, room_id};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::async_test;
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_ui::timeline::TimelineItem;

use super::sdk::{first_message, one_event, timeline_items_in};
use super::{ItemKind, TimelineItemObject};
use crate::domain::media_preview::{Config, MediaPolicy};

fn hide_media() {
    crate::matrix::media_preview::hold(Config {
        media: MediaPolicy::Never,
        invite_avatars: true,
    });
}

async fn room() -> (matrix_sdk::Room, MatrixMockServer) {
    let server = MatrixMockServer::new().await;
    let room = crate::test_support::mock_joined_room(&server, room_id!("!gate:localhost")).await;
    (room, server)
}

fn event_item(items: &[Arc<TimelineItem>]) -> Arc<TimelineItem> {
    items
        .iter()
        .find(|item| item.as_event().is_some())
        .cloned()
        .expect("an event")
}

fn video() -> RoomMessageEventContent {
    RoomMessageEventContent::new(MessageType::Video(VideoMessageEventContent::plain(
        "clip.mp4".to_owned(),
        mxc_uri!("mxc://hs/clip").to_owned(),
    )))
}

fn image() -> RoomMessageEventContent {
    RoomMessageEventContent::new(MessageType::Image(ImageMessageEventContent::plain(
        "cat.png".to_owned(),
        mxc_uri!("mxc://hs/cat").to_owned(),
    )))
}

async fn link(url: &str) -> Arc<TimelineItem> {
    event_item(
        &one_event(
            EventFactory::new()
                .text_msg(format!("look {url}"))
                .sender(*ALICE),
        )
        .await,
    )
}

#[async_test]
async fn test_edit_removing_video_removes_button() {
    let (room, _server) = room().await;
    let item = first_message(&one_event(EventFactory::new().event(video()).sender(*ALICE)).await);
    hide_media();
    item.gate_video(&room);
    assert!(item.media_hidden());

    let text = one_event(EventFactory::new().text_msg("no video").sender(*ALICE)).await;
    item.update(&event_item(&text));
    item.gate_video(&room);
    assert!(!item.media_hidden(), "text, no button");
}

#[async_test]
async fn test_deleted_hidden_media_removes_button() {
    let (room, _server) = room().await;
    let target = event_id!("$media:localhost");
    for content in [video(), image()] {
        let item = first_message(
            &one_event(
                EventFactory::new()
                    .event(content.clone())
                    .sender(*ALICE)
                    .event_id(target),
            )
            .await,
        );
        hide_media();
        item.gate_video(&room);
        // An image sets the flag during its fetch.
        item.media_shown(&room);
        assert!(item.media_hidden());

        let redacted = Box::pin(timeline_items_in(false, |b| {
            let f = EventFactory::new();
            b.add_timeline_event(f.event(content).sender(*ALICE).event_id(target))
                .add_timeline_event(f.redaction(target).sender(*ALICE))
        }))
        .await;
        let tombstone = redacted
            .iter()
            .find(|entry| TimelineItemObject::new(entry).kind() == ItemKind::Redacted)
            .cloned()
            .expect("a deleted item");
        item.update(&tombstone);
        item.gate_video(&room);
        assert!(!item.media_hidden(), "deleted, no media");
    }
}

#[async_test]
async fn test_new_video_link_needs_show() {
    let (room, _server) = room().await;
    let item = TimelineItemObject::new(&link("https://example.org/a.mp4").await);
    hide_media();
    item.gate_video(&room);
    assert!(item.media_hidden());
    item.reveal_media(room.clone());
    assert!(item.video_may_play(Some(&room)));

    item.update(&link("https://example.org/a.mp4").await);
    item.gate_video(&room);
    assert!(item.video_may_play(Some(&room)), "same link still plays");

    item.update(&link("https://example.org/b.mp4").await);
    item.gate_video(&room);
    assert!(item.media_hidden(), "another link asks for Show");
    assert!(!item.video_may_play(Some(&room)));
}

#[async_test]
async fn test_show_in_viewer_shows_row() {
    let (room, _server) = room().await;
    let item = first_message(&one_event(EventFactory::new().event(video()).sender(*ALICE)).await);
    hide_media();
    item.gate_video(&room);
    assert!(item.media_hidden());

    crate::matrix::media_preview::reveal(room.room_id(), "mxc://hs/clip");
    item.gate_video(&room);
    assert!(!item.media_hidden());
    assert!(item.video_may_play(Some(&room)));
}
