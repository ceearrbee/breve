use super::{
    position_of, quiet_original, scans_for, seeks_older, seeks_older_for, step, visual_media,
    wants_older, within_budget, MAX_SEEKS,
};

#[test]
fn local_echo_starts_no_scan() {
    assert!(!scans_for(""));
    assert!(scans_for("$e:example.org"));
}

#[test]
fn older_item_searched_by_page() {
    assert!(seeks_older(false, Some("t"), 1));
    assert!(!seeks_older(true, Some("t"), 1), "found");
    assert!(!seeks_older(false, None, 1), "start of history");
    assert!(!seeks_older(false, Some("t"), MAX_SEEKS), "the bound");
    assert!(
        !seeks_older_for("", false, Some("t"), 1),
        "no seek without ID"
    );
    assert!(seeks_older_for("$a", false, Some("t"), 1));
}
use crate::matrix::{FileKind, RoomFile};

#[test]
fn stepped_video_waits_chosen_plays() {
    use super::{plays_on_landing, Reach};
    assert!(plays_on_landing(Reach::Opened));
    assert!(plays_on_landing(Reach::Shown));
    assert!(!plays_on_landing(Reach::Stepped));
}

#[test]
fn hidden_notice_follows_kind() {
    use super::hidden_notice;
    assert_eq!(
        hidden_notice(FileKind::Video).icon,
        "video-x-generic-symbolic"
    );
    assert_eq!(
        hidden_notice(FileKind::Image).icon,
        "image-x-generic-symbolic"
    );
    assert_eq!(
        hidden_notice(FileKind::Gif).icon,
        "image-x-generic-symbolic"
    );
}

fn file(event_id: Option<&str>, kind: FileKind, timestamp_ms: u64) -> RoomFile {
    RoomFile {
        event_id: event_id.map(str::to_owned),
        sender: String::new(),
        sender_id: String::new(),
        timestamp_ms,
        kind,
        file_name: String::new(),
        mime: None,
        size: None,
        caption: None,
        source: matrix_sdk::ruma::events::room::MediaSource::Plain(
            matrix_sdk::ruma::mxc_uri!("mxc://hs/x").to_owned(),
        ),
        thumbnail_source: None,
        dimensions: None,
        duration: None,
        voice: false,
        sticker: false,
    }
}

#[test]
fn viewer_lists_media_oldest_first() {
    let files = visual_media(vec![
        file(Some("$c"), FileKind::Image, 30),
        file(Some("$d"), FileKind::Document, 20),
        file(Some("$a"), FileKind::Video, 10),
        file(None, FileKind::Image, 5),
    ]);
    let ids: Vec<_> = files.iter().filter_map(|f| f.event_id.as_deref()).collect();
    assert_eq!(ids, ["$a", "$c"]);
    assert_eq!(position_of(&files, "$c"), Some(1));
    assert_eq!(position_of(&files, "$d"), None);
}

#[test]
fn viewer_treats_gif_as_picture() {
    let files = visual_media(vec![
        file(Some("$g"), FileKind::Gif, 20),
        file(Some("$i"), FileKind::Image, 10),
        file(None, FileKind::Gif, 5),
    ]);
    let ids: Vec<_> = files.iter().filter_map(|f| f.event_id.as_deref()).collect();
    assert_eq!(ids, ["$i", "$g"]);
    let mut gif = file(Some("$g"), FileKind::Gif, 1);
    gif.size = Some(100 * 1024 * 1024 + 1);
    assert!(!within_budget(&gif), "a GIF has the budget of a picture");
    gif.size = None;
    assert!(!quiet_original(&gif));
}

#[test]
fn hidden_item_waits_for_show() {
    use super::previews_at_once;
    assert!(previews_at_once(Some(true), false, false));
    assert!(!previews_at_once(Some(false), false, false));
    assert!(
        !previews_at_once(None, false, false),
        "unknown settings: no preview"
    );
    assert!(
        previews_at_once(Some(false), true, false),
        "the reader opened it"
    );
    assert!(
        previews_at_once(Some(false), false, true),
        "the reader showed it"
    );
    assert!(previews_at_once(None, false, true));
}

#[test]
fn viewer_includes_only_sent_media() {
    use super::in_viewer;
    assert!(in_viewer(&file(Some("$a"), FileKind::Image, 1)));
    assert!(in_viewer(&file(Some("$a"), FileKind::Gif, 1)));
    assert!(in_viewer(&file(Some("$a"), FileKind::Video, 1)));
    assert!(!in_viewer(&file(Some("$a"), FileKind::Audio, 1)));
    assert!(!in_viewer(&file(Some("$a"), FileKind::Document, 1)));
    assert!(!in_viewer(&file(None, FileKind::Image, 1)));
}

#[test]
fn step_stops_at_each_end() {
    assert_eq!(step(0, 3, -1), None);
    assert_eq!(step(0, 3, 1), Some(1));
    assert_eq!(step(2, 3, 1), None);
    assert_eq!(step(1, 3, -1), Some(0));
}

#[test]
fn oldest_item_loads_until_start() {
    assert!(wants_older(1, false));
    assert!(!wants_older(1, true), "scan at start");
    assert!(!wants_older(10, false));
}

#[test]
fn picture_over_budget_skipped() {
    let mut picture = file(Some("$a"), FileKind::Image, 1);
    assert!(within_budget(&picture), "unknown size fetched");
    picture.size = Some(100 * 1024 * 1024);
    assert!(within_budget(&picture));
    picture.size = Some(100 * 1024 * 1024 + 1);
    assert!(!within_budget(&picture));
    assert!(!quiet_original(&picture));
    let mut video = file(Some("$v"), FileKind::Video, 1);
    video.size = Some(u64::MAX);
    assert!(within_budget(&video), "video goes to file");
}

#[test]
fn only_still_image_loads_original() {
    let mut picture = file(Some("$a"), FileKind::Image, 1);
    assert!(quiet_original(&picture));
    for still in ["image/png", "image/webp", "image/jpeg"] {
        picture.mime = Some(still.to_owned());
        assert!(quiet_original(&picture), "{still}");
    }
    for moving in ["image/gif", "IMAGE/GIF", " image/gif ", "image/gif; x=y"] {
        picture.mime = Some(moving.to_owned());
        assert!(!quiet_original(&picture), "{moving}");
    }
    assert!(!quiet_original(&file(Some("$v"), FileKind::Video, 1)));
}

#[test]
fn late_fetch_lands_as_keep() {
    use super::{landing, Hold, Landing};
    for hold in [Hold::Nothing, Hold::OnFailure, Hold::Always] {
        assert_eq!(landing(false, false, hold), Landing::Keep);
        assert_eq!(landing(false, true, hold), Landing::Keep);
    }
}

#[test]
fn current_fetch_reports_failure() {
    use super::{landing, Hold, Landing};
    assert_eq!(landing(true, true, Hold::Nothing), Landing::Show);
    assert_eq!(landing(true, false, Hold::Nothing), Landing::Fail);
    assert_eq!(landing(true, false, Hold::OnFailure), Landing::Keep);
    assert_eq!(landing(true, true, Hold::OnFailure), Landing::Show);
    assert_eq!(landing(true, true, Hold::Always), Landing::Keep);
    assert_eq!(Hold::of(true, true), Hold::Always);
    assert_eq!(Hold::of(false, true), Hold::Nothing);
}

// A new factory would rebuild every cell and lose the strip's scroll position.
#[test]
fn settings_change_preserves_strip_position() {
    use gtk::prelude::*;
    skip_without_gtk!();
    let (_runtime, _server, room) = crate::test_support::mock_room();
    let parent = gtk::Window::new();
    let viewer = crate::chat::image_viewer::build_viewer(
        &parent,
        &gtk::gdk::Paintable::new_empty(1, 1),
        "",
        crate::chat::image_viewer::ViewerActions {
            save: None,
            open_external: None,
        },
    );
    let browse = std::rc::Rc::new(super::Browse::new(room, viewer, "$a".to_owned(), false));
    let before = browse.strip.factory();
    browse.media_settings_changed();
    assert_eq!(browse.strip.factory(), before, "strip factory unchanged");
    browse.window.destroy();
    parent.destroy();
}
