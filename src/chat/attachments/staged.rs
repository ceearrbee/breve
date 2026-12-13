//! Widget-free logic for the confirm dialog's batch: sources, labels, clipboard format choice.

use std::path::PathBuf;

use matrix_sdk::ruma::events::room::ImageInfo;
use matrix_sdk::ruma::OwnedMxcUri;

use crate::matrix::TimelineEventItemId;

/// Stickers are already on the homeserver and have no local file.
#[derive(Clone, Debug)]
pub(crate) enum Source {
    File(PathBuf),
    Remote(OwnedMxcUri, Box<ImageInfo>),
}

// Equality ignores a remote source's info, which describes the media but doesn't identify it.
impl PartialEq for Source {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::File(one), Self::File(two)) => one == two,
            (Self::Remote(one, _), Self::Remote(two, _)) => one == two,
            _ => false,
        }
    }
}

impl Eq for Source {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ConfirmTarget {
    Message,
    Sticker,
    React(TimelineEventItemId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Staged {
    pub source: Source,
    pub mime: String,
    pub name: String,
    pub size: u64,
}

impl Staged {
    pub(crate) fn from_sticker(name: &str, uri: &OwnedMxcUri, info: &ImageInfo) -> Self {
        Self {
            mime: info
                .mimetype
                .clone()
                .unwrap_or_else(|| "image/png".to_owned()),
            name: name.to_owned(),
            size: info.size.map_or(0, u64::from),
            source: Source::Remote(uri.clone(), Box::new(info.clone())),
        }
    }

    /// Formatted like `2.3\u{a0}MiB`. Returns `None` when a sticker's pack states no size.
    pub(crate) fn size_label(&self) -> Option<String> {
        (self.size > 0).then(|| crate::matrix::format_size(self.size))
    }

    pub(crate) fn is_image(&self) -> bool {
        self.mime.starts_with("image/")
    }

    pub(crate) fn is_animated(&self) -> bool {
        matches!(
            self.mime.as_str(),
            "image/gif" | "image/webp" | "image/apng"
        )
    }
}

/// Drops unreadable paths, as the dialog can show no preview or size for them.
pub(crate) fn stage(paths: Vec<PathBuf>) -> Vec<Staged> {
    paths.into_iter().filter_map(stage_one).collect()
}

fn stage_one(path: PathBuf) -> Option<Staged> {
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("attachment")
        .to_owned();
    let mime = super::guess_mime(&path);
    Some(Staged {
        mime,
        name,
        size: meta.len(),
        source: Source::File(path),
    })
}

pub(crate) fn dialog_heading(target: &ConfirmTarget, count: usize) -> String {
    match target {
        ConfirmTarget::Sticker => gettextrs::gettext("Send Sticker"),
        ConfirmTarget::React(_) => gettextrs::gettext("React with Picture"),
        ConfirmTarget::Message if count <= 1 => gettextrs::gettext("Send File"),
        ConfirmTarget::Message => gettextrs::gettext("Send Files"),
    }
}

/// Tracks the batch size as files are removed, but a reaction always reads "React".
pub(crate) fn send_label(target: &ConfirmTarget, count: usize) -> String {
    if matches!(target, ConfirmTarget::React(_)) {
        return gettextrs::gettext("React");
    }
    if count <= 1 {
        gettextrs::gettext("Send")
    } else {
        crate::support::i18n::ngettext("Send {n} file", "Send {n} files", count)
    }
}

// Best first. Animated formats lead (the texture path drops animation). PNG precedes
// WebP and JPEG, which a GTK source only offers as lossy re-encodes from gdk-pixbuf.
const CLIPBOARD_IMAGE_MIMES: [&str; 5] = [
    "image/gif",
    "image/apng",
    "image/png",
    "image/webp",
    "image/jpeg",
];

pub(crate) fn best_clipboard_mime(formats: &[&str]) -> Option<&'static str> {
    CLIPBOARD_IMAGE_MIMES
        .into_iter()
        .find(|mime| formats.contains(mime))
}

pub(crate) fn clipboard_extension(mime: &str) -> &'static str {
    match mime {
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/jpeg" => "jpg",
        "image/apng" => "apng",
        _ => "png",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use matrix_sdk::ruma::mxc_uri;

    fn react_target() -> ConfirmTarget {
        ConfirmTarget::React(TimelineEventItemId::TransactionId("t1".into()))
    }

    #[test]
    fn dialog_heading_counts_batch() {
        let send = ConfirmTarget::Message;
        assert_eq!(dialog_heading(&send, 0), "Send File");
        assert_eq!(dialog_heading(&send, 1), "Send File");
        assert_eq!(dialog_heading(&send, 2), "Send Files");
        assert_eq!(dialog_heading(&send, 9), "Send Files");
    }

    #[test]
    fn heading_and_button_name_action() {
        assert_eq!(dialog_heading(&ConfirmTarget::Sticker, 1), "Send Sticker");
        assert_eq!(dialog_heading(&react_target(), 1), "React with Picture");
        assert_eq!(send_label(&ConfirmTarget::Sticker, 1), "Send");
        assert_eq!(send_label(&react_target(), 1), "React");
    }

    #[test]
    fn send_label_counts_batch_only() {
        assert_eq!(send_label(&ConfirmTarget::Message, 1), "Send");
        assert_eq!(send_label(&ConfirmTarget::Message, 3), "Send 3 files");
    }

    #[test]
    fn sticker_stages_from_remote_media() {
        let uri = mxc_uri!("mxc://example.org/sticker").to_owned();
        let mut info = ImageInfo::new();
        info.mimetype = Some("image/png".to_owned());
        info.size = Some(matrix_sdk::ruma::UInt::new(2048).expect("a size fits"));
        let staged = Staged::from_sticker("Wave", &uri, &info);
        assert_eq!(
            staged.source,
            Source::Remote(uri.clone(), Box::new(info.clone()))
        );
        assert_eq!(staged.size_label().as_deref(), Some("2.0\u{a0}KiB"));
        assert!(staged.is_image());
        assert!(!staged.is_animated());
    }

    #[test]
    fn sticker_without_size_shows_none() {
        let uri = mxc_uri!("mxc://example.org/sticker").to_owned();
        let staged = Staged::from_sticker("Wave", &uri, &ImageInfo::new());
        assert_eq!(staged.size_label(), None);
    }

    #[test]
    fn gif_sticker_is_animated() {
        let uri = mxc_uri!("mxc://example.org/gif").to_owned();
        let mut info = ImageInfo::new();
        info.mimetype = Some("image/gif".to_owned());
        assert!(Staged::from_sticker("Wave", &uri, &info).is_animated());
    }

    #[test]
    fn clipboard_mime_prefers_animated() {
        assert_eq!(
            best_clipboard_mime(&["image/png", "image/gif"]),
            Some("image/gif")
        );
        assert_eq!(
            best_clipboard_mime(&["text/plain", "image/jpeg"]),
            Some("image/jpeg")
        );
    }

    #[test]
    fn clipboard_mime_prefers_lossless_png() {
        let gtk = [
            "image/avif",
            "image/jpeg",
            "image/png",
            "image/tiff",
            "image/webp",
        ];
        assert_eq!(best_clipboard_mime(&gtk), Some("image/png"));
        assert_eq!(
            best_clipboard_mime(&["image/webp", "image/jpeg"]),
            Some("image/webp")
        );
        assert_eq!(
            best_clipboard_mime(&["image/png", "image/apng"]),
            Some("image/apng")
        );
    }

    #[test]
    fn clipboard_mime_none_for_unknown() {
        assert_eq!(best_clipboard_mime(&[]), None);
        assert_eq!(best_clipboard_mime(&["text/plain", "image/tiff"]), None);
    }

    #[test]
    fn clipboard_extension_follows_mime() {
        assert_eq!(clipboard_extension("image/gif"), "gif");
        assert_eq!(clipboard_extension("image/jpeg"), "jpg");
        assert_eq!(clipboard_extension("image/unknown"), "png");
    }

    #[test]
    fn stage_skips_missing_paths() {
        let dir = tempfile::tempdir().expect("temp dir");
        let good = dir.path().join("note.txt");
        std::fs::write(&good, b"hello").expect("write");
        let missing = dir.path().join("gone.txt");

        let staged = stage(vec![missing, good.clone(), dir.path().to_path_buf()]);

        assert_eq!(staged.len(), 1);
        assert_eq!(staged[0].source, Source::File(good.clone()));
        assert_eq!(staged[0].name, "note.txt");
        assert_eq!(staged[0].size, 5);
    }

    #[test]
    fn size_label_uses_shared_formatter() {
        let staged = Staged {
            source: Source::File(PathBuf::from("/tmp/a.bin")),
            mime: "application/octet-stream".to_owned(),
            name: "a.bin".to_owned(),
            size: 1_572_864,
        };
        assert_eq!(staged.size_label().as_deref(), Some("1.5\u{a0}MiB"));
        assert!(!staged.is_image());
    }
}
