//! Reads an image's size from its header and holds the pixel limits of a decode. Nothing
//! here decodes pixels.

pub(crate) mod gif;
mod header;

/// Maximum pixels an image may declare. Only the JPEG loader scales while decoding. The
/// others decode at full size, which lets a small file with a huge declared size take gigabytes.
pub(crate) const MAX_PIXELS: i64 = 64_000_000;

pub(crate) fn too_many_pixels(width: i32, height: i32) -> bool {
    i64::from(width) * i64::from(height) > MAX_PIXELS
}

/// [`header::declared_size`] in pixbuf-loader units. An edge past `i32::MAX`
/// becomes `i32::MAX`, which [`too_many_pixels`] refuses.
pub(crate) fn known_size(bytes: &[u8]) -> Option<(i32, i32)> {
    let (width, height) = header::declared_size(bytes)?;
    let edge = |edge: u32| i32::try_from(edge).unwrap_or(i32::MAX);
    Some((edge(width), edge(height)))
}

/// Width and height of encoded image bytes, without decoding. PNG, JPEG, GIF and
/// WebP are read here, and another format in glycin's loader (sandboxed on Linux), which reads
/// only the header. Blocks on that loader, so call it from a blocking thread.
pub(crate) fn header_size(bytes: &[u8]) -> Option<(i32, i32)> {
    known_size(bytes).or_else(|| {
        let bytes = bytes.to_vec();
        crate::support::runtime::block_on_loader(sandboxed_size(bytes))
    })
}

/// [`header_size`] for async code.
pub(crate) async fn declared_size(bytes: &[u8]) -> Option<(i32, i32)> {
    if let Some(size) = known_size(bytes) {
        return Some(size);
    }
    crate::support::runtime::spawn_loader(sandboxed_size(bytes.to_vec())).await
}

/// The `AppImage` keeps glycin's loader configuration out of `XDG_DATA_DIRS` and names it in
/// `BREVE_GLY_CONFS`. The glycin crate reads only `GLYCIN_DATA_DIR`. Call before any thread starts.
pub(crate) fn apply_appimage_loader_dir() {
    if let Some(dir) = std::env::var_os("BREVE_GLY_CONFS") {
        std::env::set_var("GLYCIN_DATA_DIR", dir);
    }
}

// Timeout for a hung glycin loader.
const LOADER_LIMIT: std::time::Duration = std::time::Duration::from_secs(10);

async fn sandboxed_size(bytes: Vec<u8>) -> Option<(i32, i32)> {
    let mut loader = glycin::Loader::new_vec(bytes);
    // Use glycin's own loop: the GTK loop may be the one waiting on this call.
    loader.main_context_selector(glycin::MainContextSelector::Managed);
    let Ok(Ok(image)) = tokio::time::timeout(LOADER_LIMIT, loader.load()).await else {
        return None;
    };
    let details = image.details();
    let edge = |edge: u32| i32::try_from(edge).unwrap_or(i32::MAX);
    Some((edge(details.width()), edge(details.height())))
}

// Bytes read for a size. GIF frames sit anywhere in the file, so an image up to this
// size is read whole.
const READ_LIMIT: u64 = 64 * 1024 * 1024;

/// [`header_size`] of the image at `path`. Blocks, so call it from a blocking thread.
pub(crate) fn file_size(path: &std::path::Path) -> std::io::Result<Option<(i32, i32)>> {
    Ok(header_size(&read_head(path)?))
}

// The whole of `path`, for a GIF's frame count, which needs every block. A file over
// `4 * READ_LIMIT` is `FileTooLarge`, as a cut GIF would count too few frames. Blocks.
pub(crate) fn read_all(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
    read_whole(path, 4 * READ_LIMIT)
}

// The read stops past `limit`, so a file that grows or a pipe can't run on.
fn read_whole(path: &std::path::Path, limit: u64) -> std::io::Result<Vec<u8>> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
        return Err(std::io::ErrorKind::FileTooLarge.into());
    }
    Ok(bytes)
}

/// The first [`READ_LIMIT`] bytes of `path`. Blocks.
pub(crate) fn read_head(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read as _;
    let mut head = Vec::new();
    std::fs::File::open(path)?
        .take(READ_LIMIT)
        .read_to_end(&mut head)?;
    Ok(head)
}

#[cfg(test)]
pub(crate) fn decodable_size(bytes: &[u8]) -> bool {
    header_size(bytes).is_some_and(|(width, height)| !too_many_pixels(width, height))
}

/// Whether `bytes` has a readable header that names at most [`MAX_PIXELS`].
pub(crate) async fn decodable_size_async(bytes: &[u8]) -> bool {
    declared_size(bytes)
        .await
        .is_some_and(|(width, height)| !too_many_pixels(width, height))
}

// Largest canvas of an animation. Each frame is kept at full size plus a texture for the frame on
// screen, which makes the cap lower than for a still. A frame this size takes at least 240 ms
// (`animated_paintable::min_frame_delay`), so a larger canvas is no use as an animation.
const MAX_ANIMATED_PIXELS: i64 = 1_500_000;

pub(crate) fn animatable_size(bytes: &[u8]) -> bool {
    header_size(bytes)
        .is_some_and(|(width, height)| i64::from(width) * i64::from(height) <= MAX_ANIMATED_PIXELS)
}

/// [`declared_size`] in unsigned pixels.
pub(crate) async fn image_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let (width, height) = declared_size(bytes).await?;
    Some((u32::try_from(width).ok()?, u32::try_from(height).ok()?))
}

#[cfg(test)]
mod tests {
    #[test]
    fn read_whole_refuses_past_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("picture");
        std::fs::write(&path, [0_u8; 9]).unwrap();
        assert_eq!(super::read_whole(&path, 9).unwrap().len(), 9);
        let error = super::read_whole(&path, 8).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::FileTooLarge);
    }

    #[test]
    fn appimage_loader_dir_reaches_glycin() {
        std::env::remove_var("GLYCIN_DATA_DIR");
        super::apply_appimage_loader_dir();
        assert!(std::env::var_os("GLYCIN_DATA_DIR").is_none());
        std::env::set_var("BREVE_GLY_CONFS", "/app/libexec/glycin");
        super::apply_appimage_loader_dir();
        assert_eq!(
            std::env::var_os("GLYCIN_DATA_DIR").as_deref(),
            Some(std::ffi::OsStr::new("/app/libexec/glycin"))
        );
    }

    fn tiff(width: i32, height: i32) -> Vec<u8> {
        let pixbuf = gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, width, height)
            .expect("a pixbuf");
        pixbuf.save_to_bufferv("tiff", &[]).expect("a TIFF")
    }

    // The glycin loaders are a package of the system or the runtime.
    fn loaders() -> bool {
        let found = std::path::Path::new("/usr/share/glycin-loaders").exists();
        if !found {
            eprintln!("skipped: no glycin loaders");
        }
        found
    }

    #[test]
    fn glycin_size_on_decode_worker() {
        if !loaders() {
            return;
        }
        let bytes = tiff(30, 20);
        assert_eq!(super::known_size(&bytes), None, "not a parsed format");
        let size = crate::support::runtime::block_on_worker(crate::support::runtime::spawn_decode(
            move || super::header_size(&bytes),
        ));
        assert_eq!(size, Ok(Some((30, 20))));
    }

    // glycin needs blocking threads of its own. A full blocking pool of size
    // checks would leave it none, and every check would time out.
    #[test]
    fn header_size_survives_full_pool() {
        if !loaders() {
            return;
        }
        let sizes = crate::support::runtime::block_on_worker(async {
            let checks = (0..12).map(|_| {
                let bytes = tiff(5, 4);
                crate::support::runtime::spawn_blocking_tokio(move || super::header_size(&bytes))
            });
            futures_util::future::join_all(checks).await
        });
        assert!(
            sizes.iter().all(|size| *size == Ok(Some((5, 4)))),
            "{sizes:?}"
        );
    }

    #[test]
    fn async_reads_other_format() {
        if !loaders() {
            return;
        }
        let size = crate::support::runtime::block_on_worker(async {
            super::declared_size(&tiff(7, 9)).await
        });
        assert_eq!(size, Some((7, 9)));
        let none = crate::support::runtime::block_on_worker(super::declared_size(b"MZ no picture"));
        assert_eq!(none, None);
    }
}
