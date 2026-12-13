//! Room attachments ([`RoomFile`]) and web links ([`links`]) for the files browser and the export.
//! A scan pages `/messages` back past the local cache without growing an open timeline.

use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::ruma::api::client::filter::{LazyLoadOptions, RoomEventFilter};
use matrix_sdk::ruma::events::room::message::{MessageType, Relation};
use matrix_sdk::ruma::events::room::MediaSource;
use matrix_sdk::ruma::events::sticker::StickerEventContent;
use matrix_sdk::ruma::events::{
    AnySyncMessageLikeEvent, AnySyncTimelineEvent, SyncMessageLikeEvent,
};
use matrix_sdk::Room;

use super::history::{page_back, SenderNames};

mod captions;
mod links;
#[cfg(test)]
mod links_tests;

pub(crate) use captions::CaptionEdits;
pub(crate) use links::{
    link_matches_query, sort_links, FoundLinks, LinkIndex, LinkShare, RoomLink, LINK_SORTS,
};

/// Cap on messages per scan. Load Older continues past it.
pub(crate) const MAX_FILE_SCAN_MESSAGES: usize = 5_000;
const SCAN_REQUEST_LIMIT: u32 = 100;
// Request cap per scan. Filtered pages can be short, so the message cap alone doesn't bound it.
const MAX_SCAN_PAGES: usize = 100;

/// A GIF has its own kind so the Images tab holds no animations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileKind {
    Image,
    Gif,
    Video,
    Audio,
    Document,
}

impl FileKind {
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Image => "images",
            Self::Gif => "gifs",
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Document => "docs",
        }
    }

    pub(crate) fn label(self) -> String {
        match self {
            Self::Image => gettextrs::gettext("Images"),
            Self::Gif => gettextrs::gettext("GIFs"),
            Self::Video => gettextrs::gettext("Video"),
            Self::Audio => gettextrs::gettext("Audio"),
            Self::Document => gettextrs::gettext("Files"),
        }
    }

    /// Export id. GIF maps to image: the export has no GIF tab.
    pub(crate) fn export_id(self) -> &'static str {
        match self {
            Self::Gif => Self::Image.id(),
            other => other.id(),
        }
    }

    pub(crate) fn is_image_or_gif(self) -> bool {
        matches!(self, Self::Image | Self::Gif)
    }

    pub(crate) fn icon_name(self) -> &'static str {
        match self {
            Self::Image | Self::Gif => "image-x-generic-symbolic",
            Self::Video => "video-x-generic-symbolic",
            Self::Audio => "audio-x-generic-symbolic",
            Self::Document => "text-x-generic-symbolic",
        }
    }

    // Classifies by MIME type for `m.file`. Senders often post images and clips as generic files.
    fn from_mime(mime: Option<&str>) -> Self {
        // MIME types are case-insensitive.
        let kind = mime.map(|mime| {
            mime.trim()
                .split('/')
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase()
        });
        match kind.as_deref() {
            Some("image") => Self::picture(mime, ""),
            Some("video") => Self::Video,
            Some("audio") => Self::Audio,
            _ => Self::Document,
        }
    }

    // GIF by MIME type, else by file extension when the message has no type. Animated WebP stays
    // an image.
    fn picture(mime: Option<&str>, file_name: &str) -> Self {
        let mime = mime.map(str::trim).filter(|mime| !mime.is_empty());
        let gif = match mime {
            Some(mime) => crate::domain::mime_type::is_gif(Some(mime)),
            None => file_name
                .rsplit_once('.')
                .is_some_and(|(_, extension)| extension.trim().eq_ignore_ascii_case("gif")),
        };
        if gif {
            Self::Gif
        } else {
            Self::Image
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct RoomFile {
    pub(crate) event_id: Option<String>,
    pub(crate) sender: String,
    pub(crate) sender_id: String,
    pub(crate) timestamp_ms: u64,
    pub(crate) kind: FileKind,
    pub(crate) file_name: String,
    pub(crate) mime: Option<String>,
    pub(crate) size: Option<u64>,
    /// Message body when it differs from the file name.
    pub(crate) caption: Option<String>,
    pub(crate) source: MediaSource,
    pub(crate) thumbnail_source: Option<MediaSource>,
    pub(crate) dimensions: Option<(u32, u32)>,
    pub(crate) duration: Option<std::time::Duration>,
    /// `m.audio` with the MSC3245 voice mark.
    pub(crate) voice: bool,
    pub(crate) sticker: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct RoomFiles {
    pub(crate) files: Vec<RoomFile>,
    /// Link findings, newest first, for a [`LinkIndex`].
    pub(crate) links: Vec<FoundLinks>,
    /// Token of the older history, or `None` at the start of the room.
    pub(crate) next: Option<String>,
    /// Events of the scan that this device can't decrypt.
    pub(crate) unreadable: usize,
    /// Caption edits whose file is older than the scan.
    pub(crate) edits: CaptionEdits,
}

impl RoomFiles {
    pub(crate) fn complete(&self) -> bool {
        self.next.is_none()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum FileSort {
    #[default]
    Newest,
    Oldest,
    Name,
    Largest,
    Sender,
}

impl FileSort {
    pub(crate) const ALL: [Self; 5] = [
        Self::Newest,
        Self::Oldest,
        Self::Name,
        Self::Largest,
        Self::Sender,
    ];

    pub(crate) fn label(self) -> String {
        match self {
            Self::Newest => gettextrs::gettext("Newest first"),
            Self::Oldest => gettextrs::gettext("Oldest first"),
            Self::Name => gettextrs::gettext("Name"),
            Self::Largest => gettextrs::gettext("Largest first"),
            Self::Sender => gettextrs::gettext("Sender"),
        }
    }
}

/// Every ordering falls back to newest first so equal keys sort stably.
pub(crate) fn sort_files(files: &mut [RoomFile], sort: FileSort) {
    match sort {
        FileSort::Newest => files.sort_by_key(|file| std::cmp::Reverse(file.timestamp_ms)),
        FileSort::Oldest => files.sort_by_key(|file| file.timestamp_ms),
        FileSort::Name => files.sort_by_cached_key(|file| {
            (
                file.file_name.to_lowercase(),
                std::cmp::Reverse(file.timestamp_ms),
            )
        }),
        FileSort::Largest => files.sort_by(|a, b| {
            b.size
                .unwrap_or(0)
                .cmp(&a.size.unwrap_or(0))
                .then(b.timestamp_ms.cmp(&a.timestamp_ms))
        }),
        FileSort::Sender => files.sort_by_cached_key(|file| {
            (
                file.sender.to_lowercase(),
                std::cmp::Reverse(file.timestamp_ms),
            )
        }),
    }
}

/// Case-insensitive match on name, sender, caption or MIME type. An empty query matches all.
pub(crate) fn matches_query(file: &RoomFile, query: &str) -> bool {
    let query = crate::support::casefold::key(query);
    let haystacks = [
        Some(file.file_name.as_str()),
        Some(file.sender.as_str()),
        file.caption.as_deref(),
        file.mime.as_deref(),
    ];
    crate::support::casefold::any_contains(haystacks.into_iter().flatten(), &query)
}

pub(crate) fn format_size(bytes: u64) -> String {
    glib::format_size_full(bytes, glib::FormatSizeFlags::IEC_UNITS).into()
}

/// Scans up to `budget` messages older than `from`, newest first. `None` starts at the newest.
pub(crate) async fn collect_files(
    room: Room,
    from: Option<String>,
    budget: usize,
) -> matrix_sdk::Result<RoomFiles> {
    let mut names = SenderNames::default();
    let mut edits = CaptionEdits::default();
    let (mut files, mut links) = (Vec::new(), Vec::new());
    let mut seen: std::collections::HashSet<String> = from.iter().cloned().collect();
    let (mut next, mut read, mut unreadable) = (from, 0, 0);
    for pages in 1..=MAX_SCAN_PAGES {
        let page = match page_back(&room, next.clone(), SCAN_REQUEST_LIMIT, scan_filter()).await {
            Ok(page) => page,
            // Keep the pages already read. Load Older retries from the failed page.
            Err(error) if pages > 1 => {
                tracing::warn!(%error, "failed to load page of files");
                break;
            }
            Err(error) => return Err(error),
        };
        names.learn(&page.state);
        read += page.chunk.len();
        unreadable += page
            .chunk
            .iter()
            .filter(|event| {
                event.kind.is_utd() && captions::may_hold_a_file(event.raw().json().get())
            })
            .count();
        for message in page.chunk.iter().filter_map(message_of) {
            edits.note(&message);
            if let Some(mut file) = room_file_of(&message) {
                edits.apply(&mut file);
                name_sender(&mut names, &room, &file.sender_id, &mut file.sender).await;
                files.push(file);
            }
            if let Some(mut found) = links::found_in(&message) {
                if let FoundLinks::Sent { share, .. } = &mut found {
                    name_sender(&mut names, &room, &share.sender_id, &mut share.sender).await;
                }
                links.push(found);
            }
        }
        let cycle = captions::repeats(page.next.as_deref(), &mut seen);
        next = page.next;
        if next.is_none() || cycle || read >= budget {
            break;
        }
    }
    sort_files(&mut files, FileSort::Newest);
    Ok(RoomFiles {
        files,
        links,
        next,
        unreadable,
        edits,
    })
}

// Puts the sender's resolved name in `sender`. An ID that doesn't parse leaves it as it is.
async fn name_sender(names: &mut SenderNames, room: &Room, sender_id: &str, sender: &mut String) {
    if let Ok(id) = matrix_sdk::ruma::UserId::parse(sender_id) {
        *sender = names.name(room, &id).await;
    }
}

// Selects messages, stickers and encrypted events (which may be either), with the senders'
// member events.
fn scan_filter() -> RoomEventFilter {
    let mut filter = RoomEventFilter::default();
    filter.types = Some(vec![
        "m.room.message".to_owned(),
        "m.sticker".to_owned(),
        "m.room.encrypted".to_owned(),
    ]);
    // Each scan needs its senders afresh. Without redundant members the homeserver omits ones sent
    // earlier.
    filter.lazy_load_options = LazyLoadOptions::Enabled {
        include_redundant_members: true,
    };
    filter
}

fn message_of(event: &TimelineEvent) -> Option<AnySyncMessageLikeEvent> {
    match event.raw().deserialize().ok()? {
        AnySyncTimelineEvent::MessageLike(message) => Some(message),
        AnySyncTimelineEvent::State(_) => None,
    }
}

// Edits aren't files.
fn room_file_of(message: &AnySyncMessageLikeEvent) -> Option<RoomFile> {
    let event_id = Some(message.event_id().to_string());
    let sender_id = message.sender().as_str();
    let timestamp_ms: u64 = message.origin_server_ts().0.into();
    match message {
        AnySyncMessageLikeEvent::RoomMessage(SyncMessageLikeEvent::Original(original)) => {
            if matches!(original.content.relates_to, Some(Relation::Replacement(_))) {
                return None;
            }
            message_file(event_id, sender_id, timestamp_ms, &original.content.msgtype)
        }
        AnySyncMessageLikeEvent::Sticker(SyncMessageLikeEvent::Original(original)) => Some(
            sticker_file(event_id, sender_id, timestamp_ms, &original.content),
        ),
        _ => None,
    }
}

/// `None` for text-like messages. Shared with the timeline.
pub(crate) fn message_file(
    event_id: Option<String>,
    sender_id: &str,
    timestamp_ms: u64,
    msgtype: &MessageType,
) -> Option<RoomFile> {
    let mut file = file_of(
        event_id,
        sender_id,
        timestamp_ms,
        attachment_fields(msgtype)?,
    );
    file.duration = declared_length(msgtype);
    file.voice = matches!(msgtype, MessageType::Audio(content) if content.voice.is_some());
    Some(file)
}

pub(crate) fn sticker_file(
    event_id: Option<String>,
    sender_id: &str,
    timestamp_ms: u64,
    content: &StickerEventContent,
) -> RoomFile {
    let mut file = file_of(event_id, sender_id, timestamp_ms, sticker_fields(content));
    file.sticker = true;
    file
}

// A zero length counts as unknown.
fn declared_length(msgtype: &MessageType) -> Option<std::time::Duration> {
    let length = match msgtype {
        MessageType::Audio(content) => content
            .info
            .as_ref()
            .and_then(|info| info.duration)
            .or_else(|| content.audio.as_ref().map(|audio| audio.duration)),
        MessageType::Video(content) => content.info.as_ref().and_then(|info| info.duration),
        _ => None,
    };
    length.filter(|length| !length.is_zero())
}

/// The `mxc://` URI behind a media source, plain or encrypted. An export records it in
/// place of the bytes.
pub(crate) fn source_mxc(source: &MediaSource) -> &matrix_sdk::ruma::MxcUri {
    match source {
        MediaSource::Plain(uri) => uri,
        MediaSource::Encrypted(file) => &file.url,
    }
}

pub(super) type Fields = (
    FileKind,
    String,
    Option<String>,
    Option<u64>,
    Option<String>,
    MediaSource,
    Option<MediaSource>,
    Option<(u32, u32)>,
);

pub(super) fn file_of(
    event_id: Option<String>,
    sender_id: &str,
    timestamp_ms: u64,
    fields: Fields,
) -> RoomFile {
    let (kind, file_name, mime, size, caption, source, thumbnail_source, dimensions) = fields;
    RoomFile {
        event_id,
        sender: sender_id.to_owned(),
        sender_id: sender_id.to_owned(),
        timestamp_ms,
        kind,
        file_name: fallback_name(file_name, kind),
        mime,
        size,
        caption,
        source,
        thumbnail_source,
        dimensions,
        duration: None,
        voice: false,
        sticker: false,
    }
}

pub(super) fn sticker_fields(content: &StickerEventContent) -> Fields {
    (
        FileKind::picture(content.info.mimetype.as_deref(), &content.body),
        content.body.clone(),
        content.info.mimetype.clone(),
        content.info.size.map(u64::from),
        None,
        MediaSource::from(content.source.clone()),
        None,
        dimensions(content.info.width, content.info.height),
    )
}

pub(super) fn attachment_fields(msgtype: &MessageType) -> Option<Fields> {
    match msgtype {
        MessageType::Image(content) => {
            let info = content.info.as_deref();
            let mime = info.and_then(|info| info.mimetype.clone());
            Some((
                FileKind::picture(mime.as_deref(), content.filename()),
                content.filename().to_owned(),
                mime,
                info.and_then(|info| info.size).map(u64::from),
                caption(content.caption(), content.filename()),
                content.source.clone(),
                None,
                info.and_then(|info| dimensions(info.width, info.height)),
            ))
        }
        MessageType::Video(content) => {
            let info = content.info.as_deref();
            Some((
                FileKind::Video,
                content.filename().to_owned(),
                info.and_then(|info| info.mimetype.clone()),
                info.and_then(|info| info.size).map(u64::from),
                caption(content.caption(), content.filename()),
                content.source.clone(),
                info.and_then(|info| info.thumbnail_source.clone()),
                info.and_then(|info| dimensions(info.width, info.height)),
            ))
        }
        MessageType::Audio(content) => {
            let info = content.info.as_deref();
            Some((
                FileKind::Audio,
                content.filename().to_owned(),
                info.and_then(|info| info.mimetype.clone()),
                info.and_then(|info| info.size).map(u64::from),
                caption(content.caption(), content.filename()),
                content.source.clone(),
                None,
                None,
            ))
        }
        MessageType::File(content) => {
            let info = content.info.as_deref();
            let mime = info.and_then(|info| info.mimetype.clone());
            Some((
                FileKind::from_mime(mime.as_deref()),
                content.filename().to_owned(),
                mime,
                info.and_then(|info| info.size).map(u64::from),
                caption(content.caption(), content.filename()),
                content.source.clone(),
                None,
                None,
            ))
        }
        _ => None,
    }
}

/// `None` when the caption repeats the file name.
pub(crate) fn caption(caption: Option<&str>, file_name: &str) -> Option<String> {
    caption
        .map(str::trim)
        .filter(|caption| !caption.is_empty() && *caption != file_name)
        .map(ToOwned::to_owned)
}

fn fallback_name(name: String, kind: FileKind) -> String {
    if name.trim().is_empty() {
        match kind {
            FileKind::Image => gettextrs::gettext("Image"),
            FileKind::Gif => gettextrs::gettext("GIF"),
            FileKind::Video => gettextrs::gettext("Video"),
            FileKind::Audio => gettextrs::gettext("Audio"),
            FileKind::Document => gettextrs::gettext("File"),
        }
    } else {
        name
    }
}

// `None` unless both dimensions are present.
fn dimensions(
    width: Option<matrix_sdk::ruma::UInt>,
    height: Option<matrix_sdk::ruma::UInt>,
) -> Option<(u32, u32)> {
    let width = u32::try_from(u64::from(width?)).ok()?;
    let height = u32::try_from(u64::from(height?)).ok()?;
    (width > 0 && height > 0).then_some((width, height))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod sdk_tests {
    use std::time::Duration;

    use crate::support::test_users::ALICE;
    use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation;
    use matrix_sdk::ruma::events::room::ImageInfo;
    use matrix_sdk::ruma::{event_id, owned_mxc_uri, room_id, RoomId};
    use matrix_sdk::test_utils::mocks::{MatrixMockServer, RoomMessagesResponseTemplate};
    use matrix_sdk_test::event_factory::EventFactory;

    use super::collect_files;
    use crate::test_support::on_app_runtime;

    // An image, an edit of it, a text and a sticker.
    fn page(room_id: &RoomId) -> RoomMessagesResponseTemplate {
        let f = EventFactory::new().room(room_id).sender(*ALICE);
        let chunk = vec![
            f.sticker("wave", ImageInfo::new(), owned_mxc_uri!("mxc://hs/s"))
                .into_raw_timeline(),
            f.image("new.png".to_owned(), owned_mxc_uri!("mxc://hs/new"))
                .edit(
                    event_id!("$img"),
                    RoomMessageEventContentWithoutRelation::text_plain("new.png"),
                )
                .into_raw_timeline(),
            f.text_msg("no file here").into_raw_timeline(),
            f.image("holiday.png".to_owned(), owned_mxc_uri!("mxc://hs/a"))
                .event_id(event_id!("$img"))
                .into_raw_timeline(),
        ];
        let member = EventFactory::new()
            .room(room_id)
            .member(*ALICE)
            .display_name("Alice")
            .into_raw();
        RoomMessagesResponseTemplate {
            state: vec![member],
            ..RoomMessagesResponseTemplate::default()
        }
        .events(chunk)
    }

    // An edit isn't a separate file. The page's member event supplies the sender name.
    #[test]
    fn scan_lists_files_with_sender() {
        on_app_runtime(async {
            let room_id = room_id!("!files:localhost");
            let server = MatrixMockServer::new().await;
            let room = crate::test_support::mock_joined_room(&server, room_id).await;
            server.mock_room_messages().ok(page(room_id)).mount().await;

            let files = collect_files(room, None, super::MAX_FILE_SCAN_MESSAGES)
                .await
                .expect("a scan");
            let names: Vec<&str> = files.files.iter().map(|f| f.file_name.as_str()).collect();
            assert_eq!(names.len(), 2, "{names:?}");
            assert!(names.contains(&"holiday.png") && names.contains(&"wave"));
            assert!(files.files.iter().all(|file| file.sender == "Alice"));
            assert!(files.complete());
        });
    }

    #[test]
    fn scan_lists_message_links() {
        on_app_runtime(async {
            let room_id = room_id!("!files:localhost");
            let server = MatrixMockServer::new().await;
            let room = crate::test_support::mock_joined_room(&server, room_id).await;
            let f = EventFactory::new().room(room_id).sender(*ALICE);
            let template = RoomMessagesResponseTemplate {
                state: page(room_id).state,
                ..RoomMessagesResponseTemplate::default()
            }
            .events(vec![
                f.text_msg("see https://a.example/x and https://b.example/")
                    .into_raw_timeline(),
                f.text_msg("no link here").into_raw_timeline(),
                f.image("a.png".to_owned(), owned_mxc_uri!("mxc://hs/a"))
                    .into_raw_timeline(),
            ]);
            server.mock_room_messages().ok(template).mount().await;

            let found = collect_files(room, None, super::MAX_FILE_SCAN_MESSAGES)
                .await
                .expect("a scan");
            assert_eq!(found.files.len(), 1);
            let mut index = super::LinkIndex::default();
            index.add(found.links);
            let urls: Vec<&str> = index.links().iter().map(|l| l.url.as_str()).collect();
            assert_eq!(urls, ["https://a.example/x", "https://b.example/"]);
            assert_eq!(index.links()[0].newest().expect("a share").sender, "Alice");
        });
    }

    #[test]
    fn failed_page_returns_loaded_files() {
        on_app_runtime(async {
            let room_id = room_id!("!files:localhost");
            let server = MatrixMockServer::new().await;
            let room = crate::test_support::mock_joined_room(&server, room_id).await;
            server
                .mock_room_messages()
                .match_from("older")
                .error500()
                .mount()
                .await;
            server
                .mock_room_messages()
                .ok(page(room_id).end_token("older"))
                .mount()
                .await;

            let files = collect_files(room, None, super::MAX_FILE_SCAN_MESSAGES)
                .await
                .expect("the pages that loaded");
            assert_eq!(files.files.len(), 2);
            assert_eq!(files.next.as_deref(), Some("older"));
        });
    }

    #[test]
    fn full_scan_returns_next_token() {
        on_app_runtime(async {
            let room_id = room_id!("!files:localhost");
            let server = MatrixMockServer::new().await;
            let room = crate::test_support::mock_joined_room(&server, room_id).await;
            let f = EventFactory::new().room(room_id).sender(*ALICE);
            let texts: Vec<_> = (0..super::MAX_FILE_SCAN_MESSAGES)
                .map(|n| f.text_msg(format!("message {n}")).into_raw_timeline())
                .collect();
            server
                .mock_room_messages()
                .match_from("older")
                .ok(page(room_id))
                .mount()
                .await;
            server
                .mock_room_messages()
                .ok(RoomMessagesResponseTemplate::default()
                    .end_token("older")
                    .events(texts))
                .mount()
                .await;

            let first = collect_files(room.clone(), None, super::MAX_FILE_SCAN_MESSAGES)
                .await
                .expect("a scan");
            assert!(first.files.is_empty());
            assert_eq!(first.next.as_deref(), Some("older"));
            let older = collect_files(room, first.next, super::MAX_FILE_SCAN_MESSAGES)
                .await
                .expect("a scan");
            assert_eq!(older.files.len(), 2);
            assert!(older.complete());
        });
    }

    // Undecryptable event with the relation in clear.
    fn sealed(
        id: &str,
        relation: Option<&str>,
    ) -> matrix_sdk::ruma::serde::Raw<matrix_sdk::ruma::events::AnyTimelineEvent> {
        let mut content = serde_json::json!({
            "algorithm": "m.megolm.v1.aes-sha2",
            "ciphertext": "AwgAEnAC",
            "device_id": "DEVICE",
            "sender_key": "c2VuZGVyX2tleQ",
            "session_id": "c2Vzc2lvbl9pZA",
        });
        if let Some(rel_type) = relation {
            content["m.relates_to"] = serde_json::json!({
                "rel_type": rel_type,
                "event_id": "$target:localhost",
                "key": "👍",
            });
        }
        matrix_sdk::ruma::serde::Raw::from_json(
            serde_json::value::to_raw_value(&serde_json::json!({
                "type": "m.room.encrypted",
                "event_id": id,
                "sender": "@alice:localhost",
                "origin_server_ts": 1,
                "room_id": "!files:localhost",
                "content": content,
            }))
            .expect("an event"),
        )
    }

    // Encrypted reactions and edits expose their relation in clear, so they don't count as
    // unreadable files.
    #[test]
    fn unreadable_count_skips_reactions_edits() {
        on_app_runtime(async {
            let room_id = room_id!("!files:localhost");
            let server = MatrixMockServer::new().await;
            let room = crate::test_support::mock_joined_room(&server, room_id).await;
            let chunk = vec![
                sealed("$reaction:localhost", Some("m.annotation")),
                sealed("$edit:localhost", Some("m.replace")),
                sealed("$thread:localhost", Some("m.thread")),
                sealed("$message:localhost", None),
            ];
            server
                .mock_room_messages()
                .ok(RoomMessagesResponseTemplate::default().events(chunk))
                .mount()
                .await;

            let files = collect_files(room, None, super::MAX_FILE_SCAN_MESSAGES)
                .await
                .expect("a scan");
            assert_eq!(files.unreadable, 2, "reply and message");
        });
    }

    // A homeserver echoing the given token with no events means the start of the room, so the scan
    // completes.
    #[test]
    fn echoed_token_completes_scan() {
        on_app_runtime(async {
            let room_id = room_id!("!files:localhost");
            let server = MatrixMockServer::new().await;
            let room = crate::test_support::mock_joined_room(&server, room_id).await;
            server
                .mock_room_messages()
                .match_from("start")
                .ok(RoomMessagesResponseTemplate::default().end_token("start"))
                .mount()
                .await;
            server
                .mock_room_messages()
                .ok(page(room_id).end_token("start"))
                .mount()
                .await;

            let first = collect_files(room.clone(), None, super::MAX_FILE_SCAN_MESSAGES)
                .await
                .expect("a scan");
            assert!(first.complete(), "echo kept token: {:?}", first.next);
            let again = collect_files(room, Some("start".to_owned()), 10)
                .await
                .expect("a scan");
            assert!(again.complete(), "Get Older Files stays");
        });
    }

    // Empty pages with cycling tokens stop the scan at the cycle and return the token for Load
    // Older.
    #[test]
    fn scan_stops_on_empty_page() {
        on_app_runtime(async {
            let room_id = room_id!("!files:localhost");
            let server = MatrixMockServer::new().await;
            let room = crate::test_support::mock_joined_room(&server, room_id).await;
            for (from, end) in [("one", "two"), ("two", "one")] {
                server
                    .mock_room_messages()
                    .match_from(from)
                    .ok(RoomMessagesResponseTemplate::default().end_token(end))
                    .mount()
                    .await;
            }
            server
                .mock_room_messages()
                .ok(RoomMessagesResponseTemplate::default().end_token("one"))
                .mount()
                .await;

            let scan = collect_files(room, None, super::MAX_FILE_SCAN_MESSAGES);
            let files = tokio::time::timeout(Duration::from_secs(10), scan)
                .await
                .expect("the scan did not stop")
                .expect("a scan");
            assert!(files.files.is_empty());
            assert!(files.next.is_some(), "Load Older token lost");
        });
    }

    // An empty page with a new token doesn't end the scan. Homeservers that filter after paging
    // send those first.
    #[test]
    fn scan_reads_past_empty_page() {
        on_app_runtime(async {
            let room_id = room_id!("!files:localhost");
            let server = MatrixMockServer::new().await;
            let room = crate::test_support::mock_joined_room(&server, room_id).await;
            server
                .mock_room_messages()
                .match_from("after-empty")
                .ok(page(room_id))
                .mount()
                .await;
            server
                .mock_room_messages()
                .ok(RoomMessagesResponseTemplate::default().end_token("after-empty"))
                .mount()
                .await;

            let files = collect_files(room, None, super::MAX_FILE_SCAN_MESSAGES)
                .await
                .expect("a scan");
            assert_eq!(files.files.len(), 2);
            assert!(files.complete());
        });
    }

    #[test]
    fn scan_leaves_open_timeline_alone() {
        on_app_runtime(async {
            let room_id = room_id!("!files:localhost");
            let server = MatrixMockServer::new().await;
            let room = crate::test_support::mock_plain_room(&server, room_id).await;

            let (mut diffs, _command, mut status) = crate::matrix::timeline::open(room.clone())
                .await
                .expect("the timeline opens");
            let _ = diffs.recv().await.expect("the initial reset");
            // The first fill of the timeline is over before the scan starts.
            let _ = tokio::time::timeout(Duration::from_secs(10), status.recv()).await;

            server.mock_room_messages().ok(page(room_id)).mount().await;
            let files = collect_files(room, None, super::MAX_FILE_SCAN_MESSAGES)
                .await
                .expect("a scan");
            assert_eq!(files.files.len(), 2);
            let batch = tokio::time::timeout(Duration::from_millis(500), diffs.recv()).await;
            assert!(batch.is_err(), "open timeline grew");
        });
    }
}
