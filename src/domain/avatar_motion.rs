use crate::domain::mime_type;

/// Largest encoded file size that animates. The paintable keeps the encoded bytes next to its
/// frames, which lets a released animation be rebuilt.
pub(crate) const MAX_ANIMATED_AVATAR_BYTES: usize = 2 * 1024 * 1024;

/// 25 s at the 20 ms minimum frame time. A longer loop holds more frames than an avatar needs.
pub(crate) const MAX_AVATAR_FRAMES: usize = 1_250;

/// Maximum decoded pixel data for one animation: every frame at full canvas size, 4 bytes
/// per pixel. A loader that keeps every frame decoded (WebP) holds at most this much.
pub(crate) const MAX_AVATAR_FRAME_BYTES: u64 = 16 * 1024 * 1024;

pub(crate) fn timeline_plays(autoplay: bool, motion_allowed: bool) -> bool {
    autoplay && motion_allowed
}

/// When false, the avatar shows its first frame.
pub(crate) fn animates(motion_allowed: bool, low_performance: bool, setting: bool) -> bool {
    motion_allowed && !low_performance && setting
}

/// Whether the animation is small enough to keep. A larger one shows as a still image.
pub(crate) fn animation_fits(encoded: usize, width: u32, height: u32, frames: usize) -> bool {
    let decoded = u64::from(width)
        .saturating_mul(u64::from(height))
        .saturating_mul(4)
        .saturating_mul(u64::try_from(frames).unwrap_or(u64::MAX));
    (1..=MAX_ANIMATED_AVATAR_BYTES).contains(&encoded)
        && (2..=MAX_AVATAR_FRAMES).contains(&frames)
        && width > 0
        && height > 0
        && decoded <= MAX_AVATAR_FRAME_BYTES
}

pub(crate) const MAX_LOG_FRAMES: usize = 5_000;

/// Maximum decoded bytes of a timeline image's frames. The loader keeps every frame that played.
pub(crate) const MAX_LOG_ANIMATION_BYTES: u64 = 512 * 1024 * 1024;

/// Over the limits above, a timeline image shows as a still image.
pub(crate) fn log_animation_fits(width: u32, height: u32, frames: usize) -> bool {
    let decoded = u64::from(width)
        .saturating_mul(u64::from(height))
        .saturating_mul(4)
        .saturating_mul(u64::try_from(frames).unwrap_or(u64::MAX));
    width > 0 && height > 0 && frames <= MAX_LOG_FRAMES && decoded <= MAX_LOG_ANIMATION_BYTES
}

/// Whether to fetch a room avatar as the whole file instead of a server thumbnail. True when the
/// room says the file is a GIF or WebP under [`MAX_ANIMATED_AVATAR_BYTES`]. A server that doesn't
/// make animated thumbnails returns a still one.
pub(crate) fn wants_whole_file(mimetype: Option<&str>, size: Option<u64>) -> bool {
    let animated_type = mime_type::is_gif(mimetype) || mime_type::is(mimetype, "image/webp");
    let cap = u64::try_from(MAX_ANIMATED_AVATAR_BYTES).unwrap_or(u64::MAX);
    animated_type && size.is_some_and(|size| size <= cap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_timeline_animation_shows_still() {
        assert!(log_animation_fits(500, 500, 400));
        assert!(!log_animation_fits(1224, 1224, 700));
        assert!(!log_animation_fits(10, 10, MAX_LOG_FRAMES + 1));
        assert!(!log_animation_fits(0, 10, 2));
    }

    #[test]
    fn animated_avatar_moves_when_allowed() {
        assert!(animates(true, false, true));
    }

    #[test]
    fn reduced_motion_stops_timeline_picture() {
        assert!(super::timeline_plays(true, true));
        assert!(!super::timeline_plays(true, false));
        assert!(!super::timeline_plays(false, true));
    }

    #[test]
    fn reduced_motion_freezes_avatar() {
        assert!(!animates(false, false, true));
    }

    #[test]
    fn avatar_still_in_low_performance() {
        assert!(!animates(true, true, true));
    }

    #[test]
    fn disabled_setting_keeps_still() {
        assert!(!animates(true, false, false));
    }

    #[test]
    fn each_input_alone_stops_it() {
        for mask in 0..8_u8 {
            let bit = |n: u8| mask & (1 << n) != 0;
            let expected = bit(0) && !bit(1) && bit(2);
            assert_eq!(animates(bit(0), bit(1), bit(2)), expected, "{mask:03b}");
        }
    }

    #[test]
    fn small_animation_fits() {
        assert!(animation_fits(40_000, 64, 64, 30));
        assert!(animation_fits(MAX_ANIMATED_AVATAR_BYTES, 64, 64, 2));
    }

    #[test]
    fn large_file_does_not_fit() {
        assert!(!animation_fits(MAX_ANIMATED_AVATAR_BYTES + 1, 64, 64, 2));
    }

    #[test]
    fn excess_frames_do_not_fit() {
        assert!(animation_fits(1_000, 8, 8, MAX_AVATAR_FRAMES));
        assert!(!animation_fits(1_000, 8, 8, MAX_AVATAR_FRAMES + 1));
    }

    #[test]
    fn decoded_frames_have_byte_limit() {
        // 512 x 512 at 4 bytes is 1 MiB a frame: 16 frames fit, 17 do not.
        assert!(animation_fits(100_000, 512, 512, 16));
        assert!(!animation_fits(100_000, 512, 512, 17));
        assert!(!animation_fits(100_000, 4_096, 4_096, 2));
    }

    #[test]
    fn single_frame_empty_canvas_static() {
        assert!(!animation_fits(1_000, 64, 64, 1));
        assert!(!animation_fits(1_000, 64, 64, 0));
        assert!(!animation_fits(1_000, 0, 64, 4));
        assert!(!animation_fits(0, 64, 64, 4));
    }

    #[test]
    fn huge_canvas_does_not_overflow() {
        assert!(!animation_fits(1_000, u32::MAX, u32::MAX, usize::MAX));
    }

    #[test]
    fn gif_webp_avatar_fetched_whole() {
        assert!(wants_whole_file(Some("image/gif"), Some(300_000)));
        assert!(wants_whole_file(Some(" image/GIF; x=y"), Some(300_000)));
        assert!(wants_whole_file(Some("image/webp "), Some(300_000)));
        assert!(wants_whole_file(Some("image/webp"), Some(300_000)));
        assert!(wants_whole_file(Some("IMAGE/GIF"), Some(1)));
    }

    #[test]
    fn still_or_missing_type_uses_thumbnail() {
        assert!(!wants_whole_file(Some("image/png"), Some(300_000)));
        assert!(!wants_whole_file(Some("image/jpeg"), Some(300_000)));
        assert!(!wants_whole_file(None, Some(300_000)));
    }

    #[test]
    fn oversize_or_unsized_gif_uses_thumbnail() {
        let cap = u64::try_from(MAX_ANIMATED_AVATAR_BYTES).expect("fits");
        assert!(wants_whole_file(Some("image/gif"), Some(cap)));
        assert!(!wants_whole_file(Some("image/gif"), Some(cap + 1)));
        assert!(!wants_whole_file(Some("image/gif"), None));
    }
}
