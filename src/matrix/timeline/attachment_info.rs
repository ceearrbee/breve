//! Info for outgoing images, which receiving clients use to reserve height and show a preview.
//! A video gets its own info (`video_info`).

use std::path::Path;

use gdk_pixbuf::prelude::*;
use matrix_sdk::attachment::{
    AttachmentInfo, BaseAudioInfo, BaseFileInfo, BaseImageInfo, BaseVideoInfo, Thumbnail,
};
use matrix_sdk::ruma::UInt;

const THUMBNAIL_SIDE: u32 = 800;

const SMALL_SIDE: u32 = THUMBNAIL_SIDE;

/// Fits `width` by `height` in `side`, keeping the ratio. `None` if the image already fits.
pub(super) fn thumbnail_size(width: u32, height: u32, side: u32) -> Option<(u32, u32)> {
    if width == 0 || height == 0 || (width <= side && height <= side) {
        return None;
    }
    let scale = f64::from(side) / f64::from(width.max(height));
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let fit = |edge: u32| ((f64::from(edge) * scale).round() as u32).max(1);
    Some((fit(width), fit(height)))
}

/// A file that isn't an image gets its byte size alone. This blocks, so run it off the main thread.
pub(super) fn describe(
    path: &Path,
    mime: &mime::Mime,
) -> (Option<AttachmentInfo>, Option<Thumbnail>) {
    let size = std::fs::metadata(path)
        .ok()
        .and_then(|meta| UInt::try_from(meta.len()).ok());
    if mime.type_() == mime::VIDEO {
        return match super::video_info::probe(path) {
            Some(probe) => (
                Some(AttachmentInfo::Video(super::video_info::video_base_info(
                    &probe, size,
                ))),
                poster(&probe.poster, probe.width, probe.height),
            ),
            None => (Some(size_only(mime, size)), None),
        };
    }
    if mime.type_() != mime::IMAGE || !decodable(path) {
        return (Some(size_only(mime, size)), None);
    }
    let Ok(animation) = gdk_pixbuf::PixbufAnimation::from_file(path) else {
        return (Some(size_only(mime, size)), None);
    };
    let (Ok(width), Ok(height)) = (
        u32::try_from(animation.width()),
        u32::try_from(animation.height()),
    ) else {
        return (Some(size_only(mime, size)), None);
    };
    let is_animated = !animation.is_static_image();
    let info = AttachmentInfo::Image(BaseImageInfo {
        width: Some(UInt::from(width)),
        height: Some(UInt::from(height)),
        size,
        blurhash: None,
        is_animated: Some(is_animated),
    });
    // The first frame of an animated image doesn't show what it is.
    let thumbnail = if is_animated || width.max(height) <= SMALL_SIDE {
        None
    } else {
        animation
            .static_image()
            .and_then(|frame| thumbnail(&frame, width, height))
    };
    (Some(info), thumbnail)
}

// True if the header declares a size under the decode cap. A loader allocates the declared canvas
// before any callback can stop it.
fn decodable(path: &Path) -> bool {
    matches!(
        crate::support::image_size::file_size(path),
        Ok(Some((width, height))) if !crate::support::image_size::too_many_pixels(width, height)
    )
}

// The SDK drops an info of the wrong kind, so use the variant it reads for `mime`.
fn size_only(mime: &mime::Mime, size: Option<UInt>) -> AttachmentInfo {
    match mime.type_() {
        mime::IMAGE => AttachmentInfo::Image(BaseImageInfo {
            size,
            ..BaseImageInfo::default()
        }),
        mime::VIDEO => AttachmentInfo::Video(BaseVideoInfo {
            size,
            ..BaseVideoInfo::default()
        }),
        mime::AUDIO => AttachmentInfo::Audio(BaseAudioInfo {
            size,
            ..BaseAudioInfo::default()
        }),
        _ => AttachmentInfo::File(BaseFileInfo { size }),
    }
}

fn thumbnail(frame: &gdk_pixbuf::Pixbuf, width: u32, height: u32) -> Option<Thumbnail> {
    let (tw, th) = thumbnail_size(width, height, THUMBNAIL_SIDE)?;
    encode(frame, tw, th)
}

// Thumbnails even a small frame: a client shows nothing else before play.
fn poster(frame: &gdk_pixbuf::Pixbuf, width: u32, height: u32) -> Option<Thumbnail> {
    let (tw, th) = thumbnail_size(width, height, THUMBNAIL_SIDE).unwrap_or((width, height));
    encode(frame, tw, th)
}

fn encode(frame: &gdk_pixbuf::Pixbuf, tw: u32, th: u32) -> Option<Thumbnail> {
    let scaled = frame.scale_simple(
        i32::try_from(tw).ok()?,
        i32::try_from(th).ok()?,
        gdk_pixbuf::InterpType::Bilinear,
    )?;
    let (format, content_type) = if scaled.has_alpha() {
        ("png", mime::IMAGE_PNG)
    } else {
        ("jpeg", mime::IMAGE_JPEG)
    };
    let data = scaled.save_to_bufferv(format, &[]).ok()?;
    Some(Thumbnail {
        size: UInt::try_from(data.len()).ok()?,
        data,
        content_type,
        width: UInt::from(tw),
        height: UInt::from(th),
    })
}

#[cfg(test)]
mod tests {
    use matrix_sdk::attachment::AttachmentInfo;
    use matrix_sdk::ruma::UInt;

    use super::{size_only, thumbnail_size};

    #[test]
    fn each_media_kind_carries_size() {
        let size = Some(UInt::from(42u32));
        assert!(
            matches!(size_only(&mime::IMAGE_PNG, size), AttachmentInfo::Image(i) if i.size == size)
        );
        let video: mime::Mime = "video/mp4".parse().expect("a mime type");
        assert!(matches!(size_only(&video, size), AttachmentInfo::Video(i) if i.size == size));
        let audio: mime::Mime = "audio/ogg".parse().expect("a mime type");
        assert!(matches!(size_only(&audio, size), AttachmentInfo::Audio(i) if i.size == size));
        assert!(
            matches!(size_only(&mime::APPLICATION_PDF, size), AttachmentInfo::File(i) if i.size == size)
        );
    }

    #[test]
    fn oversized_image_reports_byte_size() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = dir.path().join("bomb.gif");
        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&30_000u16.to_le_bytes());
        gif.extend_from_slice(&30_000u16.to_le_bytes());
        gif.extend_from_slice(&[
            0, 0, 0, b',', 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x4c, 1, 0, b';',
        ]);
        std::fs::write(&path, &gif).expect("the file");
        let gif_mime: mime::Mime = "image/gif".parse().expect("a mime type");
        assert!(!super::decodable(&path));
        let (info, thumbnail) = super::describe(&path, &gif_mime);
        let Some(AttachmentInfo::Image(info)) = info else {
            panic!("an image info");
        };
        assert_eq!(info.width, None);
        assert_eq!(info.size, Some(UInt::try_from(gif.len()).expect("small")));
        assert!(thumbnail.is_none());
    }

    // A GIF's frames sit anywhere in the file. A huge frame past the first
    // megabyte still counts.
    #[test]
    fn late_huge_gif_not_decoded() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = dir.path().join("late.gif");
        let mut gif = b"GIF89a\x0a\0\x0a\0\0\0\0".to_vec();
        // A comment extension of 4 200 full sub-blocks: about 1.07 MB.
        gif.extend_from_slice(&[0x21, 0xFE]);
        for _ in 0..4_200 {
            gif.push(255);
            gif.extend(std::iter::repeat_n(b'x', 255));
        }
        gif.push(0);
        gif.extend_from_slice(&[b',', 0, 0, 0, 0]);
        gif.extend_from_slice(&30_000u16.to_le_bytes());
        gif.extend_from_slice(&30_000u16.to_le_bytes());
        gif.extend_from_slice(&[0, 2, 2, 0x4c, 1, 0, b';']);
        assert!(gif.len() > 1 << 20);
        std::fs::write(&path, &gif).expect("the file");
        assert!(!super::decodable(&path));
    }

    #[test]
    fn small_picture_is_decodable() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = dir.path().join("dot.png");
        let pixbuf =
            gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, 2, 2).expect("a pixbuf");
        pixbuf.savev(&path, "png", &[]).expect("the file");
        assert!(super::decodable(&path));
        assert!(!super::decodable(&dir.path().join("absent.png")));
    }

    #[test]
    fn large_image_shrinks_keeping_ratio() {
        assert_eq!(thumbnail_size(4000, 3000, 800), Some((800, 600)));
        assert_eq!(thumbnail_size(1000, 4000, 800), Some((200, 800)));
    }

    #[test]
    fn fitting_picture_needs_no_thumbnail() {
        assert_eq!(thumbnail_size(800, 600, 800), None);
        assert_eq!(thumbnail_size(0, 600, 800), None);
    }

    #[test]
    fn thin_edge_never_rounds_away() {
        assert_eq!(thumbnail_size(100_000, 10, 800), Some((800, 1)));
    }

    // Skips where this host has no encoder to make the video.
    #[test]
    fn video_carries_size_length_poster() {
        use gstreamer::prelude::*;

        if crate::test_support::skip_unless(gstreamer::init().is_ok(), "GStreamer") {
            return;
        }
        let dir = tempfile::tempdir().expect("a folder");
        let path = dir.path().join("clip.webm");
        let launch = format!(
            "videotestsrc num-buffers=90 ! video/x-raw,width=320,height=240,framerate=30/1 ! vp8enc ! webmmux ! filesink location={}",
            path.display()
        );
        let pipeline = gstreamer::parse::launch(&launch);
        if crate::test_support::skip_unless(pipeline.is_ok(), "VP8 encoder or WebM muxer") {
            return;
        }
        let pipeline = pipeline.expect("a pipeline");
        let _ = pipeline.set_state(gstreamer::State::Playing);
        let bus = pipeline.bus().expect("a bus");
        let _ = bus.timed_pop_filtered(
            gstreamer::ClockTime::from_seconds(20),
            &[gstreamer::MessageType::Eos, gstreamer::MessageType::Error],
        );
        let _ = pipeline.set_state(gstreamer::State::Null);
        let mime: mime::Mime = "video/webm".parse().expect("a mime type");
        let (info, poster) = super::describe(&path, &mime);
        let Some(AttachmentInfo::Video(video)) = info else {
            panic!("a video info");
        };
        assert_eq!(video.width, Some(UInt::from(320u32)));
        assert_eq!(video.height, Some(UInt::from(240u32)));
        assert!(video.duration.is_some_and(|length| length.as_secs() >= 2));
        let poster = poster.expect("a poster");
        assert_eq!(
            (poster.width, poster.height),
            (UInt::from(320u32), UInt::from(240u32))
        );
    }
}
