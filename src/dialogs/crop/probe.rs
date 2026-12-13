// Tells whether a picture animates before the crop dialog decodes it.

#[derive(Debug, PartialEq)]
pub(super) enum Probe {
    Moving,
    Still,
    Decode,
}

// The animation decoder keeps every frame at full size.
pub(super) fn probe(bytes: &[u8]) -> Probe {
    match motion(bytes) {
        Motion::Moving => Probe::Moving,
        Motion::Still => Probe::Still,
        _ if crate::support::image_size::animatable_size(bytes) => Probe::Decode,
        // Cropping keeps only the first frame, so a format that animates and can't be read
        // is refused.
        Motion::Unknown => Probe::Moving,
        Motion::Other => Probe::Still,
    }
}

#[derive(Debug, PartialEq)]
enum Motion {
    Moving,
    Still,
    // A format that can animate, but the walk stopped before it could tell.
    Unknown,
    // A format with no animation mark in its header.
    Other,
}

fn motion(bytes: &[u8]) -> Motion {
    let known = |frames: Option<bool>| match frames {
        Some(true) => Motion::Moving,
        Some(false) => Motion::Still,
        None => Motion::Unknown,
    };
    if let Some(gif) = crate::support::image_size::gif::scan(bytes) {
        known(gif.frames.map(|frames| frames > 1))
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        known(apng_frames(bytes).map(|frames| frames > 1))
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        let Some(kind) = bytes.get(12..16) else {
            return Motion::Unknown;
        };
        if kind == b"VP8X" {
            known(bytes.get(20).map(|flags| flags & 0x02 != 0))
        } else {
            Motion::Still
        }
    } else if let Some(sequence) = ftyp_sequence(bytes) {
        sequence
    } else {
        Motion::Other
    }
}

// The `acTL` frame count, 1 for a PNG with no `acTL` before `IDAT`. Walks whole chunks, so
// chunk data can't fake a type. `None` when the chunks end before `IDAT`.
fn apng_frames(bytes: &[u8]) -> Option<u32> {
    let be32 = |at: usize| {
        let word = bytes.get(at..at + 4)?;
        Some(u32::from_be_bytes([word[0], word[1], word[2], word[3]]))
    };
    let mut at = 8_usize;
    loop {
        let length = usize::try_from(be32(at)?).unwrap_or(usize::MAX);
        match bytes.get(at + 4..at + 8)? {
            b"acTL" => {
                if length < 4 {
                    return None;
                }
                return be32(at + 8);
            }
            b"IDAT" => return Some(1),
            _ => at = at.checked_add(12)?.checked_add(length)?,
        }
    }
}

// Whether an ISO media `ftyp` box names an AVIF or HEIF image sequence brand. `None` when
// `bytes` has no `ftyp` box; `Unknown` when the box is too short to hold a major brand.
fn ftyp_sequence(bytes: &[u8]) -> Option<Motion> {
    if bytes.get(4..8)? != b"ftyp" {
        return None;
    }
    let be = |range: std::ops::Range<usize>| {
        let word = bytes.get(range)?;
        Some(
            word.iter()
                .fold(0_u64, |sum, &byte| (sum << 8) | u64::from(byte)),
        )
    };
    // Size 0 runs to the end of the file, and size 1 puts a 64-bit size after the type.
    let (start, size) = match be(0..4)? {
        0 => (8, bytes.len()),
        1 => match be(8..16) {
            Some(large) => (16, usize::try_from(large).unwrap_or(usize::MAX)),
            None => return Some(Motion::Unknown),
        },
        size => (8, usize::try_from(size).unwrap_or(usize::MAX)),
    };
    // A box cut short may hold a sequence brand past the cut.
    let Some(body) = bytes.get(start..size).filter(|body| body.len() >= 4) else {
        return Some(Motion::Unknown);
    };
    // The major brand, a 4-byte minor version, then the compatible brands.
    let major = body.get(..4).into_iter();
    let compatible = body.get(8..).unwrap_or_default().as_chunks::<4>().0;
    let sequence = major
        .chain(compatible.iter().map(<[u8; 4]>::as_slice))
        .any(|brand| matches!(brand, b"avis" | b"msf1" | b"hevc" | b"hevx"));
    Some(if sequence {
        Motion::Moving
    } else {
        Motion::Still
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gif(frames: usize) -> Vec<u8> {
        let mut bytes = b"GIF89a\x02\0\x02\0\0\0\0".to_vec();
        for _ in 0..frames {
            bytes.extend([0x2C, 0, 0, 0, 0, 2, 0, 2, 0, 0, 2, 0]);
        }
        bytes.push(0x3B);
        bytes
    }

    #[test]
    fn probe_reads_gif_frames() {
        assert_eq!(probe(&gif(2)), Probe::Moving);
        assert_eq!(probe(&gif(1)), Probe::Still);
    }

    #[test]
    fn probe_reads_animation_flags() {
        let mut webp = b"RIFF\0\0\0\0WEBPVP8X\0\0\0\0".to_vec();
        webp.extend([0x02, 0, 0, 0]);
        assert_eq!(probe(&webp), Probe::Moving);
        let apng = b"\x89PNG\r\n\x1a\n\0\0\0\x08acTL\0\0\0\x02\0\0\0\0IDAT";
        assert_eq!(probe(apng), Probe::Moving);
    }

    fn png_of(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        for (kind, data) in chunks {
            bytes.extend(u32::try_from(data.len()).unwrap().to_be_bytes());
            bytes.extend(*kind);
            bytes.extend(*data);
            bytes.extend([0; 4]);
        }
        bytes
    }

    #[test]
    fn png_chunk_data_fakes_no_type() {
        let header: &[u8] = &[0; 13];
        let still = png_of(&[(b"IHDR", header), (b"tEXt", b"c\0acTL"), (b"IDAT", b"")]);
        assert_eq!(motion(&still), Motion::Still);
        let moving = png_of(&[
            (b"IHDR", header),
            (b"tEXt", b"c\0IDAT"),
            (b"acTL", &[0, 0, 0, 3, 0, 0, 0, 0]),
            (b"IDAT", b""),
        ]);
        assert_eq!(motion(&moving), Motion::Moving);
    }

    #[test]
    fn one_frame_apng_is_still() {
        let png = png_of(&[(b"acTL", &[0, 0, 0, 1, 0, 0, 0, 0]), (b"IDAT", b"")]);
        assert_eq!(motion(&png), Motion::Still);
    }

    #[test]
    fn png_cut_before_image_data_is_unknown() {
        let mut png = png_of(&[(b"IHDR", &[0; 13]), (b"IDAT", b"")]);
        png.truncate(20);
        assert_eq!(motion(&png), Motion::Unknown);
    }

    #[test]
    fn unreadable_large_gif_is_refused() {
        let mut gif = b"GIF89a".to_vec();
        gif.extend([0xD0, 0x07, 0xE8, 0x03, 0, 0, 0, 0x99]);
        assert_eq!(motion(&gif), Motion::Unknown);
        assert_eq!(probe(&gif), Probe::Moving);
    }

    #[test]
    fn image_sequence_brands_move() {
        let ftyp = |major: &[u8; 4], compatible: &[u8; 4]| {
            let mut bytes = vec![0, 0, 0, 20];
            bytes.extend(b"ftyp");
            bytes.extend(major);
            bytes.extend([0; 4]);
            bytes.extend(compatible);
            bytes
        };
        assert_eq!(motion(&ftyp(b"avif", b"mif1")), Motion::Still);
        assert_eq!(motion(&ftyp(b"avis", b"avif")), Motion::Moving);
        assert_eq!(motion(&ftyp(b"heic", b"msf1")), Motion::Moving);
        assert_eq!(motion(b"\xff\xd8\xff\xe0"), Motion::Other);
    }

    #[test]
    fn ftyp_size_forms() {
        let to_end = b"\0\0\0\0ftypavis\0\0\0\0avif";
        assert_eq!(motion(to_end), Motion::Moving);
        let large = b"\0\0\0\x01ftyp\0\0\0\0\0\0\0\x18avis\0\0\0\0";
        assert_eq!(motion(large), Motion::Moving);
        let cut = b"\0\0\0\x0aftypav";
        assert_eq!(motion(cut), Motion::Unknown);
        let no_large = b"\0\0\0\x01ftyp\0\0";
        assert_eq!(motion(no_large), Motion::Unknown);
        let past_end = b"\0\0\0\x18ftypavif\0\0\0\0";
        assert_eq!(motion(past_end), Motion::Unknown);
        let large_past_end = b"\0\0\0\x01ftyp\0\0\0\0\0\0\0\x40avif\0\0\0\0";
        assert_eq!(motion(large_past_end), Motion::Unknown);
    }

    #[test]
    fn probe_skips_large_canvas() {
        let png =
            gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 2000, 1000)
                .expect("a pixbuf")
                .save_to_bufferv("png", &[])
                .expect("a PNG");
        assert_eq!(probe(&png), Probe::Still);
    }

    #[test]
    fn short_actl_and_truncated_webp_are_unknown() {
        let short_actl = png_of(&[(b"acTL", &[0, 1]), (b"IDAT", b"")]);
        assert_eq!(motion(&short_actl), Motion::Unknown);
        assert_eq!(probe(&short_actl), Probe::Moving);
        assert_eq!(motion(b"RIFF\x10\0\0\0WEBP"), Motion::Unknown);
        assert_eq!(motion(b"RIFF\x10\0\0\0WEBPVP8X\0\0\0\0"), Motion::Unknown);
    }
}
