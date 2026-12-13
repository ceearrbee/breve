//! Crops a rectangle out of a still image, rotated first to its EXIF orientation. JPEG stays JPEG,
//! other formats become PNG, and the new file has no EXIF data.

use std::path::{Path, PathBuf};

use gtk::gdk_pixbuf::Pixbuf;

use crate::domain::crop::CropRect;

const FOLDER: &str = "crops";

const KEEP_FOR: std::time::Duration = std::time::Duration::from_hours(24);

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum CropError {
    Unreadable,
    TooLarge,
    OutOfBounds,
    NotWritten,
}

/// Refuses an image whose header declares more than `MAX_PIXELS`, before any decode.
/// The loaders allocate the full size first.
pub(crate) fn check_size(path: &Path) -> Result<(), CropError> {
    let Ok(Some((width, height))) = super::image_size::file_size(path) else {
        return Err(CropError::Unreadable);
    };
    if super::image_size::too_many_pixels(width, height) {
        return Err(CropError::TooLarge);
    }
    Ok(())
}

pub(crate) fn load_oriented(path: &Path) -> Result<Pixbuf, CropError> {
    check_size(path)?;
    decode_oriented(path)
}

/// [`load_oriented`] for a caller that ran [`check_size`] itself.
pub(crate) fn decode_oriented(path: &Path) -> Result<Pixbuf, CropError> {
    let pixbuf = Pixbuf::from_file(path).map_err(|_| CropError::Unreadable)?;
    Ok(pixbuf.apply_embedded_orientation().unwrap_or(pixbuf))
}

fn is_jpeg(mime: &str) -> bool {
    matches!(mime, "image/jpeg" | "image/jpg" | "image/pjpeg")
}

/// Returns the bytes of `rect` and their MIME type.
pub(crate) fn crop_pixbuf(
    pixbuf: &Pixbuf,
    rect: CropRect,
    source_mime: &str,
) -> Result<(Vec<u8>, &'static str), CropError> {
    let (width, height) = (pixbuf.width(), pixbuf.height());
    let inside = |start: u32, length: u32, limit: i32| {
        u64::from(start) + u64::from(length) <= u64::try_from(limit).unwrap_or(0) && length > 0
    };
    if !inside(rect.x, rect.w, width) || !inside(rect.y, rect.h, height) {
        return Err(CropError::OutOfBounds);
    }
    let to_i32 = |value: u32| i32::try_from(value).map_err(|_| CropError::OutOfBounds);
    let part = pixbuf.new_subpixbuf(
        to_i32(rect.x)?,
        to_i32(rect.y)?,
        to_i32(rect.w)?,
        to_i32(rect.h)?,
    );
    let (kind, mime, options): (&str, &'static str, &[(&str, &str)]) = if is_jpeg(source_mime) {
        ("jpeg", "image/jpeg", &[("quality", "92")])
    } else {
        ("png", "image/png", &[])
    };
    let bytes = part
        .save_to_bufferv(kind, options)
        .map_err(|_| CropError::NotWritten)?;
    Ok((bytes, mime))
}

const MAX_STEM_BYTES: usize = 200;

/// `name` with the extension of `mime` (`cat.webp` becomes `cat.png`). The rest stays.
/// A sticker takes its name from it and the user sees it.
pub(crate) fn cropped_name(name: &str, mime: &str) -> String {
    let stem = Path::new(name)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .unwrap_or("picture");
    // A stem near the 255-byte limit of a file name has no room for the extension.
    let stem = super::chars::byte_prefix(stem, MAX_STEM_BYTES);
    let extension = if mime == "image/jpeg" { "jpg" } else { "png" };
    format!("{stem}.{extension}")
}

/// Crops the image at `path` to `rect`, writes a private file, and returns its path and
/// MIME type.
pub(crate) fn crop_file(
    path: &Path,
    mime: &str,
    name: &str,
    rect: CropRect,
) -> Result<(PathBuf, &'static str), CropError> {
    let pixbuf = load_oriented(path)?;
    let (bytes, out_mime) = crop_pixbuf(&pixbuf, rect, mime)?;
    let folder = super::paths::private_cache_dir(FOLDER).ok_or(CropError::NotWritten)?;
    sweep(&folder);
    let unique = folder.join(format!("{:016x}", rand::random::<u64>()));
    super::paths::create_private_dir(&unique).map_err(|_| CropError::NotWritten)?;
    let out = unique.join(cropped_name(name, out_mime));
    super::paths::write_private(&out, &bytes).map_err(|_| CropError::NotWritten)?;
    Ok((out, out_mime))
}

/// Deletes a crop and its folder, for a crop finished after its dialog closed.
pub(crate) fn discard(path: &Path) {
    if let Some(folder) = path.parent() {
        crate::logging::warn_err(
            "failed to remove dropped crop",
            std::fs::remove_dir_all(folder),
        );
    }
}

// Deletes crops older than [`KEEP_FOR`]. A send reads its file within that time. A failure
// only leaves the old file.
fn sweep(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age > KEEP_FOR);
        if old {
            crate::logging::warn_err(
                "failed to remove old crop",
                std::fs::remove_dir_all(entry.path()),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: i32, height: i32) -> Pixbuf {
        let pixbuf = Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, width, height)
            .expect("a pixbuf");
        pixbuf.fill(0x3366_99ff);
        pixbuf
    }

    fn rect(x: u32, y: u32, w: u32, h: u32) -> CropRect {
        CropRect { x, y, w, h }
    }

    fn decoded(bytes: &[u8]) -> Pixbuf {
        let stream = gtk::gio::MemoryInputStream::from_bytes(&glib::Bytes::from(bytes));
        Pixbuf::from_stream(&stream, gtk::gio::Cancellable::NONE).expect("a picture")
    }

    #[test]
    fn webp_source_crops_to_png() {
        let (bytes, mime) =
            crop_pixbuf(&picture(80, 60), rect(10, 5, 30, 20), "image/webp").expect("a crop");
        assert_eq!(mime, "image/png");
        let out = decoded(&bytes);
        assert_eq!((out.width(), out.height()), (30, 20));
    }

    #[test]
    fn jpeg_source_crops_to_jpeg() {
        let (bytes, mime) =
            crop_pixbuf(&picture(80, 60), rect(0, 0, 40, 40), "image/jpeg").expect("a crop");
        assert_eq!(mime, "image/jpeg");
        assert_eq!(&bytes[..2], &[0xff, 0xd8], "a JPEG starts with SOI");
    }

    #[test]
    fn rect_outside_picture_is_refused() {
        let pixbuf = picture(80, 60);
        for bad in [
            rect(60, 0, 30, 10),
            rect(0, 50, 10, 11),
            rect(0, 0, 0, 10),
            rect(u32::MAX, 0, 1, 1),
        ] {
            assert_eq!(
                crop_pixbuf(&pixbuf, bad, "image/png").map(|_| ()),
                Err(CropError::OutOfBounds),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn non_image_file_is_unreadable() {
        let dir = tempfile::tempdir().expect("a folder");
        let path = dir.path().join("note.png");
        std::fs::write(&path, b"not a picture").expect("written");
        assert_eq!(
            crop_file(&path, "image/png", "note.png", rect(0, 0, 1, 1)).map(|_| ()),
            Err(CropError::Unreadable)
        );
        assert_eq!(
            load_oriented(&dir.path().join("absent.png")).map(|_| ()),
            Err(CropError::Unreadable)
        );
    }

    // A small remote file (a forwarded image) can declare a size that takes gigabytes to decode.
    #[test]
    fn oversized_image_refused_before_decoding() {
        let dir = tempfile::tempdir().expect("a folder");
        let path = dir.path().join("bomb.png");
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend_from_slice(&9000_u32.to_be_bytes());
        png.extend_from_slice(&9000_u32.to_be_bytes());
        png.extend_from_slice(&[8, 2, 0, 0, 0]);
        std::fs::write(&path, &png).expect("written");
        assert_eq!(check_size(&path), Err(CropError::TooLarge));
        assert_eq!(load_oriented(&path).map(|_| ()), Err(CropError::TooLarge));
        assert_eq!(
            crop_file(&path, "image/png", "bomb.png", rect(0, 0, 1, 1)).map(|_| ()),
            Err(CropError::TooLarge)
        );
    }

    #[test]
    fn picture_within_limit_passes() {
        let dir = tempfile::tempdir().expect("a folder");
        let path = dir.path().join("small.png");
        picture(80, 60).savev(&path, "png", &[]).expect("saved");
        assert_eq!(check_size(&path), Ok(()));
        assert_eq!(
            check_size(&dir.path().join("absent.png")),
            Err(CropError::Unreadable)
        );
    }

    #[test]
    fn crop_private_with_format_extension() {
        use std::os::unix::fs::PermissionsExt as _;
        let _dirs = crate::test_support::isolate_user_dirs();
        let dir = tempfile::tempdir().expect("a folder");
        let path = dir.path().join("shot.webp");
        picture(50, 50).savev(&path, "png", &[]).expect("saved");
        let (out, mime) =
            crop_file(&path, "image/webp", "shot.webp", rect(5, 5, 20, 10)).expect("a crop");
        assert_eq!(mime, "image/png");
        assert!(out.ends_with("shot.png"), "{out:?}");
        let meta = std::fs::metadata(&out).expect("written");
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        let back = Pixbuf::from_file(&out).expect("a picture");
        assert_eq!((back.width(), back.height()), (20, 10));
        // Two crops of one file don't overwrite each other.
        let (again, _) =
            crop_file(&path, "image/webp", "shot.webp", rect(0, 0, 10, 10)).expect("a crop");
        assert_ne!(out, again);
        assert!(out.exists());
        discard(&again);
        assert!(!again.exists() && again.parent().is_some_and(|folder| !folder.exists()));
    }

    #[test]
    fn name_of_crop() {
        assert_eq!(cropped_name("cat.webp", "image/png"), "cat.png");
        assert_eq!(cropped_name("IMG_1.JPG", "image/jpeg"), "IMG_1.jpg");
        assert_eq!(cropped_name("", "image/png"), "picture.png");
        assert_eq!(cropped_name(".png", "image/png"), ".png.png");
    }

    #[test]
    fn long_name_cut_to_limit() {
        for stem in [
            "a".repeat(300),
            "\u{e9}".repeat(150),
            "\u{1f600}".repeat(80),
        ] {
            let name = cropped_name(&format!("{stem}.webp"), "image/jpeg");
            assert!(name.len() <= 255, "{} bytes", name.len());
            assert_eq!(
                name.rsplit_once('.').map(|(_, extension)| extension),
                Some("jpg")
            );
            assert!(stem.starts_with(name.trim_end_matches(".jpg")));
        }
    }
}
