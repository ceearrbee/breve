use super::*;

fn file(name: &str, sender: &str, ts: u64, size: Option<u64>) -> RoomFile {
    RoomFile {
        event_id: Some(format!("${name}:example.org")),
        sender: sender.to_owned(),
        sender_id: format!("@{}:example.org", sender.to_lowercase()),
        timestamp_ms: ts,
        kind: FileKind::Image,
        file_name: name.to_owned(),
        mime: Some("image/png".to_owned()),
        size,
        caption: None,
        source: MediaSource::Plain(matrix_sdk::ruma::OwnedMxcUri::from("mxc://hs/abc")),
        thumbnail_source: None,
        dimensions: None,
        duration: None,
        voice: false,
        sticker: false,
    }
}

fn names(files: &[RoomFile]) -> Vec<&str> {
    files.iter().map(|file| file.file_name.as_str()).collect()
}

fn mxc() -> matrix_sdk::ruma::OwnedMxcUri {
    matrix_sdk::ruma::OwnedMxcUri::from("mxc://hs/a")
}

#[test]
fn voice_has_mark_and_length() {
    use matrix_sdk::ruma::events::room::message::{
        AudioInfo, AudioMessageEventContent, UnstableAudioDetailsContentBlock,
        UnstableVoiceContentBlock,
    };
    let mut content = AudioMessageEventContent::plain("voice.ogg".to_owned(), mxc());
    content.voice = Some(UnstableVoiceContentBlock::new());
    content.audio = Some(UnstableAudioDetailsContentBlock::new(
        std::time::Duration::from_secs(7),
        Vec::new(),
    ));
    let file = message_file(
        None,
        "@alice:example.org",
        1,
        &MessageType::Audio(content.clone()),
    )
    .expect("an attachment");
    assert!(file.voice);
    assert!(!file.sticker);
    assert_eq!(file.duration, Some(std::time::Duration::from_secs(7)));

    // The info wins over the block, and plain audio has no mark.
    let mut info = AudioInfo::new();
    info.duration = Some(std::time::Duration::from_secs(9));
    content.info = Some(Box::new(info));
    content.voice = None;
    let file = message_file(None, "@alice:example.org", 1, &MessageType::Audio(content))
        .expect("an attachment");
    assert!(!file.voice);
    assert_eq!(file.duration, Some(std::time::Duration::from_secs(9)));
}

#[test]
fn zero_length_is_unknown() {
    use matrix_sdk::ruma::events::room::message::{
        ImageMessageEventContent, VideoInfo, VideoMessageEventContent,
    };
    let mut video = VideoMessageEventContent::plain("clip.mp4".to_owned(), mxc());
    let mut info = VideoInfo::new();
    info.duration = Some(std::time::Duration::ZERO);
    video.info = Some(Box::new(info));
    let file =
        message_file(None, "@alice:example.org", 1, &MessageType::Video(video)).expect("a video");
    assert_eq!(file.duration, None);
    let image = ImageMessageEventContent::plain("a.png".to_owned(), mxc());
    let file =
        message_file(None, "@alice:example.org", 1, &MessageType::Image(image)).expect("a picture");
    assert_eq!(file.duration, None);
    assert!(message_file(
        None,
        "@alice:example.org",
        1,
        &MessageType::text_plain("hi")
    )
    .is_none());
}

#[test]
fn sticker_is_picture_with_mark() {
    let content = StickerEventContent::new(
        "wave".to_owned(),
        matrix_sdk::ruma::events::room::ImageInfo::new(),
        mxc(),
    );
    let file = sticker_file(
        Some("$s:example.org".to_owned()),
        "@alice:example.org",
        5,
        &content,
    );
    assert!(file.sticker);
    assert_eq!(file.kind, FileKind::Image);
    assert_eq!(file.event_id.as_deref(), Some("$s:example.org"));
}

#[test]
fn search_matches_four_fields() {
    let mut item = file("Holiday.PNG", "Alice", 10, None);
    item.caption = Some("at the lake".to_owned());

    assert!(matches_query(&item, ""), "empty query matches all");
    assert!(matches_query(&item, "  "), "blank is no filter");
    assert!(matches_query(&item, "holiday"), "name, case-insensitively");
    assert!(matches_query(&item, "alice"), "sender");
    assert!(matches_query(&item, "lake"), "caption");
    assert!(matches_query(&item, "image/"), "mime type");
    assert!(!matches_query(&item, "invoice"));
}

#[test]
fn search_tolerates_missing_caption_mime() {
    let mut item = file("clip.mp4", "Bob", 10, None);
    item.caption = None;
    item.mime = None;
    assert!(matches_query(&item, "clip"));
    assert!(!matches_query(&item, "png"));
}

#[test]
fn key_sort_ties_newest_first() {
    let files = || {
        vec![
            file("beta.png", "Zoe", 200, Some(50)),
            file("alpha.png", "Alice", 100, Some(900)),
            file("gamma.png", "alice", 300, Some(900)),
        ]
    };

    let mut newest = files();
    sort_files(&mut newest, FileSort::Newest);
    assert_eq!(names(&newest), ["gamma.png", "beta.png", "alpha.png"]);

    let mut oldest = files();
    sort_files(&mut oldest, FileSort::Oldest);
    assert_eq!(names(&oldest), ["alpha.png", "beta.png", "gamma.png"]);

    let mut by_name = files();
    sort_files(&mut by_name, FileSort::Name);
    assert_eq!(names(&by_name), ["alpha.png", "beta.png", "gamma.png"]);

    let mut by_size = files();
    sort_files(&mut by_size, FileSort::Largest);
    assert_eq!(names(&by_size), ["gamma.png", "alpha.png", "beta.png"]);

    let mut by_sender = files();
    sort_files(&mut by_sender, FileSort::Sender);
    // Sender is compared case-insensitively, so "alice" and "Alice" group.
    assert_eq!(names(&by_sender), ["gamma.png", "alpha.png", "beta.png"]);
}

#[test]
fn unknown_size_sorts_last() {
    let mut files = vec![
        file("unknown.bin", "Alice", 100, None),
        file("small.png", "Alice", 90, Some(10)),
    ];
    sort_files(&mut files, FileSort::Largest);
    assert_eq!(names(&files), ["small.png", "unknown.bin"]);
}

#[test]
fn every_sort_kind_labeled() {
    for sort in FileSort::ALL {
        assert!(!sort.label().trim().is_empty());
    }
    assert_eq!(FileSort::default(), FileSort::Newest);

    for kind in [
        FileKind::Image,
        FileKind::Gif,
        FileKind::Video,
        FileKind::Audio,
        FileKind::Document,
    ] {
        assert!(!kind.label().trim().is_empty());
        assert!(kind.icon_name().ends_with("-symbolic"));
    }
}

#[test]
fn files_classified_by_mime() {
    assert_eq!(FileKind::from_mime(Some("image/png")), FileKind::Image);
    assert_eq!(FileKind::from_mime(Some("Image/PNG")), FileKind::Image);
    assert_eq!(FileKind::from_mime(Some("VIDEO/mp4")), FileKind::Video);
    assert_eq!(FileKind::from_mime(Some(" Image/png")), FileKind::Image);
    assert_eq!(FileKind::from_mime(Some("image/gif")), FileKind::Gif);
    assert_eq!(FileKind::from_mime(Some("video/mp4")), FileKind::Video);
    assert_eq!(FileKind::from_mime(Some("audio/ogg")), FileKind::Audio);
    assert_eq!(
        FileKind::from_mime(Some("application/pdf")),
        FileKind::Document
    );
    // Unknown or missing MIME types fall back to a document. The UI can't preview them.
    assert_eq!(FileKind::from_mime(Some("nonsense")), FileKind::Document);
    assert_eq!(FileKind::from_mime(None), FileKind::Document);
}

#[test]
fn gif_by_mime_or_name() {
    let kind = FileKind::picture;
    assert_eq!(kind(Some("image/png"), "a.png"), FileKind::Image);
    assert_eq!(kind(Some("image/gif"), "a.gif"), FileKind::Gif);
    assert_eq!(kind(Some("IMAGE/GIF"), "a"), FileKind::Gif);
    assert_eq!(kind(Some(" image/gif; q=1"), "a"), FileKind::Gif);
    // MIME type wins over the file name. WebP stays an image.
    assert_eq!(kind(Some("image/png"), "a.gif"), FileKind::Image);
    assert_eq!(kind(Some("image/webp"), "moving.webp"), FileKind::Image);
    assert_eq!(kind(None, "party.gif"), FileKind::Gif);
    assert_eq!(kind(None, "PARTY.GIF"), FileKind::Gif);
    assert_eq!(kind(Some(""), "party.gif"), FileKind::Gif);
    assert_eq!(kind(None, "party.png"), FileKind::Image);
    assert_eq!(kind(None, "party.gif.png"), FileKind::Image);
    assert_eq!(kind(None, "gif"), FileKind::Image);
    assert_eq!(kind(None, ""), FileKind::Image);
}

fn image_message(name: &str, mime: Option<&str>) -> MessageType {
    use matrix_sdk::ruma::events::room::message::ImageMessageEventContent;
    use matrix_sdk::ruma::events::room::ImageInfo;
    let mut content = ImageMessageEventContent::plain(
        name.to_owned(),
        matrix_sdk::ruma::mxc_uri!("mxc://hs/x").to_owned(),
    );
    if let Some(mime) = mime {
        let mut info = ImageInfo::new();
        info.mimetype = Some(mime.to_owned());
        content.info = Some(Box::new(info));
    }
    MessageType::Image(content)
}

fn kind_of(message: &MessageType) -> FileKind {
    attachment_fields(message).expect("an attachment").0
}

#[test]
fn image_message_kind_from_mime_or_name() {
    // Breve's GIF path sends an `m.image` of type `image/gif`.
    assert_eq!(
        kind_of(&image_message("party.gif", Some("image/gif"))),
        FileKind::Gif
    );
    assert_eq!(
        kind_of(&image_message("cat.png", Some("image/png"))),
        FileKind::Image
    );
    assert_eq!(kind_of(&image_message("party.gif", None)), FileKind::Gif);
    assert_eq!(kind_of(&image_message("cat", None)), FileKind::Image);
    assert_eq!(
        kind_of(&image_message("moving.webp", Some("image/webp"))),
        FileKind::Image
    );
}

#[test]
fn generic_file_mime_sets_kind() {
    use matrix_sdk::ruma::events::room::message::{FileInfo, FileMessageEventContent};
    let file = |mime: &str| {
        let mut content = FileMessageEventContent::plain(
            "x".to_owned(),
            matrix_sdk::ruma::mxc_uri!("mxc://hs/x").to_owned(),
        );
        let mut info = FileInfo::new();
        info.mimetype = Some(mime.to_owned());
        content.info = Some(Box::new(info));
        MessageType::File(content)
    };
    assert_eq!(kind_of(&file("image/gif")), FileKind::Gif);
    assert_eq!(kind_of(&file("image/png")), FileKind::Image);
    assert_eq!(kind_of(&file("application/pdf")), FileKind::Document);
}

#[test]
fn sticker_mime_picks_gif_or_image() {
    use matrix_sdk::ruma::events::room::ImageInfo;
    let sticker = |mime: Option<&str>| {
        let mut info = ImageInfo::new();
        info.mimetype = mime.map(ToOwned::to_owned);
        sticker_fields(&StickerEventContent::new(
            "wave".to_owned(),
            info,
            matrix_sdk::ruma::mxc_uri!("mxc://hs/x").to_owned(),
        ))
        .0
    };
    assert_eq!(sticker(Some("image/gif")), FileKind::Gif);
    assert_eq!(sticker(Some("image/png")), FileKind::Image);
    assert_eq!(sticker(None), FileKind::Image);
}

#[test]
fn export_files_gif_with_pictures() {
    assert_eq!(FileKind::Gif.id(), "gifs");
    assert_eq!(FileKind::Gif.export_id(), "images");
    for kind in [
        FileKind::Image,
        FileKind::Video,
        FileKind::Audio,
        FileKind::Document,
    ] {
        assert_eq!(kind.export_id(), kind.id());
    }
}

#[test]
fn gif_is_picture_to_viewer() {
    assert!(FileKind::Gif.is_image_or_gif());
    assert!(FileKind::Image.is_image_or_gif());
    assert!(!FileKind::Video.is_image_or_gif());
    assert!(!FileKind::Audio.is_image_or_gif());
    assert!(!FileKind::Document.is_image_or_gif());
}

#[test]
fn sizes_use_largest_sensible_unit() {
    assert_eq!(format_size(0), "0 bytes");
    assert_eq!(format_size(512), "512 bytes");
    assert_eq!(format_size(2048), "2.0\u{a0}KiB");
    assert_eq!(format_size(3_400_000), "3.2\u{a0}MiB");
    assert!(format_size(u64::MAX).ends_with("EiB"));
}

#[test]
fn caption_repeating_name_dropped() {
    assert_eq!(
        caption(Some("a note"), "pic.png"),
        Some("a note".to_owned())
    );
    assert_eq!(caption(Some("pic.png"), "pic.png"), None);
    assert_eq!(caption(Some("   "), "pic.png"), None);
    assert_eq!(caption(None, "pic.png"), None);
}

#[test]
fn nameless_attachment_gets_placeholder() {
    assert_eq!(fallback_name(String::new(), FileKind::Image), "Image");
    assert_eq!(fallback_name("  ".to_owned(), FileKind::Video), "Video");
    assert_eq!(fallback_name(String::new(), FileKind::Gif), "GIF");
    assert_eq!(
        fallback_name("a.pdf".to_owned(), FileKind::Document),
        "a.pdf"
    );
}

#[test]
fn dimensions_need_both_axes_nonzero() {
    let uint = |n: u32| matrix_sdk::ruma::UInt::from(n);
    assert_eq!(dimensions(Some(uint(4)), Some(uint(3))), Some((4, 3)));
    assert_eq!(dimensions(Some(uint(4)), None), None);
    assert_eq!(dimensions(None, Some(uint(3))), None);
    assert_eq!(dimensions(Some(uint(0)), Some(uint(3))), None);
}

fn caption_edit(id: &str, sender: &str, target: &str, caption: &str) -> AnySyncMessageLikeEvent {
    serde_json::from_value(serde_json::json!({
        "type": "m.room.message",
        "event_id": id,
        "sender": sender,
        "origin_server_ts": 5,
        "content": {
            "msgtype": "m.image",
            "body": "* x",
            "url": "mxc://hs/abc",
            "m.new_content": {
                "msgtype": "m.image",
                "body": caption,
                "filename": "pic.png",
                "url": "mxc://hs/abc"
            },
            "m.relates_to": { "rel_type": "m.replace", "event_id": target }
        }
    }))
    .expect("an edit event")
}

#[test]
fn sender_edit_sets_caption() {
    let mut edits = CaptionEdits::default();
    edits.note(&caption_edit(
        "$e2:example.org",
        "@alice:example.org",
        "$pic.png:example.org",
        "newest",
    ));
    edits.note(&caption_edit(
        "$e1:example.org",
        "@alice:example.org",
        "$pic.png:example.org",
        "older",
    ));
    edits.note(&caption_edit(
        "$e0:example.org",
        "@bob:example.org",
        "$other.png:example.org",
        "not his",
    ));
    let mut pic = file("pic.png", "Alice", 1, None);
    edits.apply(&mut pic);
    assert_eq!(pic.caption.as_deref(), Some("newest"));
    let mut other = file("other.png", "Alice", 1, None);
    other.caption = Some("kept".to_owned());
    edits.apply(&mut other);
    assert_eq!(other.caption.as_deref(), Some("kept"));
}

#[test]
fn file_name_edit_clears_caption() {
    let mut edits = CaptionEdits::default();
    edits.note(&caption_edit(
        "$e:example.org",
        "@alice:example.org",
        "$pic.png:example.org",
        "pic.png",
    ));
    let mut pic = file("pic.png", "Alice", 1, None);
    pic.caption = Some("old".to_owned());
    edits.apply(&mut pic);
    assert_eq!(pic.caption, None);
}

#[test]
fn newest_caption_edit_survives_absorb() {
    let mut held = CaptionEdits::default();
    held.note(&caption_edit(
        "$e2:example.org",
        "@alice:example.org",
        "$pic.png:example.org",
        "newest",
    ));
    let mut later = CaptionEdits::default();
    later.note(&caption_edit(
        "$e1:example.org",
        "@alice:example.org",
        "$pic.png:example.org",
        "older",
    ));
    held.absorb(later);
    let mut pic = file("pic.png", "Alice", 1, None);
    held.apply(&mut pic);
    assert_eq!(pic.caption.as_deref(), Some("newest"));
}

#[test]
fn cycle_of_tokens_ends_scan() {
    let mut seen = std::collections::HashSet::from(["t0".to_owned()]);
    assert!(!captions::repeats(Some("t1"), &mut seen));
    assert!(!captions::repeats(Some("t2"), &mut seen));
    assert!(captions::repeats(Some("t1"), &mut seen));
    assert!(captions::repeats(Some("t0"), &mut seen));
    assert!(!captions::repeats(None, &mut seen));
}
