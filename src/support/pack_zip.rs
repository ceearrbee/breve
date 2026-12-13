//! ZIP files of images, for sticker pack import and export.
//! Reads are bounded: a ZIP can unpack far larger than it is.

use std::io::{Read, Write};

pub(crate) const MOST_FILES: usize = 200;
pub(crate) const MOST_BYTES: u64 = 10 * 1024 * 1024;
/// Maximum image bytes one import holds in memory.
pub(crate) const MOST_TOTAL: u64 = 100 * 1024 * 1024;
// Longest image name in characters. It becomes the sticker text.
const NAME_MAX: usize = 64;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub name: String,
    pub mime: &'static str,
    pub data: Vec<u8>,
}

/// MIME type from the extension of `name`; `None` for a file a pack can't hold.
pub(crate) fn image_mime(name: &str) -> Option<&'static str> {
    let extension = name.rsplit_once('.')?.1.to_ascii_lowercase();
    match extension.as_str() {
        "png" => Some("image/png"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        _ => None,
    }
}

/// Images of the ZIP `bytes` in file order, up to [`MOST_FILES`] and [`MOST_TOTAL`] bytes.
/// Non-images, folders and images over [`MOST_BYTES`] are skipped.
pub(crate) fn read_images(bytes: &[u8]) -> Result<Vec<Entry>, String> {
    let mut archive =
        zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|error| error.to_string())?;
    let mut out = Vec::new();
    let mut total: u64 = 0;
    for index in 0..archive.len() {
        if out.len() >= MOST_FILES || total >= MOST_TOTAL {
            break;
        }
        let Ok(file) = archive.by_index(index) else {
            continue;
        };
        if file.is_dir() || file.size() > MOST_BYTES {
            continue;
        }
        let Ok(full) = file.name() else {
            continue;
        };
        let base = full.rsplit('/').next().unwrap_or_default();
        // The type comes from the whole name, and only the stem is cut.
        let Some(mime) = image_mime(base) else {
            continue;
        };
        let (stem, extension) = base.rsplit_once('.').unwrap_or((base, ""));
        let name = format!(
            "{}.{extension}",
            crate::support::chars::visible(crate::support::chars::prefix(stem, NAME_MAX))
        );
        let mut data = Vec::new();
        // The size in the header can lie, so the read stops past the bound.
        if file.take(MOST_BYTES + 1).read_to_end(&mut data).is_err()
            || data.len() as u64 > MOST_BYTES
            || total + data.len() as u64 > MOST_TOTAL
        {
            continue;
        }
        total += data.len() as u64;
        out.push(Entry { name, mime, data });
    }
    Ok(out)
}

pub(crate) fn write_images(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, data) in files {
        writer
            .start_file(name.as_str(), options)
            .map_err(|error| error.to_string())?;
        writer.write_all(data).map_err(|error| error.to_string())?;
    }
    writer
        .finish()
        .map(std::io::Cursor::into_inner)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pictures_leave_zip() {
        let bytes = write_images(&[
            ("cats/a.png".to_owned(), vec![1, 2]),
            ("notes.txt".to_owned(), vec![3]),
            ("b.WEBP".to_owned(), vec![4]),
        ])
        .expect("a zip");
        let entries = read_images(&bytes).expect("it reads");
        let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names, ["a.png", "b.WEBP"]);
        assert_eq!(entries[1].mime, "image/webp");
    }

    #[test]
    fn long_name_trims_stem_only() {
        let long = format!("{}.png", "x".repeat(100));
        let bytes = write_images(&[(long, vec![1])]).expect("a zip");
        let entries = read_images(&bytes).expect("it reads");
        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries[0].name.rsplit_once('.').map(|(_, ext)| ext),
            Some("png")
        );
        assert_eq!(entries[0].name.chars().count(), 64 + 4);
    }

    #[test]
    fn non_zip_file_is_error() {
        assert!(read_images(b"not a zip").is_err());
    }

    #[test]
    fn picture_known_by_extension() {
        assert_eq!(image_mime("x.JPG"), Some("image/jpeg"));
        assert_eq!(image_mime("x.svg"), None);
        assert_eq!(image_mime("x"), None);
    }
}
