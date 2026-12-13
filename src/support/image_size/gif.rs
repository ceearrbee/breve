//! Walks GIF blocks without a decoder to get the frame count and the largest frame area. A
//! frame can exceed the logical screen, and the loader allocates by frame.

use super::header::le_u16;

pub(crate) struct Gif {
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// `None` when the walk stops at a cut or an unknown block.
    pub(crate) frames: Option<usize>,
}

/// `None` for another format or a header too short to hold the logical screen.
pub(crate) fn scan(bytes: &[u8]) -> Option<Gif> {
    if !bytes.starts_with(b"GIF87a") && !bytes.starts_with(b"GIF89a") {
        return None;
    }
    let mut gif = Gif {
        width: u32::from(le_u16(bytes, 6)?),
        height: u32::from(le_u16(bytes, 8)?),
        frames: None,
    };
    gif.frames = walk(bytes, &mut gif);
    Some(gif)
}

// Counts image descriptors and widens `gif` to each. A file that ends without a trailer
// keeps the frames counted so far.
fn walk(bytes: &[u8], gif: &mut Gif) -> Option<usize> {
    let mut at = 13 + color_table(*bytes.get(10)?);
    let mut frames = 0_usize;
    loop {
        let Some(&block) = bytes.get(at) else {
            return Some(frames);
        };
        match block {
            0x3B => return Some(frames),
            // Some encoders leave pad bytes between blocks. Only zero is accepted, and any other
            // unknown block refuses the file.
            0x00 => at += 1,
            // An extension: label, then sub-blocks.
            0x21 => at = skip_sub_blocks(bytes, at + 2)?,
            // An image: descriptor, local color table, LZW code size, sub-blocks.
            0x2C => {
                let edge = |offset: usize| Some(u32::from(le_u16(bytes, at + offset)?));
                gif.width = gif.width.max(edge(1)? + edge(5)?);
                gif.height = gif.height.max(edge(3)? + edge(7)?);
                let local = color_table(*bytes.get(at + 9)?);
                at = skip_sub_blocks(bytes, at + 10 + local + 1)?;
                frames += 1;
            }
            _ => return None,
        }
    }
}

fn color_table(flags: u8) -> usize {
    if flags & 0x80 == 0 {
        0
    } else {
        3 << ((flags & 7) + 1)
    }
}

// The offset after the data sub-blocks at `at` and their zero terminator.
fn skip_sub_blocks(bytes: &[u8], mut at: usize) -> Option<usize> {
    loop {
        let len = usize::from(*bytes.get(at)?);
        at = at.checked_add(1 + len)?;
        if len == 0 {
            return Some(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::scan;

    fn gif(screen: u16, left: u16, top: u16, width: u16, height: u16) -> Vec<u8> {
        let mut bytes = b"GIF89a".to_vec();
        bytes.extend(screen.to_le_bytes());
        bytes.extend(screen.to_le_bytes());
        bytes.extend([0, 0, 0, 0x2C]);
        for value in [left, top, width, height] {
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend([0, 2, 0, 0x3B]);
        bytes
    }

    #[test]
    fn large_frame_sets_size() {
        let lie = scan(&gif(10, 0, 0, 30_000, 30_000)).expect("a GIF");
        assert_eq!(
            (lie.width, lie.height, lie.frames),
            (30_000, 30_000, Some(1))
        );
    }

    #[test]
    fn frame_offset_counts_toward_size() {
        let far = scan(&gif(10, 60_000, 5, 1, 1)).expect("a GIF");
        assert_eq!((far.width, far.height), (60_001, 10));
    }

    #[test]
    fn inner_frame_keeps_screen_size() {
        let fits = scan(&gif(100, 10, 10, 20, 20)).expect("a GIF");
        assert_eq!((fits.width, fits.height), (100, 100));
    }

    #[test]
    fn truncated_gif_returns_size_without_frames() {
        let mut bytes = gif(10, 0, 0, 500, 400);
        bytes.truncate(bytes.len() - 2);
        let cut = scan(&bytes).expect("a GIF");
        assert_eq!((cut.width, cut.height, cut.frames), (500, 400, None));
        let screen = scan(b"GIF89a\x30\x75\x02\0").expect("a screen");
        assert_eq!(
            (screen.width, screen.height, screen.frames),
            (30_000, 2, None)
        );
        assert!(scan(b"GIF89a\x02\0\x02").is_none());
    }
}
