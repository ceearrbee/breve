//! Removes EXIF, XMP, IPTC, comments, thumbnail and trailer from a JPEG, PNG, WebP, HEIC, AVIF or
//! TIFF before upload. Pixels and the color profile stay.
// Each format keeps an allow-list of the parts that draw the image, except HEIF properties, which
// have a drop list. A HEIF thumbnail stays. A JPEG, PNG or WebP that the camera rotated gets a new
// EXIF block that holds only the rotation.

use img_parts::jpeg::{markers, Jpeg, JpegSegment};
use img_parts::png::Png;
use img_parts::riff::RiffContent;
use img_parts::webp::WebP;
use img_parts::{Bytes, ImageEXIF};
use std::io::Read;

mod heif;
mod tiff;

// Header of an APP2 segment that holds a color profile.
const ICC_HEADER: &[u8] = b"ICC_PROFILE\0";
// Header of the APP14 segment that names the color transform.
const ADOBE_HEADER: &[u8] = b"Adobe";
// PNG chunks that draw the image: critical, color, transparency, pixel size and animation.
const PNG_KEEP: [[u8; 4]; 18] = [
    *b"IHDR", *b"PLTE", *b"IDAT", *b"IEND", *b"tRNS", *b"cHRM", *b"gAMA", *b"iCCP", *b"sBIT",
    *b"sRGB", *b"cICP", *b"mDCV", *b"cLLI", *b"bKGD", *b"pHYs", *b"acTL", *b"fcTL", *b"fdAT",
];
const WEBP_KEEP: [[u8; 4]; 7] = [
    *b"VP8 ", *b"VP8L", *b"VP8X", *b"ALPH", *b"ANIM", *b"ANMF", *b"ICCP",
];
const WEBP_XMP_FLAG: u8 = 0x04;
// Bytes that a file may name more than once, such as a color profile that its pages share. A
// crafted file can name one range thousands of times.
const MAX_SHARED: usize = 64 << 20;

/// Follows the `strip-image-metadata` key so uploads on a worker can read it. On by default.
pub(crate) static STRIP: std::sync::LazyLock<std::sync::Arc<std::sync::atomic::AtomicBool>> =
    std::sync::LazyLock::new(|| std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)));

/// `data` cleaned if [`STRIP`] is on and `mime` is a format [`clean`] reads, else unchanged.
/// `None` if cleaning a readable format failed. The data must not be sent with its metadata.
pub(crate) fn for_upload(mime: &str, data: Vec<u8>) -> Option<Vec<u8>> {
    if !STRIP.load(std::sync::atomic::Ordering::Relaxed) || !cleans(mime) || !read_format(&data) {
        return Some(data);
    }
    clean(&data).map(|cleaned| cleaned.bytes)
}

/// Whether `bytes` start as a format that must go through [`clean`]. An HEIF file with unknown
/// brands and a `BigTIFF` count too, so they are refused and never sent with their metadata.
pub(crate) fn read_format(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, markers::SOI])
        || bytes.starts_with(b"\x89PNG")
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
        || tiff::is_tiff(bytes)
        || bytes.get(4..8) == Some(b"ftyp")
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Cleaned {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
}

/// `None` for an unsupported format or a damaged file.
pub(crate) fn clean(bytes: &[u8]) -> Option<Cleaned> {
    let data = || Bytes::copy_from_slice(bytes);
    if bytes.starts_with(&[0xFF, markers::SOI]) {
        return Some(Cleaned {
            bytes: clean_jpeg(Jpeg::from_bytes(data()).ok()?)?,
            mime: "image/jpeg",
        });
    }
    if bytes.starts_with(b"\x89PNG") {
        let mut png = Png::from_bytes(data()).ok()?;
        let turn = png.exif().map_or(0, |exif| orientation(&exif));
        png.chunks_mut()
            .retain(|chunk| PNG_KEEP.contains(&chunk.kind()));
        png.set_exif(turn_block(turn));
        return Some(Cleaned {
            bytes: png.encoder().bytes().to_vec(),
            mime: "image/png",
        });
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        let mut webp = WebP::from_bytes(data()).ok()?;
        let turn = webp.exif().map_or(0, |exif| orientation(&exif));
        webp.chunks_mut()
            .retain(|chunk| WEBP_KEEP.contains(&chunk.id()));
        // Also sets the flags of the extended header for EXIF and ICC.
        webp.set_exif(turn_block(turn));
        clear_xmp_flag(&mut webp);
        return Some(Cleaned {
            bytes: webp.encoder().bytes().to_vec(),
            mime: "image/webp",
        });
    }
    if tiff::is_tiff(bytes) {
        return Some(Cleaned {
            bytes: tiff::clean(bytes)?,
            mime: "image/tiff",
        });
    }
    let mime = heif::mime(bytes)?;
    Some(Cleaned {
        bytes: heif::clean(bytes)?,
        mime,
    })
}

fn clean_jpeg(mut jpeg: Jpeg) -> Option<Vec<u8>> {
    let turn = jpeg.exif().map_or(0, |exif| orientation(&exif));
    jpeg.segments_mut().retain(retains_segment);
    jpeg.set_exif(turn_block(turn));
    // The scan holds the rest of the file, so cut it at the end of the image.
    let mut head = 2;
    for segment in jpeg.segments() {
        head += segment.len();
        if segment.marker() == markers::SOS {
            break;
        }
    }
    let mut bytes = jpeg.encoder().bytes().to_vec();
    let end = bytes
        .get(head..)?
        .windows(2)
        .position(|pair| pair == [0xFF, markers::EOI])?;
    bytes.truncate(head + end + 2);
    Some(bytes)
}

// Keeps the frame, tables, scan, color profile and color transform.
fn retains_segment(segment: &JpegSegment) -> bool {
    let contents = segment.contents();
    match segment.marker() {
        markers::SOF0..=markers::SOF15 | markers::SOS | markers::DQT | markers::DRI => true,
        markers::APP2 => contents.starts_with(ICC_HEADER),
        markers::APP14 => contents.starts_with(ADOBE_HEADER),
        _ => false,
    }
}

// An EXIF block holding only `orientation`; `None` for upright (1) or an invalid value.
fn turn_block(orientation: u16) -> Option<Bytes> {
    if !(2..=8).contains(&orientation) {
        return None;
    }
    let mut block = b"MM\0*".to_vec();
    block.extend_from_slice(&8u32.to_be_bytes());
    block.extend_from_slice(&1u16.to_be_bytes());
    block.extend_from_slice(&0x0112u16.to_be_bytes());
    block.extend_from_slice(&3u16.to_be_bytes());
    block.extend_from_slice(&1u32.to_be_bytes());
    block.extend_from_slice(&orientation.to_be_bytes());
    block.extend_from_slice(&[0, 0]);
    block.extend_from_slice(&0u32.to_be_bytes());
    Some(Bytes::from(block))
}

// Clears the XMP flag of the extended header, which `set_exif` keeps.
fn clear_xmp_flag(webp: &mut WebP) {
    for chunk in webp.chunks_mut() {
        if chunk.id() != *b"VP8X" {
            continue;
        }
        if let RiffContent::Data(data) = chunk.content_mut() {
            let mut header = data.to_vec();
            if let Some(flags) = header.first_mut() {
                *flags &= !WEBP_XMP_FLAG;
            }
            *data = Bytes::from(header);
        }
    }
}

/// Orientation tag (0x0112) in the first directory of a TIFF block. 1 is upright; 0 means
/// no tag or a damaged block.
pub(crate) fn orientation(tiff: &[u8]) -> u16 {
    read_orientation(tiff).unwrap_or(0)
}

fn read_orientation(tiff: &[u8]) -> Option<u16> {
    let big = match tiff.get(..4)? {
        b"MM\0*" => true,
        b"II*\0" => false,
        _ => return None,
    };
    let u16_at = |at: usize| -> Option<u16> {
        let pair: [u8; 2] = tiff.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if big {
            u16::from_be_bytes(pair)
        } else {
            u16::from_le_bytes(pair)
        })
    };
    let quad: [u8; 4] = tiff.get(4..8)?.try_into().ok()?;
    let directory = usize::try_from(if big {
        u32::from_be_bytes(quad)
    } else {
        u32::from_le_bytes(quad)
    })
    .ok()?;
    let entries = u16_at(directory)?;
    (0..usize::from(entries)).find_map(|index| {
        let entry = directory
            .checked_add(2)?
            .checked_add(index.checked_mul(12)?)?;
        (u16_at(entry)? == 0x0112).then(|| u16_at(entry + 8))?
    })
}

const FOLDER: &str = "cleaned";
// The bytes that `read_format` looks at.
const FORMAT_LEN: u64 = 12;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Cleaning {
    AsItIs,
    /// The cleaned copy, which the caller deletes with [`discard`], and its MIME type.
    Cleaned(std::path::PathBuf, &'static str),
}

/// A cleaned copy of the image at `path`, under the same name. `None` if the read, the
/// cleaning or the write failed, and the caller then sends nothing.
pub(crate) fn cleaned_copy(path: &std::path::Path) -> Option<Cleaning> {
    let name = path.file_name()?;
    let mut file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.by_ref()
        .take(FORMAT_LEN)
        .read_to_end(&mut bytes)
        .ok()?;
    if !read_format(&bytes) {
        return Some(Cleaning::AsItIs);
    }
    file.read_to_end(&mut bytes).ok()?;
    let cleaned = clean(&bytes)?;
    let folder = super::paths::private_cache_dir(FOLDER)?;
    let unique = folder.join(format!("{:016x}", rand::random::<u64>()));
    super::paths::create_private_dir(&unique).ok()?;
    let out = unique.join(name);
    if let Err(error) = super::paths::write_private(&out, &cleaned.bytes) {
        tracing::warn!(%error, "failed to write cleaned picture");
        discard(&out);
        return None;
    }
    Some(Cleaning::Cleaned(out, cleaned.mime))
}

pub(crate) fn discard(copy: &std::path::Path) {
    if let Some(folder) = copy.parent() {
        crate::logging::warn_err(
            "failed to remove cleaned picture",
            std::fs::remove_dir_all(folder),
        );
    }
}

/// Deletes a cleaned copy when dropped. A canceled send leaves no copy behind.
pub(crate) struct Discard(pub(crate) std::path::PathBuf);

impl Drop for Discard {
    fn drop(&mut self) {
        discard(&self.0);
    }
}

// Every picture. The type can come from a name, so `read_format` then decides by the bytes.
pub(crate) fn cleans(mime: &str) -> bool {
    mime.starts_with("image/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_guard_removes_copy() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let folder = dir.path().join("copy");
        std::fs::create_dir(&folder).expect("the folder");
        let copy = folder.join("cat.png");
        std::fs::write(&copy, b"x").expect("the copy");
        drop(Discard(copy));
        assert!(!folder.exists());
    }

    fn tiff(tag: u16, value: u16) -> Vec<u8> {
        let mut block = b"II*\0".to_vec();
        block.extend_from_slice(&8u32.to_le_bytes());
        block.extend_from_slice(&1u16.to_le_bytes());
        block.extend_from_slice(&tag.to_le_bytes());
        block.extend_from_slice(&3u16.to_le_bytes());
        block.extend_from_slice(&1u32.to_le_bytes());
        block.extend_from_slice(&value.to_le_bytes());
        block.extend_from_slice(&[0, 0]);
        block.extend_from_slice(&0u32.to_le_bytes());
        block
    }

    fn tiff_be(tag: u16, value: u16) -> Vec<u8> {
        let mut block = b"MM\0*".to_vec();
        block.extend_from_slice(&8u32.to_be_bytes());
        block.extend_from_slice(&1u16.to_be_bytes());
        block.extend_from_slice(&tag.to_be_bytes());
        block.extend_from_slice(&3u16.to_be_bytes());
        block.extend_from_slice(&1u32.to_be_bytes());
        block.extend_from_slice(&value.to_be_bytes());
        block.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        block
    }

    fn jpeg() -> Vec<u8> {
        let pixbuf = gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 4, 2)
            .expect("a pixbuf");
        pixbuf.fill(0x3366_99ff);
        pixbuf.save_to_bufferv("jpeg", &[]).expect("a JPEG")
    }

    fn with_exif(picture: &[u8], exif: &[u8]) -> Vec<u8> {
        let mut jpeg = Jpeg::from_bytes(Bytes::copy_from_slice(picture)).expect("a JPEG");
        jpeg.set_exif(Some(Bytes::copy_from_slice(exif)));
        jpeg.encoder().bytes().to_vec()
    }

    #[test]
    fn orientation_reads_both_orders() {
        assert_eq!(orientation(&tiff(0x0112, 6)), 6);
        assert_eq!(orientation(&tiff_be(0x0112, 8)), 8);
        assert_eq!(orientation(&tiff(0x0110, 6)), 0, "another tag");
        assert_eq!(orientation(b"II*\0\xff\xff\xff\xff"), 0, "a bad offset");
        assert_eq!(orientation(b"nope"), 0);
        assert_eq!(orientation(&[]), 0);
    }

    #[test]
    fn unreadable_layout_not_sent() {
        let big = |mark: &[u8]| [mark, b"\x08\0\0\0GPS"].concat();
        assert_eq!(for_upload("image/tiff", big(b"II+\0")), None);
        assert_eq!(for_upload("image/tiff", big(b"MM\0+")), None);
        let unknown = b"\0\0\0\x10ftypavci\0\0\0\0GPS".to_vec();
        assert_eq!(for_upload("image/heif", unknown.clone()), None);
        assert_eq!(
            for_upload("image/avci", unknown),
            None,
            "the type GIO gives"
        );
    }

    #[test]
    fn position_in_jpeg_goes() {
        // A GPS directory pointer (0x8825) stands for the position.
        let picture = with_exif(&jpeg(), &tiff(0x8825, 26));
        assert!(Jpeg::from_bytes(Bytes::from(picture.clone()))
            .expect("a JPEG")
            .exif()
            .is_some());
        let cleaned = clean(&picture).expect("a JPEG cleans");
        assert_eq!(cleaned.mime, "image/jpeg");
        let after = Jpeg::from_bytes(Bytes::from(cleaned.bytes)).expect("still a JPEG");
        assert!(after.exif().is_none());
        assert!(after.segments_by_marker(markers::APP1).next().is_none());
    }

    #[test]
    fn jpeg_clean_leaves_only_orientation() {
        let original = jpeg();
        let picture = with_exif(&original, &tiff(0x0112, 6));
        let cleaned = clean(&picture).expect("a JPEG cleans");
        let after = Jpeg::from_bytes(Bytes::from(cleaned.bytes)).expect("a JPEG");
        let exif = after.exif().expect("the turn stays");
        assert_eq!(orientation(&exif), 6);
        assert_eq!(exif.len(), 26, "one entry only");
        assert_eq!(after.dimensions(), Some((4, 2)), "the same pixels");

        let odd = with_exif(&original, &tiff(0x0112, 9));
        let after =
            Jpeg::from_bytes(Bytes::from(clean(&odd).expect("cleans").bytes)).expect("a JPEG");
        assert!(after.exif().is_none(), "9 is not a turn");
    }

    #[test]
    fn jpeg_clean_strips_metadata_and_tail() {
        let mut parsed = Jpeg::from_bytes(Bytes::from(jpeg())).expect("a JPEG");
        let segment = |marker, contents: &'static [u8]| {
            JpegSegment::new_with_contents(marker, Bytes::from_static(contents))
        };
        let segments = parsed.segments_mut();
        segments.insert(0, segment(markers::APP2, b"ICC_PROFILE\0\x01\x01data"));
        segments.insert(0, segment(markers::APP11, b"JUMBF c2pa claim"));
        segments.insert(0, segment(markers::APP0, b"JFXX\0\x10thumb"));
        let mut bytes = parsed.encoder().bytes().to_vec();
        bytes.extend_from_slice(b"ftypmp42 a video after the picture");

        let cleaned = clean(&bytes).expect("a JPEG cleans").bytes;
        assert!(
            cleaned.ends_with(&[0xFF, markers::EOI]),
            "nothing after the end"
        );
        let after = Jpeg::from_bytes(Bytes::from(cleaned)).expect("still a JPEG");
        let kept: Vec<u8> = after.segments().iter().map(JpegSegment::marker).collect();
        assert!(!kept.contains(&markers::APP0) && !kept.contains(&markers::APP11));
        assert!(kept.contains(&markers::APP2), "the color profile");
        assert!(kept.contains(&markers::SOS) && kept.contains(&markers::DQT));
    }

    #[test]
    fn xmp_flag_goes_from_webp() {
        use img_parts::riff::RiffChunk;
        let mut header = vec![super::WEBP_XMP_FLAG | 0x10];
        header.extend_from_slice(&[0; 9]);
        let data = |bytes: Vec<u8>| RiffContent::Data(Bytes::from(bytes));
        let riff = RiffChunk::new(
            *b"RIFF",
            RiffContent::List {
                kind: Some(*b"WEBP"),
                subchunks: vec![
                    RiffChunk::new(*b"VP8X", data(header)),
                    RiffChunk::new(*b"ALPH", data(Vec::new())),
                    RiffChunk::new(*b"XMP ", data(b"<x:xmpmeta/>".to_vec())),
                ],
            },
        );
        let bytes = riff.encoder().bytes().to_vec();
        let cleaned = clean(&bytes).expect("a WebP cleans");
        let after = WebP::from_bytes(Bytes::from(cleaned.bytes)).expect("still a WebP");
        assert!(after.chunk_by_id(*b"XMP ").is_none());
        if let Some(RiffContent::Data(flags)) = after.chunk_by_id(*b"VP8X").map(RiffChunk::content)
        {
            assert_eq!(flags[0] & super::WEBP_XMP_FLAG, 0);
        }
    }

    #[test]
    fn only_drawing_png_chunks_stay() {
        let pixbuf = gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, true, 8, 2, 2)
            .expect("a pixbuf");
        let bytes = pixbuf.save_to_bufferv("png", &[]).expect("a PNG");
        let mut png = Png::from_bytes(Bytes::from(bytes)).expect("a PNG");
        let at = png.chunks().len() - 1;
        let extra: [([u8; 4], Vec<u8>); 4] = [
            (*b"iTXt", b"XML:com.adobe.xmp\0".to_vec()),
            (*b"tIME", vec![7, 234, 1, 1, 0, 0, 0]),
            (*b"caBX", b"c2pa".to_vec()),
            (*b"eXIf", tiff(0x8825, 1)),
        ];
        for (kind, contents) in extra {
            png.chunks_mut().insert(
                at,
                img_parts::png::PngChunk::new(kind, Bytes::from(contents)),
            );
        }
        let cleaned = clean(&png.encoder().bytes()).expect("a PNG cleans");
        assert_eq!(cleaned.mime, "image/png");
        let after = Png::from_bytes(Bytes::from(cleaned.bytes)).expect("still a PNG");
        for kind in [*b"iTXt", *b"tIME", *b"caBX", *b"eXIf"] {
            assert!(after.chunk_by_type(kind).is_none());
        }
        assert!(after.chunk_by_type(*b"IDAT").is_some(), "the pixels stay");
    }

    #[test]
    fn upload_cleans_images_fails_closed() {
        let picture = with_exif(&jpeg(), &tiff(0x8825, 26));
        let sent = for_upload("image/jpeg", picture).expect("cleans");
        let after = Jpeg::from_bytes(Bytes::from(sent)).expect("a JPEG");
        assert!(after.exif().is_none());
        assert_eq!(
            for_upload("text/plain", b"hi".to_vec()),
            Some(b"hi".to_vec())
        );
        assert_eq!(
            for_upload("image/png", b"not a png".to_vec()),
            Some(b"not a png".to_vec()),
            "unreadable bytes unchanged"
        );
        assert_eq!(
            for_upload("image/png", b"\x89PNG\r\n\x1a\nbroken".to_vec()),
            None
        );
    }

    #[test]
    fn animated_png_keeps_its_frames() {
        let pixbuf = gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, true, 8, 2, 2)
            .expect("a pixbuf");
        let bytes = pixbuf.save_to_bufferv("png", &[]).expect("a PNG");
        let mut png = Png::from_bytes(Bytes::from(bytes)).expect("a PNG");
        let chunk = |kind: [u8; 4], contents: &'static [u8]| {
            img_parts::png::PngChunk::new(kind, Bytes::from_static(contents))
        };
        png.chunks_mut().insert(1, chunk(*b"fcTL", &[0; 26]));
        png.chunks_mut()
            .insert(1, chunk(*b"tEXt", b"Comment\0secret"));
        png.chunks_mut()
            .insert(1, chunk(*b"acTL", &[0, 0, 0, 1, 0, 0, 0, 0]));
        let cleaned = clean(&png.encoder().bytes()).expect("an APNG cleans");
        let after = Png::from_bytes(Bytes::from(cleaned.bytes)).expect("still a PNG");
        let kinds: Vec<[u8; 4]> = after
            .chunks()
            .iter()
            .map(img_parts::png::PngChunk::kind)
            .collect();
        let at = |kind: &[u8; 4]| kinds.iter().position(|k| k == kind).expect("kept");
        assert!(at(b"acTL") < at(b"fcTL") && at(b"fcTL") < at(b"IDAT"));
        assert!(!kinds.contains(b"tEXt"));
    }

    #[test]
    fn short_or_other_file_sent_as_is() {
        let dir = tempfile::tempdir().unwrap();
        for bytes in [&b""[..], b"GIF", b"GIF89a and the rest of it"] {
            let path = dir.path().join("picture.gif");
            std::fs::write(&path, bytes).unwrap();
            assert_eq!(cleaned_copy(&path), Some(Cleaning::AsItIs));
        }
        assert_eq!(cleaned_copy(&dir.path().join("gone")), None);
    }

    #[test]
    fn only_known_formats_cleaned() {
        assert!(cleans("image/apng"), "GIO names an animated PNG so");
        assert!(!cleans("video/mp4"));
        let gif = b"GIF89a.....".to_vec();
        assert_eq!(for_upload("image/gif", gif.clone()), Some(gif));
        let raw = b"\0\0\0\x10ftypcrx \0\0\0\0GPS".to_vec();
        assert_eq!(for_upload("image/x-canon-cr3", raw), None);
    }

    #[test]
    fn clean_ignores_damaged_files() {
        assert_eq!(clean(b"GIF89a....."), None);
        assert_eq!(clean(&[0xFF, 0xD8, 0xFF]), None, "a cut JPEG");
        assert_eq!(clean(b""), None);
    }
}
