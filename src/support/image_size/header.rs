//! Declared size of a PNG, JPEG, GIF or WebP, read from its header with no decoder.
//! The loaders of gdk-pixbuf decode in full before a size callback can stop them.

/// `None` for another format or a header that ends early.
pub(super) fn declared_size(bytes: &[u8]) -> Option<(u32, u32)> {
    png_size(bytes)
        .or_else(|| jpeg_size(bytes))
        .or_else(|| gif_size(bytes))
        .or_else(|| webp_size(bytes))
}

fn gif_size(bytes: &[u8]) -> Option<(u32, u32)> {
    super::gif::scan(bytes).map(|gif| (gif.width, gif.height))
}

// The canvas of a WebP: the VP8X extended header, or the frame header of a
// simple lossless (VP8L) or lossy (VP8) file.
fn webp_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if !bytes.starts_with(b"RIFF") || bytes.get(8..12)? != b"WEBP" {
        return None;
    }
    let le_u24 = |at: usize| {
        Some(u32::from_le_bytes([
            *bytes.get(at)?,
            *bytes.get(at + 1)?,
            *bytes.get(at + 2)?,
            0,
        ]))
    };
    match bytes.get(12..16)? {
        b"VP8X" => Some((le_u24(24)? + 1, le_u24(27)? + 1)),
        b"VP8L" if *bytes.get(20)? == 0x2F => {
            let bits = u32::from(le_u16(bytes, 21)?) | (u32::from(le_u16(bytes, 23)?) << 16);
            Some(((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1))
        }
        b"VP8 " if bytes.get(23..26)? == [0x9D, 0x01, 0x2A] => Some((
            u32::from(le_u16(bytes, 26)? & 0x3FFF),
            u32::from(le_u16(bytes, 28)? & 0x3FFF),
        )),
        _ => None,
    }
}

fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    const MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";
    if !bytes.starts_with(MAGIC) || bytes.get(12..16)? != b"IHDR" {
        return None;
    }
    Some((be_u32(bytes, 16)?, be_u32(bytes, 20)?))
}

fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut at = 2;
    loop {
        if *bytes.get(at)? != 0xFF {
            return None;
        }
        let marker = *bytes.get(at + 1)?;
        match marker {
            // Fill bytes before a marker.
            0xFF => at += 1,
            // Markers with no length.
            0x01 | 0xD0..=0xD7 => at += 2,
            // SOF0 to SOF15, without DHT, JPG and DAC.
            0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) => {
                let height = be_u16(bytes, at + 5)?;
                let width = be_u16(bytes, at + 7)?;
                return Some((u32::from(width), u32::from(height)));
            }
            // Start of scan or end of image before a frame.
            0xDA | 0xD9 => return None,
            _ => at += 2 + usize::from(be_u16(bytes, at + 2)?),
        }
    }
}

fn be_u16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

pub(super) fn le_u16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn be_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::declared_size;

    #[test]
    fn png_size_read() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend_from_slice(&30_000_u32.to_be_bytes());
        png.extend_from_slice(&20_u32.to_be_bytes());
        assert_eq!(declared_size(&png), Some((30_000, 20)));
    }

    #[test]
    fn jpeg_size_after_segments() {
        let mut jpeg = vec![0xFF, 0xD8];
        // APP0 of 4 bytes, a fill byte, then SOF2 with height 600 and width 800.
        jpeg.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x04, 0xAA, 0xBB]);
        jpeg.extend_from_slice(&[0xFF, 0xFF, 0xC2, 0x00, 0x11, 0x08, 0x02, 0x58, 0x03, 0x20]);
        assert_eq!(declared_size(&jpeg), Some((800, 600)));
    }

    #[test]
    fn reads_logical_screen_of_gif() {
        assert_eq!(declared_size(b"GIF89a\x30\x75\x02\0"), Some((30_000, 2)));
        assert_eq!(declared_size(b"GIF87a\x02\0\x03\0"), Some((2, 3)));
    }

    #[test]
    fn truncated_header_no_size() {
        assert_eq!(declared_size(b""), None);
        assert_eq!(declared_size(b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0"), None);
        assert_eq!(declared_size(&[0xFF, 0xD8, 0xFF, 0xE0, 0x00]), None);
        assert_eq!(declared_size(&[0xFF, 0xD8, 0xFF, 0xDA, 0x00, 0x02]), None);
        assert_eq!(declared_size(b"GIF89a\x02\0\x02"), None);
        assert_eq!(declared_size(b"GIF90a\x02\0\x02\0"), None);
        assert_eq!(declared_size(b"II*\0"), None);
    }

    fn webp(fourcc: [u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut bytes = b"RIFF\0\0\0\0WEBP".to_vec();
        bytes.extend(fourcc);
        bytes.extend(u32::try_from(payload.len()).expect("small").to_le_bytes());
        bytes.extend(payload);
        bytes
    }

    #[test]
    fn reads_canvas_of_extended_webp() {
        // Flags and reserved bytes, then width 999 and height 1 999, each minus one.
        let payload = [0, 0, 0, 0, 0xE6, 0x03, 0, 0xCE, 0x07, 0];
        assert_eq!(declared_size(&webp(*b"VP8X", &payload)), Some((999, 1_999)));
    }

    #[test]
    fn reads_size_of_lossless_webp() {
        // Each edge is stored minus one in fourteen bits: 16 383 by 200.
        let bits: u32 = 0x3FFE | (0xC7 << 14);
        let mut payload = vec![0x2F];
        payload.extend(bits.to_le_bytes());
        assert_eq!(
            declared_size(&webp(*b"VP8L", &payload)),
            Some((16_383, 200))
        );
        payload[0] = 0x00;
        assert_eq!(
            declared_size(&webp(*b"VP8L", &payload)),
            None,
            "no signature"
        );
    }

    #[test]
    fn reads_size_of_lossy_webp() {
        // Frame tag, start code, then width 640 and height 480 with scale bits set.
        let payload = [0, 0, 0, 0x9D, 0x01, 0x2A, 0x80, 0xC2, 0xE0, 0x41];
        assert_eq!(declared_size(&webp(*b"VP8 ", &payload)), Some((640, 480)));
    }

    #[test]
    fn overlong_segment_stops_walk() {
        assert_eq!(declared_size(&[0xFF, 0xD8, 0xFF, 0xE1, 0xFF, 0xFF]), None);
    }
}
