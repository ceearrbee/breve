use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};

use matrix_sdk::ruma::events::room::message::MessageType;
use matrix_sdk::ruma::events::room::MediaSource;

pub(crate) static SHOW_IMAGES: LazyLock<Arc<AtomicBool>> =
    LazyLock::new(|| Arc::new(AtomicBool::new(true)));

pub(super) fn wanted(show_content: bool) -> bool {
    wanted_from(show_content, SHOW_IMAGES.load(Ordering::Relaxed))
}

fn wanted_from(show_content: bool, show_images: bool) -> bool {
    show_content && show_images
}

// Byte cap for images sent to the notification server. Thumbnails are 256 px, but an encrypted
// source ignores the requested format and the SDK returns the whole file, whose size any room
// member chose.
const NOTICE_IMAGE_MAX_BYTES: usize = 2 * 1024 * 1024;

/// `bytes` if they are within the budget and declare a size under the decode cap.
pub(super) async fn usable(bytes: Option<Vec<u8>>) -> Option<Vec<u8>> {
    let bytes = bytes.filter(|bytes| bytes.len() <= NOTICE_IMAGE_MAX_BYTES)?;
    crate::support::image_size::decodable_size_async(&bytes)
        .await
        .then_some(bytes)
}

pub(super) fn image_source(msgtype: &MessageType) -> Option<MediaSource> {
    let MessageType::Image(image) = msgtype else {
        return None;
    };
    let thumbnail = image
        .info
        .as_ref()
        .and_then(|info| info.thumbnail_source.clone());
    Some(thumbnail.unwrap_or_else(|| image.source.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::ruma::events::room::message::{
        ImageMessageEventContent, TextMessageEventContent,
    };
    use matrix_sdk::ruma::events::room::ImageInfo;
    use matrix_sdk::ruma::mxc_uri;

    fn image(thumbnail: bool) -> MessageType {
        let mut content =
            ImageMessageEventContent::plain("a.png".into(), mxc_uri!("mxc://x.org/full").into());
        if thumbnail {
            let mut info = ImageInfo::new();
            info.thumbnail_source = Some(MediaSource::Plain(mxc_uri!("mxc://x.org/small").into()));
            content.info = Some(Box::new(info));
        }
        MessageType::Image(content)
    }

    fn address(source: Option<MediaSource>) -> String {
        match source {
            Some(MediaSource::Plain(uri)) => uri.to_string(),
            other => panic!("not a plain source: {other:?}"),
        }
    }

    #[test]
    fn picture_message_prefers_thumbnail() {
        assert_eq!(address(image_source(&image(true))), "mxc://x.org/small");
        assert_eq!(address(image_source(&image(false))), "mxc://x.org/full");
    }

    #[test]
    fn picture_wanted_needs_both_switches() {
        assert!(wanted_from(true, true));
        assert!(!wanted_from(false, true));
        assert!(!wanted_from(true, false));
        assert!(!wanted_from(false, false));
        assert!(SHOW_IMAGES.load(Ordering::Relaxed), "on by default");
    }

    fn png_header(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        bytes.extend(width.to_be_bytes());
        bytes.extend(height.to_be_bytes());
        bytes
    }

    fn fits(bytes: &[u8]) -> bool {
        crate::support::runtime::block_on_worker(usable(Some(bytes.to_vec()))).is_some()
    }

    #[test]
    fn small_png_header_fits_limit() {
        assert!(fits(&png_header(256, 128)));
    }

    #[test]
    fn file_over_budget_does_not() {
        let mut big = png_header(256, 128);
        big.resize(NOTICE_IMAGE_MAX_BYTES + 1, 0);
        assert!(!fits(&big));
    }

    #[test]
    fn non_image_bytes_dont_fit() {
        assert!(!fits(b"MZ this is a program, not a picture"));
        assert!(!fits(&[]));
    }

    // A header that names a canvas of billions of pixels is a decode bomb.
    #[test]
    fn oversized_canvas_does_not_fit() {
        assert!(!fits(&png_header(u32::MAX / 2, u32::MAX / 2)));
    }

    #[test]
    fn text_message_has_no_picture() {
        let text = MessageType::Text(TextMessageEventContent::plain("hi"));
        assert!(image_source(&text).is_none());
    }
}
