//! Counts GIF and WebP frames by walking blocks. Long animations are refused before decoding.

pub(super) fn frame_count(bytes: &[u8]) -> Option<usize> {
    gif_frames(bytes).or_else(|| webp_frames(bytes))
}

/// Checks the magic bytes for GIF or WebP. A sender can declare `image/gif` for any file.
pub(crate) fn may_animate(bytes: &[u8]) -> bool {
    bytes.starts_with(b"GIF8") || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
}

/// Whether `bytes` fits [`crate::domain::avatar_motion::log_animation_fits`]. A GIF or WebP with
/// uncountable frames is refused. The loader keeps frames read before a cut.
pub(crate) fn log_animation_fits_bytes(bytes: &[u8]) -> bool {
    let Some(frames) = frame_count(bytes) else {
        return !may_animate(bytes);
    };
    let Some((width, height)) = crate::support::image_size::header_size(bytes) else {
        return false;
    };
    let edge = |edge: i32| u32::try_from(edge).unwrap_or(0);
    crate::domain::avatar_motion::log_animation_fits(edge(width), edge(height), frames)
}

fn gif_frames(bytes: &[u8]) -> Option<usize> {
    crate::support::image_size::gif::scan(bytes)?.frames
}

fn webp_frames(bytes: &[u8]) -> Option<usize> {
    if !bytes.starts_with(b"RIFF") || bytes.get(8..12)? != b"WEBP" {
        return None;
    }
    let mut at = 12_usize;
    let mut frames = 0_usize;
    let mut image = false;
    while at < bytes.len() {
        // A tail of zero bytes too short for a chunk is padding.
        if bytes.len() - at < 8 && bytes[at..].iter().all(|byte| *byte == 0) {
            break;
        }
        let fourcc = bytes.get(at..at + 4)?;
        let size = u32::from_le_bytes(bytes.get(at + 4..at + 8)?.try_into().ok()?);
        let size = usize::try_from(size).ok()?;
        match fourcc {
            b"ANMF" => frames += 1,
            b"VP8 " | b"VP8L" | b"VP8X" => image = true,
            _ => {}
        }
        // A chunk of an odd size has one byte of padding.
        at = at
            .checked_add(8)?
            .checked_add(size)?
            .checked_add(size & 1)?;
    }
    match frames {
        0 if image => Some(1),
        0 => None,
        n => Some(n),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gif_pad_bytes_skipped_between_blocks() {
        let mut bytes = gif_of(10, 10, 3);
        bytes.insert(13, 0);
        let last = bytes.len() - 1;
        bytes.insert(last, 0);
        assert_eq!(frame_count(&bytes), Some(3));
    }

    #[test]
    fn webp_trailing_zeros_skipped() {
        let mut bytes = webp(&[(b"VP8X", 10), (b"ANMF", 16), (b"ANMF", 16)]);
        bytes.extend([0, 0, 0]);
        assert_eq!(frame_count(&bytes), Some(2));
    }

    fn gif_of(width: u16, height: u16, frames: usize) -> Vec<u8> {
        let mut bytes = b"GIF89a".to_vec();
        bytes.extend(width.to_le_bytes());
        bytes.extend(height.to_le_bytes());
        bytes.extend([0, 0, 0]);
        for _ in 0..frames {
            bytes.extend([0x2C, 0, 0, 0, 0]);
            bytes.extend(width.to_le_bytes());
            bytes.extend(height.to_le_bytes());
            bytes.extend([0, 2, 0]);
        }
        bytes.push(0x3B);
        bytes
    }

    #[test]
    fn log_refuses_animation_past_bound() {
        assert!(super::log_animation_fits_bytes(&gif_of(400, 300, 50)));
        assert!(!super::log_animation_fits_bytes(&gif_of(1224, 1224, 700)));
        assert!(
            super::log_animation_fits_bytes(b"not a picture"),
            "the loader decides"
        );
        // Uncountable GIFs (cut inside a frame or with an unknown block) are refused. The loader
        // keeps the frames before the cut.
        let mut cut = gif_of(1224, 1224, 700);
        cut.truncate(cut.len() - 3);
        assert!(!super::log_animation_fits_bytes(&cut));
        let mut odd = gif_of(1224, 1224, 700);
        *odd.last_mut().expect("a trailer") = 0x99;
        assert!(!super::log_animation_fits_bytes(&odd));
    }

    // A 2x2 GIF with two frames, a global color table and a loop extension.
    const TWO_FRAMES: &[u8] = &[
        0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x02, 0x00, 0x02, 0x00, 0x81, 0x00, 0x00, 0xff, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x21, 0xff, 0x0b, 0x4e, 0x45,
        0x54, 0x53, 0x43, 0x41, 0x50, 0x45, 0x32, 0x2e, 0x30, 0x03, 0x01, 0x00, 0x00, 0x00, 0x21,
        0xf9, 0x04, 0x00, 0x03, 0x00, 0x00, 0x00, 0x2c, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x02,
        0x00, 0x00, 0x08, 0x06, 0x00, 0x01, 0x08, 0x04, 0x10, 0x10, 0x00, 0x21, 0xf9, 0x04, 0x01,
        0x03, 0x00, 0x01, 0x00, 0x2c, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x02, 0x00, 0x81, 0x00,
        0x00, 0xff, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x08, 0x06, 0x00, 0x01,
        0x08, 0x04, 0x10, 0x10, 0x00, 0x3b,
    ];

    // A 1x1 GIF with one frame and no color table.
    const ONE_FRAME: &[u8] = &[
        0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x2c, 0x00,
        0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x02, 0x02, 0x44, 0x01, 0x00, 0x3b,
    ];

    fn webp(chunks: &[(&[u8; 4], usize)]) -> Vec<u8> {
        let mut body = b"WEBP".to_vec();
        for (fourcc, len) in chunks {
            body.extend(*fourcc);
            body.extend(u32::try_from(*len).expect("small").to_le_bytes());
            body.extend(std::iter::repeat_n(0_u8, *len + (*len & 1)));
        }
        let mut out = b"RIFF".to_vec();
        out.extend(u32::try_from(body.len()).expect("small").to_le_bytes());
        out.extend(body);
        out
    }

    #[test]
    fn gif_counts_each_image() {
        assert_eq!(frame_count(TWO_FRAMES), Some(2));
        assert_eq!(frame_count(ONE_FRAME), Some(1));
    }

    #[test]
    fn gif_missing_trailer_still_counts() {
        assert_eq!(frame_count(&TWO_FRAMES[..TWO_FRAMES.len() - 1]), Some(2));
    }

    #[test]
    fn cut_gif_is_broken() {
        assert_eq!(frame_count(&TWO_FRAMES[..70]), None);
    }

    #[test]
    fn unknown_block_gif_is_broken() {
        let mut bytes = ONE_FRAME.to_vec();
        bytes[13] = 0x99;
        assert_eq!(frame_count(&bytes), None);
    }

    #[test]
    fn webp_counts_its_animation_frames() {
        let animated = webp(&[(b"VP8X", 10), (b"ANIM", 6), (b"ANMF", 17), (b"ANMF", 16)]);
        assert_eq!(frame_count(&animated), Some(2));
    }

    #[test]
    fn still_webp_is_one_frame() {
        assert_eq!(frame_count(&webp(&[(b"VP8L", 9)])), Some(1));
        assert_eq!(frame_count(&webp(&[(b"VP8X", 10), (b"VP8 ", 20)])), Some(1));
    }

    #[test]
    fn bad_webp_has_no_count() {
        assert_eq!(frame_count(&webp(&[(b"EXIF", 4)])), None);
        let cut = webp(&[(b"VP8X", 10), (b"ANMF", 16)]);
        assert_eq!(frame_count(&cut[..cut.len() - 20]), None);
    }

    #[test]
    fn another_format_has_no_count() {
        assert_eq!(frame_count(b"\x89PNG\r\n\x1a\n"), None);
        assert_eq!(frame_count(b"RIFF\0\0\0\0WAVE"), None);
        assert_eq!(frame_count(b""), None);
        assert_eq!(frame_count(b"GIF89a"), None);
    }
}
