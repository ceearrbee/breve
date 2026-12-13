use crate::support::test_users::ALICE;
use matrix_sdk::ruma::events::room::message::{
    MessageType, RoomMessageEventContent, VideoInfo, VideoMessageEventContent,
};
use matrix_sdk::ruma::{mxc_uri, room_id, UInt};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::async_test;
use matrix_sdk_test::event_factory::EventFactory;

use super::sdk::{first_message, one_event};

#[async_test]
async fn test_video_without_poster_has_card() {
    let mut content = VideoMessageEventContent::plain(
        "clip.mp4".to_owned(),
        mxc_uri!("mxc://hs/clip").to_owned(),
    );
    let mut info = VideoInfo::new();
    info.duration = Some(std::time::Duration::from_secs(42));
    info.width = Some(UInt::from(1280u32));
    info.height = Some(UInt::from(720u32));
    info.size = Some(UInt::from(2048u32));
    content.info = Some(Box::new(info));
    let items = one_event(
        EventFactory::new()
            .event(RoomMessageEventContent::new(MessageType::Video(content)))
            .sender(*ALICE),
    )
    .await;
    let card = first_message(&items)
        .video_card()
        .expect("a video has a card");
    assert!(card.poster.is_none());
    assert_eq!((card.width, card.height), (1280, 720));
    assert_eq!(card.duration, Some(std::time::Duration::from_secs(42)));
    assert_eq!(card.size, Some(2048));

    let text = one_event(EventFactory::new().text_msg("hi").sender(*ALICE)).await;
    assert!(
        first_message(&text).video_card().is_none(),
        "text has no card"
    );
}

async fn video_and_room() -> (
    crate::models::TimelineItemObject,
    matrix_sdk::Room,
    MatrixMockServer,
) {
    let content = VideoMessageEventContent::plain(
        "clip.mp4".to_owned(),
        mxc_uri!("mxc://hs/clip").to_owned(),
    );
    let items = one_event(
        EventFactory::new()
            .event(RoomMessageEventContent::new(MessageType::Video(content)))
            .sender(*ALICE),
    )
    .await;
    let item = first_message(&items);
    let server = MatrixMockServer::new().await;
    let room = crate::test_support::mock_joined_room(&server, room_id!("!gate:localhost")).await;
    (item, room, server)
}

#[async_test]
async fn test_hidden_video_waits_for_click() {
    use crate::domain::media_preview::{Config, MediaPolicy};

    let (item, room, _server) = video_and_room().await;
    assert!(item.is_gated_video());
    assert!(!item.video_may_play(Some(&room)), "no play before settings");
    assert!(item.video_waits(Some(&room)), "play waits");
    assert!(item.video_waits(None));
    assert!(!item.media_hidden(), "no button");

    crate::matrix::media_preview::hold(Config {
        media: MediaPolicy::Never,
        invite_avatars: true,
    });
    item.gate_video(&room);
    assert!(item.media_hidden(), "button shown");
    assert!(!item.video_may_play(Some(&room)), "no play before Show");
    assert!(!item.video_waits(Some(&room)), "the settings are known");

    item.reveal_media(room.clone());
    assert!(!item.media_hidden(), "click hides button");
    assert!(item.video_may_play(Some(&room)), "and the video plays");
}

// A row with no room can't read the settings. Its video waits.
#[async_test]
async fn test_shown_video_plays_or_waits() {
    let (item, room, _server) = video_and_room().await;
    crate::matrix::media_preview::hold(crate::domain::media_preview::Config::default());
    item.gate_video(&room);
    assert!(!item.media_hidden());
    assert!(item.video_may_play(Some(&room)));
    assert!(!item.video_may_play(None));
}

#[async_test]
async fn test_text_message_has_no_gate() {
    let text = one_event(EventFactory::new().text_msg("hi").sender(*ALICE)).await;
    let item = first_message(&text);
    assert!(!item.is_gated_video());
    assert!(item.video_may_play(None));
    assert!(!item.video_waits(None));
}
