use matrix_sdk::ruma::room_id;

#[test]
fn gif_with_parameters_animated() {
    assert!(super::is_animated(Some("image/gif; x=y"), "a"));
    assert!(super::is_animated(Some(" IMAGE/GIF "), "a"));
    assert!(!super::is_animated(Some("image/png"), "a"));
    assert!(super::is_animated(None, "A.GIF"));
}
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::async_test;

use super::*;
use crate::domain::media_preview::{Config, MediaPolicy};

#[async_test]
async fn test_hidden_image_waits_for_click() {
    let server = MatrixMockServer::new().await;
    let room = crate::test_support::mock_joined_room(&server, room_id!("!room:localhost")).await;
    let item = glib::Object::new::<TimelineItemObject>();

    assert!(!item.media_shown(&room), "settings unknown");
    assert!(!item.media_hidden(), "no button");

    crate::matrix::media_preview::hold(Config {
        media: MediaPolicy::Never,
        invite_avatars: true,
    });
    assert!(!item.media_shown(&room));
    assert!(item.media_hidden(), "button shown");

    item.imp().media_revealed.set(true);
    assert!(item.media_shown(&room), "click reveals");
    assert!(!item.media_hidden());

    item.forget_reveal();
    assert!(!item.media_shown(&room), "other image hidden");
    item.set_is_own(true);
    assert!(item.media_shown(&room), "your own image shows");
    assert!(!item.media_hidden());
}

// A stale deferral mark makes `media_settled` turn away every later fetch, reveals included.
#[async_test]
async fn test_deferral_releases_hidden_image() {
    let server = MatrixMockServer::new().await;
    let room = crate::test_support::mock_joined_room(&server, room_id!("!room:localhost")).await;
    crate::matrix::media_preview::hold(Config {
        media: MediaPolicy::Never,
        invite_avatars: true,
    });
    let item = glib::Object::new::<TimelineItemObject>();
    item.set_media_deferred(true);

    item.start_media_fetch(room);

    assert!(!item.media_deferred());
}

#[test]
fn arming_retry_clears_guard() {
    let item = glib::Object::new::<TimelineItemObject>();
    let imp = item.imp();
    imp.media_attempts.set(3);
    imp.media_deferrals.set(4);
    imp.media_defer_rounds.set(16);
    imp.media_in_flight.set(true);
    item.set_media_failed(true);
    item.set_media_deferred(true);

    item.arm_for_retry();

    assert!(!imp.media_in_flight.get(), "in-flight guard cleared");
    assert_eq!(imp.media_attempts.get(), 0);
    assert_eq!(imp.media_deferrals.get(), 0);
    assert_eq!(imp.media_defer_rounds.get(), 0);
    assert!(!item.media_failed());
    assert!(!item.media_deferred());
}

fn plain(uri: &str) -> MediaSource {
    MediaSource::Plain(matrix_sdk::ruma::OwnedMxcUri::from(uri))
}

fn uris(requests: &[MediaRequestParameters]) -> Vec<String> {
    requests
        .iter()
        .map(|request| match &request.source {
            MediaSource::Plain(uri) => uri.to_string(),
            MediaSource::Encrypted(file) => file.url.to_string(),
        })
        .collect()
}

#[test]
fn changed_image_source_is_stale() {
    assert!(!media_is_stale(Some("mxc://s/a"), Some("mxc://s/a")));
    assert!(media_is_stale(Some("mxc://s/a"), Some("mxc://s/b")));
    assert!(media_is_stale(Some("mxc://s/a"), None));
    assert!(!media_is_stale(None, Some("mxc://s/a")));
    assert!(!media_is_stale(None, None));
}

const BOX: (u32, u32) = (420, 340);

fn thumb(uri: &str, size: Option<(u32, u32)>) -> Thumbnail {
    Thumbnail {
        source: plain(uri),
        size,
    }
}

// Some servers refuse to scale a remote original but still serve the declared thumbnail mxc.
#[test]
fn declared_thumbnail_tried_before_source() {
    let requests = media_candidates(
        plain("mxc://s/full"),
        Some(thumb("mxc://s/thumb", Some((800, 600)))),
        false,
        BOX,
        1,
    );
    assert_eq!(uris(&requests), ["mxc://s/thumb", "mxc://s/full"]);
    assert!(matches!(requests[0].format, MediaFormat::File));
    assert!(matches!(requests[1].format, MediaFormat::Thumbnail(_)));
}

#[test]
fn plain_image_asks_server_scale() {
    let requests = media_candidates(plain("mxc://s/full"), None, false, BOX, 1);
    assert_eq!(uris(&requests), ["mxc://s/full"]);
    assert!(matches!(requests[0].format, MediaFormat::Thumbnail(_)));
}

#[test]
fn small_unsized_thumbnail_goes_last() {
    for size in [Some((320, 240)), Some((800, 600)), None] {
        let requests = media_candidates(
            plain("mxc://s/full"),
            Some(thumb("mxc://s/thumb", size)),
            false,
            BOX,
            2,
        );
        assert_eq!(
            uris(&requests),
            ["mxc://s/full", "mxc://s/thumb"],
            "{size:?}"
        );
    }
    let requests = media_candidates(
        plain("mxc://s/full"),
        Some(thumb("mxc://s/thumb", Some((1000, 500)))),
        false,
        BOX,
        2,
    );
    assert_eq!(uris(&requests), ["mxc://s/thumb", "mxc://s/full"]);
}

#[test]
fn server_thumbnail_follows_screen_scale() {
    for (scale, want) in [(1, (800, 600)), (2, (840, 680)), (3, (1260, 1020))] {
        let requests = media_candidates(plain("mxc://s/full"), None, false, BOX, scale);
        let MediaFormat::Thumbnail(settings) = &requests[0].format else {
            panic!("a server thumbnail");
        };
        assert_eq!(
            (
                u32::try_from(settings.width).unwrap(),
                u32::try_from(settings.height).unwrap()
            ),
            want
        );
    }
}

#[test]
fn gif_skips_thumbnail_fetches_file() {
    let requests = media_candidates(
        plain("mxc://s/gif"),
        Some(thumb("mxc://s/thumb", Some((800, 600)))),
        true,
        BOX,
        1,
    );
    assert_eq!(uris(&requests), ["mxc://s/gif"]);
    assert!(matches!(requests[0].format, MediaFormat::File));
}

fn encrypted(uri: &str) -> MediaSource {
    serde_json::from_value(serde_json::json!({
        "file": {
            "url": uri,
            "key": {"kty": "oct", "key_ops": ["encrypt", "decrypt"], "alg": "A256CTR",
                    "k": "qcHVMSgYg-71CauWBezXI5qkaRb0LuIt-Wx5kIaHMIA", "ext": true},
            "iv": "X85+XgHN+HEAAAAAAAAAAA",
            "hashes": {"sha256": "5qG4fFnbbVdlAB1Q72JDKwCagV6Dbkx9uds4rSak37c"},
            "v": "v2"
        }
    }))
    .expect("an encrypted source")
}

#[test]
fn encrypted_file_follows_thumbnail() {
    let requests = media_candidates(
        encrypted("mxc://s/full"),
        Some(thumb("mxc://s/thumb", Some((800, 600)))),
        false,
        BOX,
        1,
    );
    assert_eq!(uris(&requests), ["mxc://s/thumb", "mxc://s/full"]);
    assert!(requests
        .iter()
        .all(|request| matches!(request.format, MediaFormat::File)));
}

#[test]
fn declared_thumbnail_downloaded_unscaled() {
    let requests = media_candidates(
        plain("mxc://s/full"),
        Some(thumb("mxc://s/thumb", Some((800, 600)))),
        false,
        BOX,
        1,
    );
    assert!(
        matches!(requests[0].format, MediaFormat::File),
        "small image: File format"
    );
}

#[test]
fn encrypted_thumbnail_fills_box() {
    let encrypted = encrypted("mxc://s/full");
    let requests = media_candidates(
        encrypted.clone(),
        Some(thumb("mxc://s/thumb", Some((800, 600)))),
        false,
        BOX,
        2,
    );
    assert_eq!(uris(&requests), ["mxc://s/thumb", "mxc://s/full"]);
    // Too small even at scale 1. The original goes first.
    let requests = media_candidates(
        encrypted,
        Some(thumb("mxc://s/thumb", Some((320, 240)))),
        false,
        BOX,
        2,
    );
    assert_eq!(uris(&requests), ["mxc://s/full", "mxc://s/thumb"]);
}

#[test]
fn settled_image_waits_own_retry() {
    let (key, other) = (Some("mxc://a/b"), Some("mxc://a/c"));
    assert!(super::media_settled(true, false, key, key));
    assert!(super::media_settled(false, true, key, key));
    assert!(!super::media_settled(true, true, key, other));
    assert!(!super::media_settled(false, false, key, key));
}

#[test]
fn cooldown_failure_refunds_spent_only() {
    use std::time::Duration;
    let cooldown = Some(Duration::from_secs(30));
    assert_eq!(
        super::failed_retry_wait(0, cooldown),
        Duration::from_secs(30)
    );
    assert_eq!(super::failed_retry_wait(0, None), Duration::from_secs(1));
    assert_eq!(
        super::failed_retry_wait(6, cooldown),
        Duration::from_secs(64)
    );
    assert_eq!(super::refunded(2, true), 1);
    assert_eq!(super::refunded(2, false), 2);
}
