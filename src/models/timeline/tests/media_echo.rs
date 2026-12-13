//! The remote echo of a sent image puts a new source in the same row (`ReplacedLocalEvent`).

use crate::support::test_users::ALICE;
use gtk::subclass::prelude::ObjectSubclassIsExt;
use matrix_sdk::ruma::{event_id, mxc_uri};
use matrix_sdk_test::event_factory::EventFactory;

use super::TimelineItemObject;

const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0,
    0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

// Builds `$p` with its file at `url`, on the worker runtime.
fn picture_at(url: &'static str) -> std::sync::Arc<matrix_sdk_ui::timeline::TimelineItem> {
    let items = crate::support::runtime::block_on_worker(async move {
        let factory = EventFactory::new();
        super::sdk::timeline_items_with_event_in(false, move |b| {
            b.add_timeline_event(
                factory
                    .image(
                        "web.png".to_owned(),
                        matrix_sdk::ruma::OwnedMxcUri::from(url),
                    )
                    .sender(*ALICE)
                    .event_id(event_id!("$p")),
            )
        })
        .await
    });
    items
        .into_iter()
        .find(|item| item.as_event().is_some())
        .expect("the picture")
}

#[test]
fn new_source_renders_row_again() {
    let echo = picture_at("mxc://send-queue.localhost/txn");
    let remote = picture_at("mxc://localhost/web");
    let row = TimelineItemObject::new(&echo);
    let revision = row.revision();
    let mask = row.update(&remote);
    assert!(mask.content(), "content change flagged");
    assert_ne!(row.revision(), revision);
}

// The next `Set` would remove the stale image again. It must not land.
#[test]
fn stale_fetch_does_not_land() {
    if !crate::test_support::gtk_init_or_skip() {
        return;
    }
    let (_server, room) = crate::test_support::mock_room_on_worker();
    let row = TimelineItemObject::new(&picture_at("mxc://localhost/web"));
    let old = Some(mxc_uri!("mxc://send-queue.localhost/txn").to_string());
    let request = matrix_sdk::media::MediaRequestParameters {
        source: matrix_sdk::ruma::events::room::MediaSource::Plain(
            mxc_uri!("mxc://send-queue.localhost/txn").to_owned(),
        ),
        format: matrix_sdk::media::MediaFormat::File,
    };
    let landed = glib::MainContext::default().block_on(row.apply_fetched_media(
        PNG.to_vec(),
        old,
        "$p",
        (room.client(), request),
    ));
    assert!(!landed, "stale not landed");
    assert!(row.media_image().is_none(), "stale picture dropped");
}

#[test]
fn source_change_mid_decode_drops_picture() {
    if !crate::test_support::gtk_init_or_skip() {
        return;
    }
    let (_server, room) = crate::test_support::mock_room_on_worker();
    let old_url = "mxc://send-queue.localhost/txn";
    let row = TimelineItemObject::new(&picture_at(old_url));
    let old = row.current_media_key();
    let request = matrix_sdk::media::MediaRequestParameters {
        source: matrix_sdk::ruma::events::room::MediaSource::Plain(
            matrix_sdk::ruma::OwnedMxcUri::from(old_url),
        ),
        format: matrix_sdk::media::MediaFormat::File,
    };
    let context = glib::MainContext::default();
    let done = std::rc::Rc::new(std::cell::Cell::new(None));
    let landed = done.clone();
    let fetch = row.clone();
    let client = room.client();
    context.spawn_local(async move {
        let result = fetch
            .apply_fetched_media(PNG.to_vec(), old, "$p", (client, request))
            .await;
        landed.set(Some(result));
    });
    // After one loop turn, the future passes its key check and waits for the decode.
    context.iteration(false);
    assert!(done.get().is_none(), "decode pending");
    row.update(&picture_at("mxc://localhost/web"));
    row.imp().media_in_flight.set(true);
    row.imp().media_fetch_key.replace(row.current_media_key());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while done.get().is_none() && std::time::Instant::now() < deadline {
        crate::test_support::pump_for(std::time::Duration::from_millis(20));
    }
    assert!(done.get().is_some(), "decode done");
    assert!(row.media_image().is_none(), "stale picture dropped");
    assert!(row.imp().media_in_flight.get(), "new fetch in flight");
}

#[test]
fn undecodable_thumbnail_falls_back() {
    if !crate::test_support::gtk_init_or_skip() {
        return;
    }
    let (server, room) = crate::test_support::mock_room_on_worker();
    let _server = crate::support::runtime::block_on_worker(async move {
        use wiremock::matchers::{method, path_regex};
        use wiremock::{Mock, ResponseTemplate};
        // A server thumbnail of any size comes back as an HTML page instead of an image, on both
        // the authenticated and the legacy media paths.
        Mock::given(method("GET"))
            .and(path_regex("/thumbnail/"))
            .respond_with(
                ResponseTemplate::new(200).set_body_raw(b"<html>no</html>".to_vec(), "image/png"),
            )
            .mount(server.server())
            .await;
        Mock::given(method("GET"))
            .and(path_regex("/download/"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(PNG.to_vec(), "image/png"))
            .mount(server.server())
            .await;
        server
    });
    let row = TimelineItemObject::new(&picture_at("mxc://localhost/web"));
    crate::matrix::set_session_active(true);
    // The mock room's account settings aren't known yet. Reveal the media as a click would.
    row.imp().media_revealed.set(true);
    row.fetch_media(room);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while row.media_image().is_none() && std::time::Instant::now() < deadline {
        crate::test_support::pump_for(std::time::Duration::from_millis(50));
    }
    assert!(row.media_image().is_some(), "image loaded");
    assert!(!row.media_failed());
    assert!(!row.imp().media_in_flight.get());
}

// A `Set` with another image drops the old failure and deferral. No stale retry button shows.
#[test]
fn new_source_clears_failure() {
    let row = TimelineItemObject::new(&picture_at("mxc://localhost/broken"));
    row.imp().media_fetch_key.replace(row.current_media_key());
    row.set_media_failed(true);
    row.set_media_deferred(true);
    row.imp().media_deferrals.set(3);
    row.imp().media_attempts.set(3);
    row.update(&picture_at("mxc://localhost/web"));
    assert_eq!(row.imp().media_attempts.get(), 0, "attempt budget reset");
    assert!(!row.media_failed());
    assert!(!row.media_deferred());
    assert_eq!(row.imp().media_deferrals.get(), 0);
}

// A broken file isn't fetched in a loop.
#[test]
fn same_source_update_leaves_failure_set() {
    let row = TimelineItemObject::new(&picture_at("mxc://localhost/broken"));
    row.imp().media_fetch_key.replace(row.current_media_key());
    row.set_media_failed(true);
    row.update(&picture_at("mxc://localhost/broken"));
    assert!(row.media_failed());
}
