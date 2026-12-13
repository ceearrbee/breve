//! File chooser helpers, and reading or writing the chosen file. Files are copied, never kept.
//! [`Chosen`] routes by `GFile::is_native`: a chosen file can lack a plain path.

use std::path::{Path, PathBuf};

use gtk::gio;
use gtk::prelude::*;

use crate::support::paths::{STAGING_PREFIX, STAGING_SUFFIX};

/// Maximum bytes read from or written to a chosen file. A read holds all of it in memory.
pub(crate) const CHOSEN_BUDGET: u64 = 512 * 1024 * 1024;

// Maximum bytes of a chosen image. Avatars and room avatars upload whole, and the size
// reader of `image_size` stops at the same 64 MiB.
const IMAGE_BUDGET: u64 = 64 * 1024 * 1024;

const UNNAMED: &str = "attachment";

// Bytes of the chosen name kept in a staging name. The prefix and suffix fit under the
// 255-byte file name limit. The export sweep finds local staging files by [`STAGING_PREFIX`].
const STAGING_NAME_BYTES: usize = 150;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unreadable {
    TooLarge,
    /// GIO didn't read it, or its copy wasn't written.
    Failed,
}

impl Unreadable {
    pub(crate) fn message(self) -> String {
        match self {
            Self::TooLarge => {
                gettextrs::gettext("That file is larger than 512 MB, so Breve can't attach it.")
            }
            Self::Failed => gettextrs::gettext("Breve couldn't read that file"),
        }
    }
}

fn refusal_for_size(size: i64) -> Option<Unreadable> {
    let size = u64::try_from(size).ok().filter(|size| *size > 0)?;
    (size > CHOSEN_BUDGET).then_some(Unreadable::TooLarge)
}

#[derive(Clone, Debug)]
pub(crate) enum Chosen {
    /// Plain file calls reach it, off the main loop.
    Local(PathBuf),
    /// There is no plain path on this device, so only GIO reaches it.
    Handed(gio::File),
}

impl Chosen {
    /// Picks the route from `GFile::is_native`. A path alone doesn't make a file local.
    pub(crate) fn of(file: &gio::File) -> Self {
        match file.path().filter(|_| file.is_native()) {
            Some(path) => Self::Local(path),
            None => Self::Handed(file.clone()),
        }
    }

    pub(crate) fn local_path(&self) -> Option<&Path> {
        match self {
            Self::Local(path) => Some(path),
            Self::Handed(_) => None,
        }
    }

    pub(crate) fn gio_file(&self) -> gio::File {
        match self {
            Self::Local(path) => gio::File::for_path(path),
            Self::Handed(file) => file.clone(),
        }
    }

    pub(crate) fn name(&self) -> String {
        let name = match self {
            Self::Local(path) => path
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_owned),
            Self::Handed(file) => file.basename().and_then(|name| {
                Path::new(&name)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(str::to_owned)
            }),
        };
        name.filter(|name| !name.is_empty())
            .unwrap_or_else(|| UNNAMED.to_owned())
    }

    /// A local path with the content of the chosen file. A handed document is first copied into
    /// the private media cache.
    pub(crate) async fn readable_path(&self) -> Result<PathBuf, Unreadable> {
        match self {
            Self::Local(path) => Ok(path.clone()),
            Self::Handed(file) => {
                let bytes = read_handed(file).await?;
                crate::support::media_files::write_media_temp_async(self.name(), bytes)
                    .await
                    .ok_or(Unreadable::Failed)
            }
        }
    }

    /// Local files are written off the main loop.
    pub(crate) async fn write(&self, bytes: Vec<u8>) -> Result<(), String> {
        match self {
            Self::Local(path) => {
                let path = path.clone();
                crate::support::runtime::spawn_blocking_tokio(move || {
                    write_replacing(&path, &bytes)
                })
                .await
                .map_err(String::from)
                .flatten()
            }
            Self::Handed(file) => file
                .replace_contents_future(bytes, None, false, create_flags(false))
                .await
                .map(|_| ())
                .map_err(|(_, error)| error.message().to_owned()),
        }
    }

    /// Staging file beside a local target, else in the private media cache. [`Self::settle`]
    /// moves it.
    pub(crate) fn staging_path(&self) -> Option<PathBuf> {
        // A name near the file system limit still leaves room for the marks.
        let full = self.name();
        let name = crate::support::chars::byte_prefix(&full, STAGING_NAME_BYTES);
        match self {
            // The staging file sits beside the target, and a failed write leaves the old file.
            Self::Local(path) => Some(path.with_file_name(format!(
                "{STAGING_PREFIX}{name}.{}{STAGING_SUFFIX}",
                staging_mark()
            ))),
            Self::Handed(_) => Some(
                crate::support::paths::private_cache_dir("media")?
                    .join(format!("staged-{}-{name}", staging_mark())),
            ),
        }
    }

    /// Moves the file at `staged` to the chosen destination and removes the staging file. A local
    /// destination is a rename. A handed one is written private: only exports stage.
    pub(crate) async fn settle(&self, staged: &Path) -> Result<(), String> {
        match self {
            Self::Local(target) => {
                let (staged, target) = (staged.to_path_buf(), target.clone());
                crate::support::runtime::spawn_blocking_tokio(move || {
                    put_in_place(&staged, &target)
                })
                .await
                .map_err(String::from)
                .flatten()
            }
            Self::Handed(file) => {
                let copied = stream_into(file, staged).await;
                // The staging file must not stay in the cache, whatever the result.
                crate::logging::warn_err(
                    "failed to remove staging file after copy",
                    remove_if_present(staged),
                );
                copied
            }
        }
    }
}

// Copies `staged` into `file` in chunks, mode 0600. A large export is never in memory whole.
async fn stream_into(file: &gio::File, staged: &Path) -> Result<(), String> {
    let message = |error: glib::Error| error.message().to_owned();
    let input = gio::File::for_path(staged)
        .read_future(glib::Priority::DEFAULT)
        .await
        .map_err(message)?;
    let output = file
        .replace_future(None, false, create_flags(true), glib::Priority::DEFAULT)
        .await
        .map_err(message)?;
    output
        .splice_future(
            &input,
            gio::OutputStreamSpliceFlags::CLOSE_SOURCE | gio::OutputStreamSpliceFlags::CLOSE_TARGET,
            glib::Priority::DEFAULT,
        )
        .await
        .map(|_| ())
        .map_err(message)
}

fn create_flags(private: bool) -> gio::FileCreateFlags {
    if private {
        gio::FileCreateFlags::PRIVATE
    } else {
        gio::FileCreateFlags::NONE
    }
}

// Unique per staging file in this run. Two saves of the same name don't share a file.
fn staging_mark() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{}-{n}", std::process::id())
}

// Replaces `path` through a temporary file in its folder. An interruption or a full disk
// leaves the old file whole. GIO keeps the mode of an existing file.
fn write_replacing(path: &Path, bytes: &[u8]) -> Result<(), String> {
    gio::File::for_path(path)
        .replace_contents(
            bytes,
            None,
            false,
            create_flags(false),
            gio::Cancellable::NONE,
        )
        .map(|_| ())
        .map_err(|error| error.message().to_owned())
}

// Syncs `staged`, then renames it over `target`. A power loss leaves the old file or a whole
// new one. A failure removes the staging file.
fn put_in_place(staged: &Path, target: &Path) -> Result<(), String> {
    let done = std::fs::File::open(staged)
        .and_then(|file| file.sync_all())
        .and_then(|()| std::fs::rename(staged, target));
    done.map_err(|error| {
        crate::logging::warn_err(
            "failed to remove staging file after failed rename",
            remove_if_present(staged),
        );
        error.to_string()
    })
}

// Reads a handed document through GIO within [`CHOSEN_BUDGET`]. A file over budget is
// refused before the read. A document with no size is read anyway. Providers needn't give one.
async fn read_handed(file: &gio::File) -> Result<Vec<u8>, Unreadable> {
    let info = file
        .query_info_future(
            gio::FILE_ATTRIBUTE_STANDARD_SIZE,
            gio::FileQueryInfoFlags::NONE,
            glib::Priority::DEFAULT,
        )
        .await
        .ok();
    if let Some(refusal) = info.and_then(|info| refusal_for_size(info.size())) {
        tracing::warn!("chosen file too large to attach");
        return Err(refusal);
    }
    read_within_budget(file).await
}

// Error kind for the log. GIO's message holds the file path, and bug reports copy logs.
fn failure_kind(error: &glib::Error) -> String {
    error
        .kind::<gio::IOErrorEnum>()
        .map_or_else(|| "unknown".to_owned(), |kind| format!("{kind:?}"))
}

// Reads `file` in chunks up to [`CHOSEN_BUDGET`]. A missing or wrong size from the provider
// doesn't weaken the limit.
async fn read_within_budget(file: &gio::File) -> Result<Vec<u8>, Unreadable> {
    read_within(file, CHOSEN_BUDGET).await
}

/// Reads `file` off the main loop. A file over `budget` bytes is [`Unreadable::TooLarge`].
pub(crate) async fn read_within(file: &gio::File, budget: u64) -> Result<Vec<u8>, Unreadable> {
    let failed = |error: glib::Error| {
        tracing::warn!(kind = %failure_kind(&error), "failed to read chosen file");
        Unreadable::Failed
    };
    let stream = file
        .read_future(glib::Priority::DEFAULT)
        .await
        .map_err(failed)?;
    let mut bytes = Vec::new();
    loop {
        let chunk = stream
            .read_bytes_future(256 * 1024, glib::Priority::DEFAULT)
            .await
            .map_err(failed)?;
        if chunk.is_empty() {
            return Ok(bytes);
        }
        if (bytes.len() + chunk.len()) as u64 > budget {
            tracing::warn!("chosen file too large");
            return Err(Unreadable::TooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }
}

/// Reads the image off the main loop and guesses its MIME type. `None` if GIO can't read it.
pub(crate) async fn read_image(file: &gio::File) -> Option<(Vec<u8>, String)> {
    read_image_within(file, IMAGE_BUDGET).await
}

pub(crate) async fn read_image_within(file: &gio::File, budget: u64) -> Option<(Vec<u8>, String)> {
    let contents = read_within(file, budget).await.ok()?;
    let mime = gio::content_type_guess(file.basename().as_deref(), &contents[..])
        .0
        .to_string();
    Some((contents, mime))
}

fn chosen_of_model(files: &gio::ListModel) -> Vec<Chosen> {
    (0..files.n_items())
        .filter_map(|index| files.item(index))
        .filter_map(|item| item.downcast::<gio::File>().ok())
        .map(|file| Chosen::of(&file))
        .collect()
}

pub(crate) fn chosen_of_files(files: &[gio::File]) -> Vec<Chosen> {
    files.iter().map(Chosen::of).collect()
}

/// Local paths of all chosen files, in order, plus the first reason a file was left out.
pub(crate) async fn readable_paths(chosen: Vec<Chosen>) -> (Vec<PathBuf>, Option<Unreadable>) {
    let mut paths = Vec::with_capacity(chosen.len());
    let mut refusal = None;
    for one in chosen {
        match one.readable_path().await {
            Ok(path) => paths.push(path),
            Err(why) => refusal = refusal.or(Some(why)),
        }
    }
    (paths, refusal)
}

/// File dialog filter by MIME type only.
#[derive(Clone, Debug)]
pub(crate) struct Kinds {
    label: String,
    // A trailing `*` matches a family. Empty offers every file.
    mimes: Vec<String>,
}

impl Kinds {
    pub(crate) fn new(label: &str, mimes: &[&str]) -> Self {
        Self {
            label: label.to_owned(),
            mimes: mimes.iter().map(|mime| (*mime).to_owned()).collect(),
        }
    }

    pub(crate) fn any() -> Self {
        Self {
            label: String::new(),
            mimes: Vec::new(),
        }
    }

    pub(crate) fn images() -> Self {
        Self::new(&gettextrs::gettext("Images"), &["image/*"])
    }

    // `None` when every file is offered.
    fn filter(&self) -> Option<gtk::FileFilter> {
        if self.mimes.is_empty() {
            return None;
        }
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(&self.label));
        for mime in &self.mimes {
            filter.add_mime_type(mime);
        }
        Some(filter)
    }

    fn apply_to(&self, dialog: &gtk::FileDialog) {
        if let Some(filter) = self.filter() {
            let filters = gio::ListStore::new::<gtk::FileFilter>();
            filters.append(&filter);
            dialog.set_filters(Some(&filters));
            dialog.set_default_filter(Some(&filter));
        }
    }
}

/// `done` runs on the main loop with nothing if the user cancels.
pub(crate) fn ask_open(
    parent: Option<&gtk::Window>,
    title: &str,
    kinds: &Kinds,
    multiple: bool,
    done: impl FnOnce(Vec<Chosen>) + 'static,
) {
    let dialog = gtk::FileDialog::new();
    dialog.set_title(title);
    kinds.apply_to(&dialog);
    if multiple {
        dialog.open_multiple(parent, gio::Cancellable::NONE, move |result| {
            let files = result.map(|files| chosen_of_model(files.upcast_ref()));
            done(files.unwrap_or_default());
        });
    } else {
        dialog.open(parent, gio::Cancellable::NONE, move |result| {
            done(result.iter().map(Chosen::of).collect());
        });
    }
}

/// Like [`ask_open`] for one file; `done` runs only after the user chooses.
pub(crate) fn ask_one(
    parent: Option<&gtk::Window>,
    title: &str,
    kinds: &Kinds,
    done: impl FnOnce(Chosen) + 'static,
) {
    ask_open(parent, title, kinds, false, move |chosen| {
        if let Some(one) = chosen.into_iter().next() {
            done(one);
        }
    });
}

/// `name` is the file name offered. `done` runs only after the user chooses a destination.
pub(crate) fn ask_save(
    parent: Option<&gtk::Window>,
    title: &str,
    name: &str,
    done: impl FnOnce(Chosen) + 'static,
) {
    ask_save_as(parent, title, name, &Kinds::any(), done);
}

/// [`ask_save`], with the filter of `kinds` in the dialog.
pub(crate) fn ask_save_as(
    parent: Option<&gtk::Window>,
    title: &str,
    name: &str,
    kinds: &Kinds,
    done: impl FnOnce(Chosen) + 'static,
) {
    ask_save_or_cancel(parent, title, name, kinds, move |chosen| {
        if let Some(chosen) = chosen {
            done(chosen);
        }
    });
}

/// [`ask_save_as`], where `done` also runs, with nothing, if the user cancels.
pub(crate) fn ask_save_or_cancel(
    parent: Option<&gtk::Window>,
    title: &str,
    name: &str,
    kinds: &Kinds,
    done: impl FnOnce(Option<Chosen>) + 'static,
) {
    let dialog = gtk::FileDialog::new();
    dialog.set_title(title);
    dialog.set_initial_name(Some(name));
    kinds.apply_to(&dialog);
    dialog.save(parent, gio::Cancellable::NONE, move |result| {
        done(result.ok().map(|file| Chosen::of(&file)));
    });
}

/// `done` gets nothing if the user cancels. A sandbox grants the folder, which allows creating
/// files in it.
pub(crate) fn ask_folder(
    parent: Option<&gtk::Window>,
    title: &str,
    done: impl FnOnce(Option<gio::File>) + 'static,
) {
    let dialog = gtk::FileDialog::new();
    dialog.set_title(title);
    dialog.select_folder(parent, gio::Cancellable::NONE, move |result| {
        done(result.ok());
    });
}

/// A missing file is not an error.
pub(crate) fn remove_if_present(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// Removes `dir` recursively. A missing folder is not an error.
pub(crate) fn remove_dir_if_present(dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(dir) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn long_name_stages_under_limit() {
        use super::Chosen;
        use std::path::{Path, PathBuf};
        let name = format!("{}.txt", "\u{e9}".repeat(120));
        let chosen = Chosen::Local(Path::new("/tmp/x").join(&name));
        let staged = chosen.staging_path().expect("a staging path");
        let leaf = staged.file_name().expect("a name");
        assert!(leaf.len() <= 255, "{} bytes", leaf.len());
        let short = Chosen::Local(PathBuf::from("/tmp/x/photo.png"))
            .staging_path()
            .expect("a path");
        assert!(short
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(".breve-photo.png.")));
    }

    #[test]
    fn private_write_requests_private_file() {
        assert_eq!(super::create_flags(true), gio::FileCreateFlags::PRIVATE);
        assert_eq!(super::create_flags(false), gio::FileCreateFlags::NONE);
    }

    #[test]
    fn failed_read_log_hides_path() {
        let error = glib::Error::new(
            gio::IOErrorEnum::NotFound,
            "Error opening file “/home/ana/Documents/taxes.pdf”: No such file or directory",
        );
        let kind = super::failure_kind(&error);
        assert_eq!(kind, "NotFound");
        assert!(!kind.contains("ana") && !kind.contains("taxes"));
        let other = glib::Error::new(glib::FileError::Noent, "/home/ana/x");
        assert_eq!(super::failure_kind(&other), "unknown");
    }

    #[test]
    fn same_name_saves_stage_apart() {
        let chosen = super::Chosen::Local(std::path::PathBuf::from("/tmp/x/photo.png"));
        let (first, second) = (chosen.staging_path(), chosen.staging_path());
        assert_ne!(first, second);
        let first = first.expect("a path");
        assert_eq!(first.parent(), Some(std::path::Path::new("/tmp/x")));
        let name = first.file_name().and_then(|n| n.to_str()).expect("a name");
        assert!(name.starts_with(".breve-photo.png.") && name.ends_with(".partial"));
    }

    #[test]
    fn file_reads_through_bounded_read() {
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("a.bin");
        std::fs::write(&path, vec![7u8; 600 * 1024]).expect("a file");
        let file = gio::File::for_path(&path);
        let bytes = glib::MainContext::new()
            .block_on(super::read_within_budget(&file))
            .expect("the bytes");
        assert_eq!(bytes.len(), 600 * 1024);
    }

    #[test]
    fn oversized_image_not_read() {
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("big.png");
        std::fs::write(&path, vec![0_u8; 4096]).expect("a file");
        let file = gio::File::for_path(&path);
        let context = glib::MainContext::new();
        assert!(context
            .block_on(super::read_image_within(&file, 4095))
            .is_none());
        assert!(context
            .block_on(super::read_image_within(&file, 4096))
            .is_some());
    }

    #[test]
    fn read_stops_at_budget() {
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("a.json");
        std::fs::write(&path, vec![b'x'; 2048]).expect("a file");
        let file = gio::File::for_path(&path);
        let context = glib::MainContext::new();
        assert!(matches!(
            context.block_on(super::read_within(&file, 2047)),
            Err(super::Unreadable::TooLarge)
        ));
        let bytes = context
            .block_on(super::read_within(&file, 2048))
            .expect("the bytes");
        assert_eq!(bytes.len(), 2048);
    }

    #[test]
    fn remove_if_present_rejects_dir() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let file = dir.path().join("draft.json");
        std::fs::write(&file, b"{}").expect("a write");

        assert!(super::remove_if_present(&file).is_ok());
        assert!(!file.exists());
        assert!(super::remove_if_present(&file).is_ok());
        assert!(super::remove_if_present(dir.path()).is_err());
    }

    use super::*;

    #[test]
    fn local_target_staged_beside() {
        let target = Path::new("/home/someone/breve-keys.txt");
        let staged = Chosen::Local(target.to_path_buf())
            .staging_path()
            .expect("a staging path");
        assert_ne!(staged, target);
        assert_eq!(staged.parent(), target.parent());
    }

    #[test]
    fn staged_file_replaces_or_goes() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let target = dir.path().join("keys.txt");
        let staged = dir.path().join(".keys.txt.partial");
        std::fs::write(&target, b"old").expect("a write");
        std::fs::write(&staged, b"new").expect("a write");
        assert!(put_in_place(&staged, &target).is_ok());
        assert_eq!(std::fs::read(&target).expect("a read"), b"new");
        assert!(!staged.exists());

        let missing = dir.path().join("gone").join("keys.txt");
        std::fs::write(&staged, b"newer").expect("a write");
        assert!(put_in_place(&staged, &missing).is_err());
        assert!(!staged.exists());
        assert_eq!(std::fs::read(&target).expect("a read"), b"new");
    }

    #[test]
    fn write_replacing_does_not_truncate() {
        use std::io::Read as _;
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = dir.path().join("export.txt");
        std::fs::write(&path, b"old content").expect("a write");
        let mut reader = std::fs::File::open(&path).expect("open");

        write_replacing(&path, b"new").expect("the replace");

        let mut seen = String::new();
        reader.read_to_string(&mut seen).expect("read");
        assert_eq!(seen, "old content", "truncated in place");
        assert_eq!(std::fs::read(&path).expect("read back"), b"new");
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .expect("list")
            .flatten()
            .collect();
        assert_eq!(names.len(), 1, "a temporary file stayed");
    }

    #[test]
    fn write_into_missing_folder_fails() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = dir.path().join("gone").join("export.txt");
        assert!(write_replacing(&path, b"x").is_err());
        assert!(!dir.path().join("gone").exists());
    }

    #[test]
    fn missing_staged_file_keeps_target() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let target = dir.path().join("keys.txt");
        std::fs::write(&target, b"old").expect("a write");
        let staged = dir.path().join(".keys.txt.partial");
        assert!(put_in_place(&staged, &target).is_err());
        assert_eq!(std::fs::read(&target).expect("a read"), b"old");
    }

    #[test]
    fn oversize_known_size_refused() {
        let budget = i64::try_from(CHOSEN_BUDGET).expect("fits");
        assert_eq!(refusal_for_size(budget + 1), Some(Unreadable::TooLarge));
        assert_eq!(refusal_for_size(budget), None);
        assert_eq!(refusal_for_size(0), None);
        assert_eq!(refusal_for_size(-1), None);
    }

    #[test]
    fn each_refusal_has_its_own_words() {
        assert_ne!(Unreadable::TooLarge.message(), Unreadable::Failed.message());
        assert!(Unreadable::TooLarge.message().contains("512 MB"));
    }

    #[test]
    fn any_file_states_no_filter() {
        skip_without_gtk!();
        let kinds = Kinds::any();

        assert!(kinds.mimes.is_empty());
        assert!(kinds.filter().is_none());
    }

    #[test]
    fn type_family_covers_platforms() {
        skip_without_gtk!();
        let kinds = Kinds::images();
        assert_eq!(kinds.mimes, vec!["image/*".to_owned()]);

        let filter = kinds.filter().expect("a filter");
        let info = gio::FileInfo::new();
        info.set_content_type("image/png");
        assert!(filter.match_(&info), "a PNG is a picture");

        info.set_content_type("text/plain");
        assert!(!filter.match_(&info), "text file excluded");
    }

    #[test]
    fn several_types_all_match() {
        skip_without_gtk!();
        let kinds = Kinds::new("Photos & Videos", &["image/*", "video/*"]);
        let filter = kinds.filter().expect("a filter");

        let info = gio::FileInfo::new();
        for content_type in ["image/jpeg", "video/mp4"] {
            info.set_content_type(content_type);
            assert!(filter.match_(&info), "{content_type} was refused");
        }
        info.set_content_type("application/pdf");
        assert!(!filter.match_(&info));
    }

    #[test]
    fn local_file_takes_local_route() {
        skip_without_gtk!();
        let chosen = Chosen::of(&gio::File::for_path("/tmp/breve-holiday.png"));

        assert!(matches!(chosen, Chosen::Local(_)));
        assert_eq!(
            chosen.local_path(),
            Some(Path::new("/tmp/breve-holiday.png"))
        );
        assert_eq!(chosen.name(), "breve-holiday.png");
        assert!(chosen.staging_path().is_some());
    }

    #[test]
    fn fileless_document_takes_gio() {
        skip_without_gtk!();
        let chosen = Chosen::of(&gio::File::for_uri("https://example.org/holiday/photo.png"));

        assert!(matches!(chosen, Chosen::Handed(_)));
        assert_eq!(chosen.local_path(), None);
        assert_eq!(chosen.name(), "photo.png");
    }

    #[test]
    fn urls_without_path_get_a_name() {
        skip_without_gtk!();
        for uri in ["https://example.org/", "https://example.org"] {
            let chosen = Chosen::of(&gio::File::for_uri(uri));
            let name = chosen.name();
            assert!(!name.is_empty(), "{uri} gave an empty name");
            assert!(!name.contains('/'), "{uri} name has a slash");
        }
    }

    #[test]
    fn staging_name_cannot_escape_cache() {
        skip_without_gtk!();
        let chosen = Chosen::of(&gio::File::for_uri(
            "https://example.org/a/../../etc/shadow",
        ));

        assert_eq!(chosen.name(), "shadow");
        let staged = chosen.staging_path().expect("a staging path");
        assert!(staged.starts_with(crate::support::paths::cache_root()));
    }

    #[test]
    fn local_write_replaces_file() {
        skip_without_gtk!();
        let dir = std::env::temp_dir().join(format!("breve-chosen-{}", std::process::id()));
        crate::support::paths::create_private_dir(&dir).expect("a private temp dir");
        let path = dir.join("export.txt");
        let chosen = Chosen::of(&gio::File::for_path(&path));

        let context = glib::MainContext::new();
        context.block_on(async {
            chosen
                .write(b"a long first write".to_vec())
                .await
                .expect("the first write");
            chosen.write(b"short".to_vec()).await.expect("the second");
        });

        assert_eq!(std::fs::read(&path).expect("read back"), b"short");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn handed_target_settled_by_stream() {
        use std::os::unix::fs::PermissionsExt;
        skip_without_gtk!();
        let dir = tempfile::tempdir().expect("a temporary directory");
        let target = dir.path().join("history.zip");
        let staged = dir.path().join("staged-history.zip");
        let body: Vec<u8> = (0..3_000_000u32).map(|n| (n % 251) as u8).collect();
        std::fs::write(&staged, &body).expect("a staged file");
        let chosen = Chosen::Handed(gio::File::for_path(&target));

        glib::MainContext::new().block_on(async {
            chosen.settle(&staged).await.expect("the copy");
        });

        assert_eq!(std::fs::read(&target).expect("read back"), body);
        let meta = std::fs::metadata(&target).expect("the file");
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        assert!(!staged.exists());

        let missing = dir.path().join("none");
        glib::MainContext::new().block_on(async {
            assert!(chosen.settle(&missing).await.is_err());
        });
    }
}
