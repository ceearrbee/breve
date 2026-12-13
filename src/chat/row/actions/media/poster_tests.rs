//! A video poster waits for image autoload and the media settings, like an inline image.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use gtk::subclass::prelude::*;
use matrix_sdk::ruma::events::room::MediaSource;
use matrix_sdk::ruma::{owned_mxc_uri, room_id};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, Request, ResponseTemplate};

use crate::chat::row::ChatRow;
use crate::models::TimelineItemObject;

fn row_in_a_room() -> (ChatRow, MatrixMockServer, Arc<AtomicUsize>) {
    let downloads = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&downloads);
    let (server, room) =
        glib::MainContext::new().block_on(crate::test_support::on_runtime(async move {
            let server = MatrixMockServer::new().await;
            let room =
                crate::test_support::mock_joined_room(&server, room_id!("!poster:localhost")).await;
            Mock::given(method("GET"))
                .and(path_regex(r"/media/(download|thumbnail)/"))
                .respond_with(move |_: &Request| {
                    seen.fetch_add(1, Ordering::SeqCst);
                    ResponseTemplate::new(404).set_body_json(serde_json::json!({
                        "errcode": "M_NOT_FOUND", "error": "gone"
                    }))
                })
                .mount(server.server())
                .await;
            (server, room)
        }));
    // A media fetch waits for a signed-in session and for the media settings.
    crate::matrix::set_session_active(true);
    crate::matrix::media_preview::hold(crate::domain::media_preview::Config::default());
    let row = ChatRow::default();
    row.imp().room.replace(Some(room));
    (row, server, downloads)
}

fn ask_for_a_poster(row: &ChatRow) {
    let item = glib::Object::new::<TimelineItemObject>();
    let source = MediaSource::Plain(owned_mxc_uri!("mxc://localhost/poster"));
    row.fetch_video_poster(&item, source);
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
    while std::time::Instant::now() < deadline {
        crate::test_support::pump();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn autoload_off_fetches_no_poster() {
    skip_without_gtk!();
    let (row, _server, downloads) = row_in_a_room();
    crate::settings::IMAGE_AUTOLOAD_ENABLED.set(false);
    ask_for_a_poster(&row);
    crate::settings::IMAGE_AUTOLOAD_ENABLED.set(true);
    assert_eq!(downloads.load(Ordering::SeqCst), 0);
}

#[test]
fn autoload_on_fetches_poster() {
    skip_without_gtk!();
    let (row, _server, downloads) = row_in_a_room();
    crate::settings::IMAGE_AUTOLOAD_ENABLED.set(true);
    ask_for_a_poster(&row);
    assert!(downloads.load(Ordering::SeqCst) > 0);
}

#[test]
fn concurrent_clicks_fetch_file_once() {
    skip_without_gtk!();
    let (row, _server, downloads) = row_in_a_room();
    let file = || {
        Some((
            MediaSource::Plain(owned_mxc_uri!("mxc://localhost/twice")),
            "file.pdf".to_owned(),
        ))
    };
    let other = ChatRow::default();
    other.imp().room.replace(row.imp().room.borrow().clone());
    row.imp().media.replace(file());
    other.imp().media.replace(file());
    row.open_media_externally();
    other.open_media_externally();
    settle(500);
    let both = downloads.swap(0, Ordering::SeqCst);
    other.open_media_externally();
    settle(500);
    let one = downloads.load(Ordering::SeqCst);
    assert!(one > 0, "the download ran");
    assert_eq!(both, one, "two clicks, one download");
}

fn settle(millis: u64) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(millis);
    while std::time::Instant::now() < deadline {
        crate::test_support::pump();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

// The waveform calls play on each click and key, and presses during a load must not download again.
#[test]
fn playback_presses_start_one_download() {
    skip_without_gtk!();
    let (row, _server, downloads) = row_in_a_room();
    let imp = row.imp();
    imp.media.replace(Some((
        MediaSource::Plain(owned_mxc_uri!("mxc://localhost/voice")),
        "voice.ogg".to_owned(),
    )));
    imp.bound_item
        .replace(Some(glib::Object::new::<TimelineItemObject>()));

    row.play_media();
    assert!(imp.loading_playback.get());
    row.play_media();
    row.play_media();
    settle(500);
    let three_presses = downloads.load(Ordering::SeqCst);
    assert!(three_presses > 0, "press asks homeserver");
    assert!(!imp.loading_playback.get(), "failed load frees press");

    // A fourth press doubles the count only if the first three made a single download.
    row.play_media();
    settle(500);
    assert_eq!(
        downloads.load(Ordering::SeqCst),
        three_presses * 2,
        "three presses, one download"
    );
}

#[test]
fn hidden_poster_is_not_fetched() {
    skip_without_gtk!();
    let (row, _server, downloads) = row_in_a_room();
    crate::matrix::media_preview::hold(crate::domain::media_preview::Config {
        media: crate::domain::media_preview::MediaPolicy::Never,
        invite_avatars: true,
    });
    crate::settings::IMAGE_AUTOLOAD_ENABLED.set(true);
    ask_for_a_poster(&row);
    assert_eq!(downloads.load(Ordering::SeqCst), 0);
}
