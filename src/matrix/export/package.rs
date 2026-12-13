//! Writes a web page's files to a folder, into the page or into a ZIP. Calls block, so run them
//! off the async threads ([`super::run`]). Every file is mode 0600, as it is decrypted.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use super::failure::Failure;
use super::naming;
use super::sweep::{LiveFolder, MARK};

const UNKNOWN_TYPE: &str = "application/octet-stream";

#[derive(Debug)]
pub(super) enum Sink {
    /// A folder beside the page. `written` lists each file in it, for a discard.
    Folder {
        dir: PathBuf,
        name: String,
        written: Vec<PathBuf>,
        /// Stops another export's sweep from touching `dir`.
        live: LiveFolder,
    },
    Embed,
    Zip {
        writer: Box<ZipWriter<std::fs::File>>,
        folder: String,
    },
}

impl Sink {
    /// An existing folder is never reused. An earlier export stays whole.
    pub(super) fn folder(parent: &Path, stem: &str) -> Result<Self, Failure> {
        super::sweep::sweep(parent, std::time::SystemTime::now());
        let name = naming::free_folder(stem, |name| {
            parent.join(name).exists() || parent.join(partial_name(name)).exists()
        });
        // A hidden name until the end. A quit or crash leaves no folder of decrypted
        // files that looks finished.
        let dir = parent.join(partial_name(&name));
        crate::support::paths::private_dir_builder().create(&dir)?;
        if let Err(error) = crate::support::paths::write_private(&dir.join(MARK), b"") {
            remove_dir(&dir);
            return Err(error.into());
        }
        Ok(Self::Folder {
            live: LiveFolder::hold(&dir),
            dir,
            name,
            written: Vec::new(),
        })
    }

    pub(super) fn zip(staging: &Path, stem: &str) -> Result<Self, Failure> {
        let file = crate::support::paths::create_private(staging)?;
        Ok(Self::Zip {
            writer: Box::new(ZipWriter::new(file)),
            folder: naming::free_folder(stem, |_| false),
        })
    }

    pub(super) fn put(
        &mut self,
        name: &str,
        kind: &str,
        mime: Option<&str>,
        bytes: &[u8],
    ) -> Result<String, Failure> {
        match self {
            Self::Folder {
                dir,
                name: folder,
                written,
                ..
            } => {
                let path = dir.join(name);
                crate::support::paths::write_private(&path, bytes)?;
                written.push(path);
                Ok(naming::href(folder, name))
            }
            Self::Embed => Ok(data_uri(kind, mime, bytes)),
            Self::Zip { writer, folder } => {
                let options = entry_options(CompressionMethod::Stored, bytes.len());
                writer.start_file(format!("{folder}/{name}"), options)?;
                writer.write_all(bytes)?;
                Ok(naming::href(folder, name))
            }
        }
    }

    /// Writes `page` as the page called `stem` and closes the output. Returns the folder
    /// of files, if any. A failure removes what the sink wrote.
    pub(super) fn finish(
        self,
        staging: &Path,
        stem: &str,
        page: &str,
    ) -> Result<Option<PathBuf>, Failure> {
        let written = match self {
            Self::Folder {
                dir,
                name,
                written,
                live,
            } => {
                let done = crate::support::paths::write_private(staging, page.as_bytes());
                match done {
                    Ok(()) if written.is_empty() => {
                        remove_dir(&dir);
                        return Ok(None);
                    }
                    Ok(()) => {
                        remove_mark(&dir);
                        let shown = dir.with_file_name(&name);
                        // A rename onto a folder that appeared in the meantime fails if
                        // that folder holds anything.
                        match std::fs::rename(&dir, &shown) {
                            Ok(()) => return Ok(Some(shown)),
                            Err(error) => {
                                Self::Folder {
                                    dir,
                                    name,
                                    written,
                                    live,
                                }
                                .discard(staging);
                                return Err(error.into());
                            }
                        }
                    }
                    Err(error) => {
                        Self::Folder {
                            dir,
                            name,
                            written,
                            live,
                        }
                        .discard(staging);
                        return Err(error.into());
                    }
                }
            }
            Self::Embed => crate::support::paths::write_private(staging, page.as_bytes())
                .map_err(Failure::from),
            Self::Zip { writer, .. } => close_zip(*writer, stem, page),
        };
        if written.is_err() {
            remove_staging(staging);
        }
        written.map(|()| None)
    }

    /// Only a folder can lose one file and keep the rest, while a ZIP file is one stream.
    pub(super) fn survives_failed_put(&self) -> bool {
        matches!(self, Self::Folder { .. })
    }

    pub(super) fn embeds(&self) -> bool {
        matches!(self, Self::Embed)
    }

    pub(super) fn discard(self, staging: &Path) {
        match self {
            Self::Folder { dir, written, .. } => {
                for path in written {
                    crate::logging::warn_err(
                        "failed to remove export file",
                        crate::support::files::remove_if_present(&path),
                    );
                }
                remove_dir(&dir);
            }
            Self::Zip { writer, .. } => drop(writer),
            Self::Embed => {}
        }
        remove_staging(staging);
    }
}

/// Byte cap on files in one page. Each file grows by a third in the page, which is in memory while
/// it's written.
pub(super) const EMBED_BUDGET: u64 = 100_000_000;

#[derive(Debug)]
pub(super) struct EmbedBudget {
    used: u64,
    limit: u64,
}

impl EmbedBudget {
    pub(super) fn new(limit: u64) -> Self {
        Self { used: 0, limit }
    }

    /// A file that doesn't fit stays a link, and a smaller file after it can still fit.
    pub(super) fn take(&mut self, size: u64) -> bool {
        match self.used.checked_add(size) {
            Some(total) if total <= self.limit => {
                self.used = total;
                true
            }
            _ => false,
        }
    }
}

pub(super) fn partial_name(name: &str) -> String {
    format!(".{name}.partial")
}

fn remove_mark(dir: &Path) {
    crate::logging::warn_err(
        "failed to remove export folder mark",
        crate::support::files::remove_if_present(&dir.join(MARK)),
    );
}

/// Removes an export's folder only if it's empty. A file the user put in it keeps the folder.
pub(super) fn remove_dir(dir: &Path) {
    remove_mark(dir);
    if let Err(error) = std::fs::remove_dir(dir) {
        if error.kind() != std::io::ErrorKind::NotFound {
            tracing::debug!(%error, "export folder not removed");
        }
    }
}

pub(super) fn remove_staging(staging: &Path) {
    crate::logging::warn_err(
        "failed to remove export staging file",
        crate::support::files::remove_if_present(staging),
    );
}

fn close_zip(mut writer: ZipWriter<std::fs::File>, stem: &str, page: &str) -> Result<(), Failure> {
    let options = entry_options(CompressionMethod::Deflated, page.len());
    writer.start_file(format!("{}.html", naming::safe_name(stem)), options)?;
    writer.write_all(page.as_bytes())?;
    writer.finish()?.sync_all()?;
    Ok(())
}

fn entry_options(method: CompressionMethod, len: usize) -> SimpleFileOptions {
    SimpleFileOptions::default()
        .compression_method(method)
        .unix_permissions(0o600)
        .large_file(u64::try_from(len).unwrap_or(u64::MAX) >= u64::from(u32::MAX))
}

// The event's MIME type counts only if it matches the family of `kind` and has no character that
// can change the URI.
fn data_uri(kind: &str, mime: Option<&str>, bytes: &[u8]) -> String {
    let family = match kind {
        "images" => "image/",
        "video" => "video/",
        "audio" => "audio/",
        _ => "",
    };
    let mime = mime
        .filter(|mime| !family.is_empty() && mime.starts_with(family))
        .filter(|mime| {
            mime.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/+-.".contains(&b))
        })
        .unwrap_or(UNKNOWN_TYPE);
    format!("data:{mime};base64,{}", glib::base64_encode(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> tempfile::TempDir {
        tempfile::tempdir().expect("a temporary folder")
    }

    #[test]
    fn data_uri_defaults_to_octet_stream() {
        assert_eq!(
            data_uri("images", Some("image/png"), b"ab"),
            "data:image/png;base64,YWI="
        );
        assert!(data_uri("images", Some("text/html"), b"")
            .starts_with("data:application/octet-stream;"));
        assert!(data_uri("images", Some("image/png;x=\"y\""), b"")
            .starts_with("data:application/octet-stream;"));
        assert!(data_uri("docs", Some("application/pdf"), b"")
            .starts_with("data:application/octet-stream;"));
        assert!(data_uri("video", None, b"").starts_with("data:application/octet-stream;"));
        assert!(data_uri("video", Some("video/mp4"), b"").starts_with("data:video/mp4;"));
    }

    #[test]
    fn folder_export_numbers_earlier_folder() {
        let dir = temp_dir();
        std::fs::create_dir(dir.path().join("Apple files")).expect("an earlier folder");
        let staging = dir.path().join(".Apple.partial");
        let mut sink = Sink::folder(dir.path(), "Apple").expect("a folder");
        let href = sink.put("a b.png", "images", None, b"png").expect("a file");
        assert_eq!(href, "Apple%20files%20%282%29/a%20b.png");
        let folder = sink
            .finish(&staging, "Apple", "<html>")
            .expect("the page")
            .expect("a folder");
        assert_eq!(folder, dir.path().join("Apple files (2)"));
        assert_eq!(std::fs::read(folder.join("a b.png")).unwrap(), b"png");
        assert_eq!(std::fs::read_to_string(&staging).unwrap(), "<html>");
    }

    #[test]
    fn folder_survives_failed_write() {
        let dir = temp_dir();
        let staging = dir.path().join(".Apple.partial");
        let mut sink = Sink::folder(dir.path(), "Apple").expect("a folder");
        std::fs::create_dir(dir.path().join(".Apple files.partial/bad.png")).unwrap();
        assert!(sink.put("bad.png", "images", None, b"x").is_err());
        assert!(sink.survives_failed_put());
        sink.put("good.png", "images", None, b"ok").expect("a file");
        let folder = sink
            .finish(&staging, "Apple", "<p>")
            .unwrap()
            .expect("a folder");
        assert_eq!(std::fs::read(folder.join("good.png")).unwrap(), b"ok");
    }

    #[test]
    fn folder_without_file_skips_creation() {
        let dir = temp_dir();
        let staging = dir.path().join(".Apple.partial");
        let sink = Sink::folder(dir.path(), "Apple").expect("a folder");
        assert_eq!(sink.finish(&staging, "Apple", "<html>").unwrap(), None);
        assert!(!dir.path().join("Apple files").exists());
        assert_eq!(std::fs::read_to_string(&staging).unwrap(), "<html>");
    }

    #[test]
    fn page_embeds_files_within_budget() {
        let mut budget = EmbedBudget::new(10);
        assert!(budget.take(6));
        assert!(!budget.take(5), "link past budget");
        assert!(budget.take(4), "smaller file fits");
        assert!(!budget.take(1));
        assert!(EmbedBudget::new(u64::MAX).take(u64::MAX));
        let mut full = EmbedBudget::new(u64::MAX);
        assert!(full.take(u64::MAX));
        assert!(!full.take(1), "no overflow");
        assert!(Sink::Embed.embeds());
        assert!(!Sink::Embed.survives_failed_put());
    }

    #[test]
    fn discard_removes_only_export_files() {
        let dir = temp_dir();
        let staging = dir.path().join(".Apple.partial");
        std::fs::write(&staging, b"part").unwrap();
        let mut sink = Sink::folder(dir.path(), "Apple").expect("a folder");
        sink.put("one.png", "images", None, b"1").expect("a file");
        let folder = dir.path().join(".Apple files.partial");
        std::fs::write(folder.join("mine.txt"), b"kept").unwrap();
        sink.discard(&staging);
        assert!(!staging.exists());
        assert!(!folder.join("one.png").exists());
        assert!(folder.join("mine.txt").exists());

        let empty = temp_dir();
        let mut sink = Sink::folder(empty.path(), "B").expect("a folder");
        sink.put("x", "docs", None, b"x").expect("a file");
        sink.discard(&empty.path().join("none"));
        assert!(!empty.path().join("B files").exists());
        assert!(!empty.path().join(".B files.partial").exists());
    }

    #[test]
    fn folder_is_hidden_until_end() {
        let dir = temp_dir();
        let staging = dir.path().join(".Apple.partial");
        let mut sink = Sink::folder(dir.path(), "Apple").expect("a folder");
        sink.put("a.png", "images", None, b"a").expect("a file");
        assert!(!dir.path().join("Apple files").exists());
        assert!(dir.path().join(".Apple files.partial/a.png").exists());
        let folder = sink.finish(&staging, "Apple", "<p>").unwrap();
        assert_eq!(folder, Some(dir.path().join("Apple files")));
        assert!(!dir.path().join(".Apple files.partial").exists());
    }

    #[test]
    fn left_hidden_folder_not_used() {
        let dir = temp_dir();
        std::fs::create_dir(dir.path().join(".Apple files.partial")).unwrap();
        let staging = dir.path().join(".Apple.partial");
        let mut sink = Sink::folder(dir.path(), "Apple").expect("a folder");
        sink.put("a.png", "images", None, b"a").expect("a file");
        let folder = sink.finish(&staging, "Apple", "<p>").unwrap();
        assert_eq!(folder, Some(dir.path().join("Apple files (2)")));
    }

    fn age(path: &Path, days: u64) {
        let then = std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86_400);
        std::fs::File::open(path)
            .and_then(|file| file.set_modified(then))
            .expect("a time of change");
    }

    // A recent hidden folder stays. Another export can own it.
    #[test]
    fn new_export_sweeps_old_folder() {
        let dir = temp_dir();
        let old = dir.path().join(".Old files.partial");
        std::fs::create_dir(&old).unwrap();
        std::fs::write(old.join("cat.png"), b"decrypted").unwrap();
        std::fs::write(old.join(MARK), b"").unwrap();
        age(&old.join("cat.png"), 3);
        age(&old.join(MARK), 3);
        age(&old, 3);
        let recent = dir.path().join(".Recent files.partial");
        std::fs::create_dir(&recent).unwrap();
        std::fs::write(recent.join("dog.png"), b"decrypted").unwrap();
        age(&recent, 3);
        let staging = dir.path().join(".Page.html.abc.partial");
        std::fs::write(&staging, b"<p>").unwrap();
        age(&staging, 3);
        let shown = dir.path().join("Shown.partial");
        std::fs::create_dir(&shown).unwrap();
        age(&shown, 3);
        let nested = dir.path().join(".Nested files.partial");
        std::fs::create_dir_all(nested.join("mine")).unwrap();
        std::fs::write(nested.join("a.png"), b"decrypted").unwrap();
        std::fs::write(nested.join(MARK), b"").unwrap();
        age(&nested.join("a.png"), 3);
        age(&nested.join(MARK), 3);
        age(&nested.join("mine"), 3);
        age(&nested, 3);

        let sink = Sink::folder(dir.path(), "Apple").expect("a folder");

        assert!(!old.exists(), "the old folder stayed");
        assert!(recent.join("dog.png").exists(), "recent file, maybe live");
        assert!(staging.exists());
        assert!(shown.exists());
        assert!(!nested.join("a.png").exists(), "the decrypted file stayed");
        assert!(nested.join("mine").exists());
        drop(sink);
    }

    #[test]
    fn sweep_spares_live_folder() {
        let dir = temp_dir();
        let mut live = Sink::folder(dir.path(), "Live").expect("a folder");
        live.put("a.png", "images", None, b"a").expect("a file");
        let folder = dir.path().join(".Live files.partial");
        age(&folder.join("a.png"), 3);
        age(&folder, 3);

        let other = Sink::folder(dir.path(), "Other").expect("a folder");

        assert!(folder.join("a.png").exists(), "the live folder went");
        live.discard(&dir.path().join("none"));
        other.discard(&dir.path().join("none"));
    }

    #[test]
    fn zip_holds_page_and_folder() {
        let dir = temp_dir();
        let staging = dir.path().join("out.zip");
        let mut sink = Sink::zip(&staging, "Apple").expect("a zip");
        let href = sink
            .put("cat.png", "images", Some("image/png"), b"png")
            .unwrap();
        assert_eq!(href, "Apple%20files/cat.png");
        assert_eq!(sink.finish(&staging, "Apple", "<html>").unwrap(), None);
        let mut archive =
            zip::ZipArchive::new(std::fs::File::open(&staging).unwrap()).expect("a zip");
        let names: Vec<String> = archive
            .file_names()
            .map(|name| name.expect("a name").into_owned())
            .collect();
        assert!(
            names.contains(&"Apple files/cat.png".to_owned()),
            "{names:?}"
        );
        assert!(names.contains(&"Apple.html".to_owned()), "{names:?}");
        let mut page = String::new();
        std::io::Read::read_to_string(&mut archive.by_name("Apple.html").unwrap(), &mut page)
            .unwrap();
        assert_eq!(page, "<html>");
    }

    #[test]
    fn page_without_folder_embeds_files() {
        let dir = temp_dir();
        let staging = dir.path().join("page.html");
        let mut sink = Sink::Embed;
        let href = sink
            .put("a.png", "images", Some("image/png"), b"ab")
            .unwrap();
        assert_eq!(href, "data:image/png;base64,YWI=");
        assert_eq!(sink.finish(&staging, "page", "<p>").unwrap(), None);
        assert_eq!(std::fs::read_to_string(&staging).unwrap(), "<p>");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
