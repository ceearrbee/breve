use crate::support::test_users::ALICE;
use matrix_sdk::ruma::events::room::message::{
    MessageType, RoomMessageEventContent, VideoInfo, VideoMessageEventContent,
};
use matrix_sdk::ruma::{mxc_uri, UInt};
use matrix_sdk_test::async_test;
use matrix_sdk_test::event_factory::EventFactory;

use super::sdk::{first_message, one_event};

#[async_test]
async fn test_video_message_has_file_details() {
    let mut content = VideoMessageEventContent::plain(
        "clip.mp4".to_owned(),
        mxc_uri!("mxc://hs/clip").to_owned(),
    );
    let mut info = VideoInfo::new();
    info.duration = Some(std::time::Duration::from_secs(42));
    info.width = Some(UInt::from(1280u32));
    info.height = Some(UInt::from(720u32));
    info.mimetype = Some("video/mp4".to_owned());
    content.info = Some(Box::new(info));
    let items = one_event(
        EventFactory::new()
            .event(RoomMessageEventContent::new(MessageType::Video(content)))
            .sender(*ALICE),
    )
    .await;
    let file = first_message(&items)
        .room_file()
        .expect("a video has a file");
    assert_eq!(file.kind, crate::matrix::FileKind::Video);
    assert_eq!(file.file_name, "clip.mp4");
    assert_eq!(file.sender_id, ALICE.as_str());
    assert!(!file.sender.is_empty());
    assert_eq!(file.dimensions, Some((1280, 720)));
    assert_eq!(file.duration, Some(std::time::Duration::from_secs(42)));
    assert_eq!(file.mime.as_deref(), Some("video/mp4"));
    assert!(file.event_id.is_some());
}

#[async_test]
async fn test_text_message_has_no_file() {
    let text = one_event(EventFactory::new().text_msg("hi").sender(*ALICE)).await;
    assert!(first_message(&text).room_file().is_none());
}
