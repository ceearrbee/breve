//! Details pane rows for one attachment, for the viewer, Files and Widgets, and the message
//! menu. A fact the event doesn't give gets no row.

use std::time::Duration;

use crate::domain::mime_type::is_gif;
use crate::matrix::{FileKind, RoomFile};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Form {
    StillImage,
    Gif,
    Sticker,
    Video,
    Audio,
    Voice,
    File,
}

impl Form {
    /// The file flags a sticker or voice message. A GIF is a GIF kind or an `image/gif` image.
    pub(crate) fn of(file: &RoomFile) -> Self {
        if file.sticker {
            return Self::Sticker;
        }
        match file.kind {
            FileKind::Gif => Self::Gif,
            FileKind::Image if is_gif(file.mime.as_deref()) => Self::Gif,
            FileKind::Image => Self::StillImage,
            FileKind::Video => Self::Video,
            FileKind::Audio if file.voice => Self::Voice,
            FileKind::Audio => Self::Audio,
            FileKind::Document => Self::File,
        }
    }

    pub(crate) fn label(self) -> String {
        match self {
            Self::StillImage => gettextrs::gettext("Picture"),
            Self::Gif => gettextrs::gettext("GIF"),
            Self::Sticker => gettextrs::gettext("Sticker"),
            Self::Video => gettextrs::gettext("Video"),
            Self::Audio => gettextrs::gettext("Audio"),
            Self::Voice => gettextrs::gettext("Voice message"),
            Self::File => gettextrs::gettext("File"),
        }
    }
}

/// The variants are in display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Field {
    Name,
    Kind,
    Type,
    Size,
    Dimensions,
    Length,
    SentBy,
    Sent,
    Room,
    Encrypted,
}

impl Field {
    pub(crate) fn label(self) -> String {
        match self {
            Self::Name => gettextrs::gettext("Name"),
            Self::Kind => gettextrs::gettext("Kind"),
            Self::Type => gettextrs::gettext("Type"),
            Self::Size => gettextrs::gettext("Size"),
            Self::Dimensions => gettextrs::gettext("Dimensions"),
            Self::Length => gettextrs::gettext("Length"),
            Self::SentBy => gettextrs::gettext("Sent by"),
            Self::Sent => gettextrs::gettext("Sent"),
            Self::Room => gettextrs::gettext("Room"),
            Self::Encrypted => gettextrs::gettext("Encrypted"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) field: Field,
    pub(crate) value: String,
    pub(crate) copy: String,
}

impl Row {
    fn new(field: Field, value: String) -> Self {
        Self {
            field,
            copy: value.clone(),
            value,
        }
    }
}

/// Holds no GTK widget or SDK type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Facts {
    pub(crate) name: String,
    pub(crate) form: Form,
    pub(crate) mime: Option<String>,
    pub(crate) size: Option<u64>,
    pub(crate) dimensions: Option<(u32, u32)>,
    pub(crate) length: Option<Duration>,
    pub(crate) sender: String,
    pub(crate) sender_id: String,
    pub(crate) timestamp_ms: u64,
    pub(crate) room: Option<String>,
    pub(crate) encrypted: bool,
}

impl Facts {
    /// `room` names the room the file was sent in. A file with an encrypted media source counts as
    /// encrypted.
    pub(crate) fn of(file: &RoomFile, room: Option<&str>) -> Self {
        Self {
            name: file.file_name.clone(),
            form: Form::of(file),
            mime: file.mime.clone(),
            size: file.size,
            dimensions: file.dimensions,
            length: file.duration,
            sender: file.sender.clone(),
            sender_id: file.sender_id.clone(),
            timestamp_ms: file.timestamp_ms,
            room: room.map(str::to_owned),
            encrypted: matches!(
                file.source,
                matrix_sdk::ruma::events::room::MediaSource::Encrypted(_)
            ),
        }
    }
}

fn text(value: &str) -> Option<&str> {
    Some(value.trim()).filter(|value| !value.is_empty())
}

const SHOWN_CHARS: usize = 100;

// Removes hidden characters from a value another user chose and cuts it at [`SHOWN_CHARS`].
fn shown(value: &str) -> Option<String> {
    let clean = crate::support::chars::visible(value);
    text(&clean).map(|value| crate::support::chars::prefix(value, SHOWN_CHARS).to_owned())
}

/// Rows for `facts` in [`Field`] order. An unknown fact gets no row.
pub(crate) fn rows(facts: &Facts) -> Vec<Row> {
    let mut rows = Vec::new();
    let name = crate::support::chars::visible(&facts.name);
    if let Some(name) = text(&name) {
        rows.push(Row::new(Field::Name, name.to_owned()));
    }
    rows.push(Row::new(Field::Kind, facts.form.label()));
    if let Some(mime) = facts.mime.as_deref().and_then(shown) {
        rows.push(Row::new(Field::Type, mime));
    }
    if let Some(size) = facts.size {
        rows.push(Row::new(Field::Size, crate::matrix::format_size(size)));
    }
    if let Some((width, height)) = facts.dimensions.filter(|(w, h)| *w > 0 && *h > 0) {
        rows.push(Row::new(Field::Dimensions, format!("{width} × {height}")));
    }
    if let Some(length) = facts.length.filter(|length| !length.is_zero()) {
        rows.push(Row::new(Field::Length, length_label(length)));
    }
    if let Some(row) = sender_row(&facts.sender, &facts.sender_id) {
        rows.push(row);
    }
    if let Some(sent) = text(&crate::support::time::format_full(facts.timestamp_ms)) {
        rows.push(Row::new(Field::Sent, sent.to_owned()));
    }
    if let Some(room) = facts.room.as_deref().and_then(shown) {
        rows.push(Row::new(Field::Room, room));
    }
    let encrypted = if facts.encrypted {
        gettextrs::gettext("Yes")
    } else {
        gettextrs::gettext("No")
    };
    rows.push(Row::new(Field::Encrypted, encrypted));
    rows
}

// Two users can share a name, so the row shows the name and the user ID. Copy gives the user ID.
fn sender_row(name: &str, user_id: &str) -> Option<Row> {
    let (name, user_id) = (name.trim(), user_id.trim());
    let value = match (name.is_empty(), user_id.is_empty()) {
        (true, true) => return None,
        (false, true) => name.to_owned(),
        (true, false) => user_id.to_owned(),
        (false, false) if name == user_id => user_id.to_owned(),
        (false, false) => format!("{name} ({user_id})"),
    };
    let copy = if user_id.is_empty() { name } else { user_id };
    Some(Row {
        field: Field::SentBy,
        value,
        copy: copy.to_owned(),
    })
}

/// A length as `m:ss`, or `h:mm:ss` for one hour or more.
pub(crate) fn length_label(length: Duration) -> String {
    let seconds = length.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::ruma::events::room::MediaSource;

    fn file(kind: FileKind) -> RoomFile {
        RoomFile {
            event_id: Some("$1:example.org".to_owned()),
            sender: "Alice".to_owned(),
            sender_id: "@alice:example.org".to_owned(),
            timestamp_ms: 1_700_000_000_000,
            kind,
            file_name: "holiday.png".to_owned(),
            mime: Some("image/png".to_owned()),
            size: Some(2048),
            caption: None,
            source: MediaSource::Plain(matrix_sdk::ruma::OwnedMxcUri::from("mxc://hs/a")),
            thumbnail_source: None,
            dimensions: Some((1920, 1080)),
            duration: None,
            voice: false,
            sticker: false,
        }
    }

    fn fields(rows: &[Row]) -> Vec<Field> {
        rows.iter().map(|row| row.field).collect()
    }

    fn value(rows: &[Row], field: Field) -> Option<&str> {
        rows.iter()
            .find(|row| row.field == field)
            .map(|row| row.value.as_str())
    }

    #[test]
    fn picture_has_all_but_length() {
        let rows = super::rows(&Facts::of(&file(FileKind::Image), Some("Lounge")));
        assert_eq!(
            fields(&rows),
            [
                Field::Name,
                Field::Kind,
                Field::Type,
                Field::Size,
                Field::Dimensions,
                Field::SentBy,
                Field::Sent,
                Field::Room,
                Field::Encrypted,
            ]
        );
        assert_eq!(value(&rows, Field::Name), Some("holiday.png"));
        assert_eq!(value(&rows, Field::Kind), Some("Picture"));
        assert_eq!(value(&rows, Field::Type), Some("image/png"));
        assert_eq!(value(&rows, Field::Dimensions), Some("1920 × 1080"));
        assert!(value(&rows, Field::Size).is_some_and(|size| size.contains("KiB")));
        assert_eq!(value(&rows, Field::Room), Some("Lounge"));
        assert_eq!(value(&rows, Field::Encrypted), Some("No"));
    }

    #[test]
    fn type_room_strip_control_chars() {
        let mut odd = file(FileKind::Document);
        odd.mime = Some("text/plain\u{202E}\nx".to_owned());
        let rows = super::rows(&Facts::of(&odd, Some("Lo\u{202E}unge")));
        assert_eq!(value(&rows, Field::Type), Some("text/plainx"));
        assert_eq!(value(&rows, Field::Room), Some("Lounge"));
        odd.mime = Some(format!("a/{}", "b".repeat(500)));
        let rows = super::rows(&Facts::of(&odd, None));
        assert!(value(&rows, Field::Type).is_some_and(|t| t.chars().count() <= 100));
    }

    #[test]
    fn file_name_drops_override() {
        let mut named = file(FileKind::Document);
        named.file_name = "invoice\u{202E}fdp.exe".to_owned();
        let rows = super::rows(&Facts::of(&named, None));
        assert_eq!(value(&rows, Field::Name), Some("invoicefdp.exe"));
    }

    #[test]
    fn each_kind_has_its_form() {
        let form = |edit: &dyn Fn(&mut RoomFile)| {
            let mut item = file(FileKind::Image);
            edit(&mut item);
            Form::of(&item)
        };
        assert_eq!(form(&|_| {}), Form::StillImage);
        assert_eq!(form(&|f| f.mime = Some("IMAGE/GIF".to_owned())), Form::Gif);
        assert_eq!(form(&|f| f.sticker = true), Form::Sticker);
        assert_eq!(form(&|f| f.kind = FileKind::Video), Form::Video);
        assert_eq!(form(&|f| f.kind = FileKind::Audio), Form::Audio);
        assert_eq!(
            form(&|f| {
                f.kind = FileKind::Audio;
                f.voice = true;
            }),
            Form::Voice
        );
        assert_eq!(form(&|f| f.kind = FileKind::Document), Form::File);
        // A sticker of type GIF is still a sticker.
        assert_eq!(
            form(&|f| {
                f.sticker = true;
                f.mime = Some("image/gif".to_owned());
            }),
            Form::Sticker
        );
    }

    #[test]
    fn audio_video_give_length() {
        let mut clip = file(FileKind::Video);
        clip.duration = Some(Duration::from_secs(83));
        let rows = super::rows(&Facts::of(&clip, None));
        assert_eq!(value(&rows, Field::Length), Some("1:23"));

        let mut voice = file(FileKind::Audio);
        voice.voice = true;
        voice.dimensions = None;
        voice.duration = Some(Duration::from_secs(5));
        let rows = super::rows(&Facts::of(&voice, None));
        assert_eq!(value(&rows, Field::Kind), Some("Voice message"));
        assert_eq!(value(&rows, Field::Length), Some("0:05"));
        assert_eq!(value(&rows, Field::Dimensions), None);
    }

    #[test]
    fn hour_length_includes_hours() {
        assert_eq!(length_label(Duration::from_secs(0)), "0:00");
        assert_eq!(length_label(Duration::from_secs(59)), "0:59");
        assert_eq!(length_label(Duration::from_secs(3599)), "59:59");
        assert_eq!(length_label(Duration::from_secs(3600)), "1:00:00");
        assert_eq!(length_label(Duration::from_secs(3723)), "1:02:03");
    }

    #[test]
    fn missing_fact_is_left_out() {
        let mut bare = file(FileKind::Document);
        bare.file_name = "  ".to_owned();
        bare.mime = None;
        bare.size = None;
        bare.dimensions = None;
        bare.duration = Some(Duration::ZERO);
        bare.timestamp_ms = 0;
        bare.sender = String::new();
        bare.sender_id = String::new();
        let rows = super::rows(&Facts::of(&bare, Some(" ")));
        assert_eq!(fields(&rows), [Field::Kind, Field::Encrypted]);
        assert!(rows.iter().all(|row| !row.value.is_empty()));
    }

    #[test]
    fn zero_pixel_size_is_ignored() {
        let mut item = file(FileKind::Image);
        item.dimensions = Some((0, 10));
        assert_eq!(
            value(&rows(&Facts::of(&item, None)), Field::Dimensions),
            None
        );
    }

    #[test]
    fn sender_name_copies_user_id() {
        let rows = super::rows(&Facts::of(&file(FileKind::Image), None));
        let sender = rows
            .iter()
            .find(|row| row.field == Field::SentBy)
            .expect("a sender");
        assert_eq!(sender.value, "Alice (@alice:example.org)");
        assert_eq!(sender.copy, "@alice:example.org");

        let only_id = sender_row("@bob:example.org", "@bob:example.org").expect("a row");
        assert_eq!(only_id.value, "@bob:example.org");
        let no_name = sender_row("", "@bob:example.org").expect("a row");
        assert_eq!(no_name.value, "@bob:example.org");
        let no_id = sender_row("Bob", "").expect("a row");
        assert_eq!((no_id.value.as_str(), no_id.copy.as_str()), ("Bob", "Bob"));
        assert!(sender_row(" ", "").is_none());
    }

    #[test]
    fn encrypted_source_is_encrypted_file() {
        let a = |n: usize| "A".repeat(n);
        let encrypted: matrix_sdk::ruma::events::room::EncryptedFile =
            serde_json::from_value(serde_json::json!({
                "url": "mxc://hs/e",
                "key": {
                    "kty": "oct",
                    "key_ops": ["encrypt", "decrypt"],
                    "alg": "A256CTR",
                    "k": a(43),
                    "ext": true
                },
                "iv": a(22),
                "hashes": { "sha256": a(43) },
                "v": "v2"
            }))
            .expect("an encrypted file");
        let mut item = file(FileKind::Image);
        item.source = MediaSource::Encrypted(Box::new(encrypted));
        let rows = super::rows(&Facts::of(&item, None));
        assert_eq!(value(&rows, Field::Encrypted), Some("Yes"));
    }

    #[test]
    fn copy_gives_value_shown() {
        let rows = super::rows(&Facts::of(&file(FileKind::Image), Some("Lounge")));
        for row in rows.iter().filter(|row| row.field != Field::SentBy) {
            assert_eq!(row.copy, row.value, "{:?}", row.field);
        }
    }
}
