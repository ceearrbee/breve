//! Room-history export to plain text, Markdown, HTML or JSON. [`collect`] reads back to the first
//! message, and [`run`] adds a web page's images and files and writes the output.

mod collect;
mod failure;
mod fetch;
mod naming;
mod options;
mod package;
mod progress;
mod render;
mod run;
mod sweep;

pub(crate) use collect::collect;
pub(crate) use failure::Failure;
pub(crate) use options::{Cap, ExportOptions, Include, Media, Packaging};
pub(crate) use progress::{ExportProgress, Snapshot, Stage};
pub(crate) use run::{discard, run, Plan, Summary};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExportFormat {
    /// A readable transcript: `[date time] Sender: body`.
    Text,
    Markdown,
    Html,
    Json,
}

impl ExportFormat {
    pub(crate) fn extension(self) -> &'static str {
        match self {
            Self::Text => "txt",
            Self::Markdown => "md",
            Self::Html => "html",
            Self::Json => "json",
        }
    }
}

/// Text formats keep only the `mxc://` URI on a line under the body, which any Matrix client can
/// fetch, while a web page can hold a copy.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub(crate) struct ExportedAttachment {
    /// The gallery's file-kind id: `images`, `video`, `audio` or `docs`.
    pub(crate) kind: String,
    pub(crate) file_name: String,
    pub(crate) mime: Option<String>,
    pub(crate) size: Option<u64>,
    pub(crate) mxc_uri: String,
    /// The source the SDK downloads and decrypts, or `None` in tests.
    #[serde(skip)]
    pub(crate) source: Option<Source>,
    /// URL of the copy in the page (relative link or `data:` URI), or `None` where the file stays a
    /// link.
    #[serde(skip)]
    pub(crate) local: Option<String>,
}

/// The SDK type has no equality, so it's compared by its JSON.
#[derive(Debug, Clone)]
pub(crate) struct Source(pub(crate) matrix_sdk::ruma::events::room::MediaSource);

impl PartialEq for Source {
    fn eq(&self, other: &Self) -> bool {
        serde_json::to_value(&self.0).ok() == serde_json::to_value(&other.0).ok()
    }
}

impl Eq for Source {}

/// Times are Unix ms and local text, and rendering is pure.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub(crate) struct ExportedMessage {
    pub(crate) event_id: Option<String>,
    pub(crate) sender: String,
    pub(crate) sender_id: String,
    pub(crate) timestamp_ms: u64,
    pub(crate) date: String,
    pub(crate) time: String,
    pub(crate) body: String,
    /// An `m.emote` (`/me`). Text, Markdown and the page read "* name body", while JSON keeps the
    /// bare body plus this flag, with no key when unset.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) action: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) attachment: Option<ExportedAttachment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Export {
    pub(crate) room_name: String,
    pub(crate) room_id: String,
    pub(crate) messages: Vec<ExportedMessage>,
    pub(crate) complete: bool,
}

impl Export {
    pub(crate) fn render(&self, format: ExportFormat) -> String {
        match format {
            ExportFormat::Text => render::text(self),
            ExportFormat::Markdown => render::markdown(self),
            ExportFormat::Html => render::html(self),
            ExportFormat::Json => render::json(self),
        }
    }

    #[cfg(test)]
    fn file_name(&self, format: ExportFormat) -> String {
        file_name(&self.room_name, format)
    }

    fn coverage(&self) -> String {
        let count = self.messages.len();
        if self.complete {
            format!("{count} messages (full history)")
        } else {
            format!("{count} messages (the export stopped before the first message)")
        }
    }
}

pub(crate) fn output_file_name(room_name: &str, options: ExportOptions) -> String {
    let page = file_name(room_name, options.format);
    let stem = page
        .strip_suffix(options.format.extension())
        .unwrap_or(&page);
    format!("{stem}{}", options.extension())
}

/// The first name `exists` doesn't report as taken. The folder of files uses its stem.
pub(crate) fn page_name_in_folder(
    room_name: &str,
    options: ExportOptions,
    exists: impl Fn(&str) -> bool,
) -> String {
    let page = output_file_name(room_name, options);
    let extension = format!(".{}", options.extension());
    naming::free_file(&naming::stem_of(&page), &extension, exists)
}

/// Suggested file name for `room_name`, without a directory. Neutralizes path separators so a room
/// name can't redirect the save, and removes control or hidden format characters and a leading
/// dot.
pub(crate) fn file_name(room_name: &str, format: ExportFormat) -> String {
    let stem: String = room_name
        .chars()
        .filter(|c| !c.is_control() && !crate::support::chars::is_hidden_format(*c))
        .map(|c| if c == '/' || c == '\\' { '-' } else { c })
        .collect();
    let stem = stem.trim().trim_start_matches('.').trim();
    let stem = if stem.is_empty() { "room" } else { stem };
    // A long name can exceed the file name limit.
    let extension = format!(".{}", format.extension());
    let stem = crate::support::chars::byte_prefix(stem, 200 - extension.len()).trim_end();
    format!("{stem}{extension}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_room_name_short_file() {
        let name = file_name(&"字".repeat(200), ExportFormat::Json);
        assert!(name.len() <= 200, "{} bytes", name.len());
        assert_eq!(name.rsplit_once('.').map(|(_, ext)| ext), Some("json"));
    }

    #[test]
    fn file_name_room_and_extension() {
        let export = render::tests::export(true);
        assert_eq!(export.file_name(ExportFormat::Text), "Team room.txt");
        assert_eq!(export.file_name(ExportFormat::Markdown), "Team room.md");
        assert_eq!(export.file_name(ExportFormat::Html), "Team room.html");
        assert_eq!(export.file_name(ExportFormat::Json), "Team room.json");

        // Path separators in a room name must not escape the chosen directory.
        let mut sneaky = export.clone();
        sneaky.room_name = "../../etc/passwd".to_owned();
        assert_eq!(
            sneaky.file_name(ExportFormat::Text),
            "-..-etc-passwd.txt",
            "separators, no leading dot"
        );
        let mut blank = export;
        blank.room_name = "   ".to_owned();
        assert_eq!(blank.file_name(ExportFormat::Json), "room.json");
    }

    #[test]
    fn zip_export_named_zip() {
        let zip = ExportOptions {
            format: ExportFormat::Html,
            media: Media {
                packaging: Packaging::Zip,
                ..Media::default()
            },
        };
        assert_eq!(output_file_name("Apple", zip), "Apple.zip");
        assert_eq!(
            output_file_name("Apple", ExportOptions::default()),
            "Apple.html"
        );
        let json = ExportOptions {
            format: ExportFormat::Json,
            ..zip
        };
        assert_eq!(output_file_name("a.json", json), "a.json.json");
    }

    #[test]
    fn room_name_cannot_hide_type() {
        assert_eq!(
            file_name("invoice\u{202e}fdp.exe", ExportFormat::Html),
            "invoicefdp.exe.html"
        );
        assert_eq!(file_name(".hidden", ExportFormat::Text), "hidden.txt");
        assert_eq!(file_name("a\nb", ExportFormat::Text), "ab.txt");
    }
}
