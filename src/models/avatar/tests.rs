use std::time::Duration;

use gtk::prelude::PaintableExt;
use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::ruma::exports::http::StatusCode;

use super::{capped_size, decode_avatar, texture_capped};
use crate::matrix::media_limiter::fixtures::{api_error, limit_data, remote_refusal};

#[test]
fn deferred_image_stops_retrying() {
    use super::{retry_step, DeferredWhileQueued, RetryStep};

    let error = matrix_sdk::Error::UnknownError(Box::new(DeferredWhileQueued));
    assert_eq!(retry_step(&error, 0, 0), RetryStep::Stop);
}

#[test]
fn remote_refusal_is_not_retried() {
    use super::{retry_step, RetryStep};

    assert_eq!(retry_step(&remote_refusal(), 0, 0), RetryStep::Stop);
}

// After an upload the send queue re-keys the local echo, and the remote echo brings the new URL.
#[test]
fn retry_stops_for_missing_store_file() {
    use super::{retry_step, RetryStep};

    let error = matrix_sdk::Error::MediaStore(Box::new(
        matrix_sdk::media::store::MediaStoreError::InvalidData {
            details: "Media does not exist".to_owned(),
        },
    ));
    assert_eq!(retry_step(&error, 0, 0), RetryStep::Stop);
}

#[test]
fn transport_failure_retries_to_budget() {
    use super::{retry_step, RetryStep, MEDIA_RETRIES};

    let error = matrix_sdk::Error::UnknownError(Box::new(std::io::Error::new(
        std::io::ErrorKind::TimedOut,
        "media request timed out",
    )));
    let RetryStep::Retry(first) = retry_step(&error, 0, 0) else {
        panic!("a timeout is worth one more try");
    };
    let RetryStep::Retry(second) = retry_step(&error, 1, 0) else {
        panic!("and one more after that");
    };
    assert!(second > first, "the backoff grows");
    assert_eq!(
        retry_step(&error, MEDIA_RETRIES, 0),
        RetryStep::Stop,
        "the budget is bounded"
    );
}

#[test]
fn own_rate_limit_cools_stops() {
    use super::{retry_step, RetryStep, MEDIA_RATE_LIMIT_ROUNDS};

    let error = api_error(
        StatusCode::TOO_MANY_REQUESTS,
        ErrorKind::LimitExceeded(limit_data(None)),
        "Too Many Requests",
    );
    assert_eq!(retry_step(&error, 0, 0), RetryStep::CoolDown);
    assert_eq!(
        retry_step(&error, 0, MEDIA_RATE_LIMIT_ROUNDS),
        RetryStep::Stop
    );
}

#[test]
fn not_found_answer_stops_retries() {
    use super::{retry_step, RetryStep};

    let error = api_error(StatusCode::NOT_FOUND, ErrorKind::NotFound, "Not found");
    assert_eq!(retry_step(&error, 0, 0), RetryStep::Stop);
}

#[test]
fn only_asking_avatar_spends_attempt() {
    use super::{outcome_spends_attempt, Deferral, ImageFetch};

    let waited = ImageFetch::Deferred(Deferral::waiting(Duration::from_secs(30)));
    let refused = ImageFetch::Deferred(Deferral::refused(Duration::from_secs(30)));

    assert!(!outcome_spends_attempt(&waited));
    assert!(outcome_spends_attempt(&refused));
    assert!(outcome_spends_attempt(&ImageFetch::Failed));
    assert!(outcome_spends_attempt(&ImageFetch::Loaded(Vec::new())));
}

#[test]
fn only_deferral_has_retry_delay() {
    use super::{outcome_deferral, Deferral, ImageFetch};

    let deferred = ImageFetch::Deferred(Deferral::waiting(Duration::from_secs(7)));
    assert_eq!(
        outcome_deferral(&deferred).map(|deferral| deferral.retry_after),
        Some(Duration::from_secs(7))
    );
    assert!(outcome_deferral(&ImageFetch::Failed).is_none());
    assert!(outcome_deferral(&ImageFetch::Loaded(Vec::new())).is_none());
}

#[tokio::test]
async fn retry_stops_on_session_end() {
    use std::cell::Cell;

    use super::{with_media_permit_retry, HostTurn, THUMBNAIL_PATIENCE};
    use crate::matrix::set_session_active;

    set_session_active(false);
    let calls = Cell::new(0u8);
    let result = with_media_permit_retry(&HostTurn::default(), THUMBNAIL_PATIENCE, || {
        calls.set(calls.get() + 1);
        std::future::ready(Ok::<u8, matrix_sdk::Error>(1))
    })
    .await;
    assert!(result.is_err(), "dead session");
    assert_eq!(calls.get(), 0, "no request");

    set_session_active(true);
    let result = with_media_permit_retry(&HostTurn::default(), THUMBNAIL_PATIENCE, || {
        calls.set(calls.get() + 1);
        std::future::ready(Ok::<u8, matrix_sdk::Error>(1))
    })
    .await;
    assert!(result.is_ok());
    assert_eq!(calls.get(), 1);
    set_session_active(false);
}

#[tokio::test]
async fn refusal_not_retried_in_fetch() {
    use std::cell::Cell;

    use matrix_sdk::ruma::api::client::uiaa::UiaaResponse;
    use matrix_sdk::ruma::api::error::{
        ErrorBody, ErrorKind, FromHttpResponseError, LimitExceededErrorData, StandardErrorBody,
    };
    use matrix_sdk::ruma::exports::http::StatusCode;
    use matrix_sdk::HttpError;

    use super::{with_media_permit_retry, HostTurn, THUMBNAIL_PATIENCE};
    use crate::matrix::set_session_active;

    set_session_active(true);
    let calls = Cell::new(0u8);
    let result = with_media_permit_retry(&HostTurn::default(), THUMBNAIL_PATIENCE, || {
        calls.set(calls.get() + 1);
        let body = ErrorBody::Standard(StandardErrorBody::new(
            ErrorKind::LimitExceeded(LimitExceededErrorData::new()),
            "Rate Limited".to_owned(),
        ));
        let error = matrix_sdk::Error::Http(Box::new(HttpError::from(Box::new(
            FromHttpResponseError::Server(UiaaResponse::MatrixError(
                body.into_error(StatusCode::INTERNAL_SERVER_ERROR),
            )),
        ))));
        std::future::ready(Err::<u8, matrix_sdk::Error>(error))
    })
    .await;
    assert!(result.is_err());
    assert_eq!(calls.get(), 1, "a refusal costs one request, not three");
    set_session_active(false);
}

#[tokio::test]
async fn retry_goes_to_queue_back() {
    use std::cell::{Cell, RefCell};

    use super::{with_media_permit_retry, HostTurn, THUMBNAIL_PATIENCE};
    use crate::matrix::set_session_active;

    set_session_active(true);
    let order = RefCell::new(Vec::new());
    let gate = std::sync::Arc::new(tokio::sync::Mutex::new(()));
    let turn = || HostTurn {
        uri: None,
        gate: Some(gate.clone()),
    };

    let attempts = Cell::new(0u8);
    let (slow_turn, sibling_turn) = (turn(), turn());
    let slow = with_media_permit_retry(&slow_turn, THUMBNAIL_PATIENCE, || {
        attempts.set(attempts.get() + 1);
        order.borrow_mut().push(format!("slow{}", attempts.get()));
        std::future::ready(if attempts.get() == 1 {
            Err(matrix_sdk::Error::UnknownError(Box::new(
                std::io::Error::other("connection reset"),
            )))
        } else {
            Ok(1u8)
        })
    });
    let sibling = async {
        tokio::time::sleep(Duration::from_millis(10)).await;
        with_media_permit_retry(&sibling_turn, THUMBNAIL_PATIENCE, || {
            order.borrow_mut().push("sibling".to_owned());
            std::future::ready(Ok::<u8, matrix_sdk::Error>(2))
        })
        .await
    };
    let (slow, sibling) = tokio::join!(slow, sibling);
    assert!(slow.is_ok() && sibling.is_ok());
    assert_eq!(
        order.into_inner(),
        ["slow1", "sibling", "slow2"],
        "sibling runs between attempts"
    );
    set_session_active(false);
}

#[tokio::test]
async fn timeout_retried_with_flag_only() {
    use std::cell::Cell;

    use super::{timed_out, with_media_permit_retry, HostTurn, Patience};
    use crate::matrix::set_session_active;

    set_session_active(true);
    let quick = |retry_timeout| Patience {
        timeout: Duration::from_millis(5),
        retry_timeout,
        hold_turn: false,
    };
    for (retry_timeout, expected) in [(false, 1u8), (true, 3)] {
        let calls = Cell::new(0u8);
        let result = with_media_permit_retry(&HostTurn::default(), quick(retry_timeout), || {
            calls.set(calls.get() + 1);
            async {
                tokio::time::sleep(Duration::from_secs(5)).await;
                Ok::<u8, matrix_sdk::Error>(1)
            }
        })
        .await;
        assert!(result.as_ref().is_err_and(timed_out), "{result:?}");
        assert_eq!(calls.get(), expected, "retry_timeout {retry_timeout}");
    }
    set_session_active(false);
}

#[tokio::test]
async fn file_download_leaves_host_free() {
    use std::cell::RefCell;

    use super::{with_media_permit_retry, HostTurn, FILE_PATIENCE, THUMBNAIL_PATIENCE};
    use crate::matrix::set_session_active;

    set_session_active(true);
    let order = RefCell::new(Vec::new());
    let gate = std::sync::Arc::new(tokio::sync::Mutex::new(()));
    let turn = || HostTurn {
        uri: None,
        gate: Some(gate.clone()),
    };
    let (file_turn, sibling_turn) = (turn(), turn());
    let file = with_media_permit_retry(&file_turn, FILE_PATIENCE, || async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        order.borrow_mut().push("file");
        Ok::<u8, matrix_sdk::Error>(1)
    });
    let sibling = async {
        tokio::time::sleep(Duration::from_millis(10)).await;
        with_media_permit_retry(&sibling_turn, THUMBNAIL_PATIENCE, || {
            order.borrow_mut().push("thumbnail");
            std::future::ready(Ok::<u8, matrix_sdk::Error>(2))
        })
        .await
    };
    let (file, sibling) = tokio::join!(file, sibling);
    assert!(file.is_ok() && sibling.is_ok());
    assert_eq!(order.into_inner(), ["thumbnail", "file"]);
    set_session_active(false);
}

#[test]
fn merged_deferral_takes_soonest() {
    use super::Deferral;

    let waiting = Deferral::waiting(Duration::from_secs(30));
    let refused = Deferral::refused(Duration::from_secs(90));
    let merged = waiting.soonest(refused);
    assert_eq!(merged.retry_after, Duration::from_secs(30));
    assert!(merged.asked, "request spent");
    assert!(!waiting.soonest(Deferral::waiting(Duration::ZERO)).asked);
}

use super::should_fetch_media;

#[test]
fn thumbnails_fall_back_to_file() {
    use matrix_sdk::media::{MediaThumbnailSettings, UniqueKey};
    use matrix_sdk::ruma::api::client::media::get_content_thumbnail::v3::Method;
    use matrix_sdk::ruma::events::room::MediaSource;
    use matrix_sdk::ruma::{OwnedMxcUri, UInt};

    use super::{full_file_fallback, MediaFormat, MediaRequestParameters};

    let source = MediaSource::Plain(OwnedMxcUri::from("mxc://example.org/abc"));
    let thumb = MediaRequestParameters {
        source: source.clone(),
        format: MediaFormat::Thumbnail(MediaThumbnailSettings::with_method(
            Method::Scale,
            UInt::from(800u32),
            UInt::from(600u32),
        )),
    };
    let fallback = full_file_fallback(&thumb).expect("thumbnail has a fallback");
    assert!(matches!(fallback.format, MediaFormat::File));
    assert_eq!(fallback.source.unique_key(), source.unique_key());

    let file = MediaRequestParameters {
        source,
        format: MediaFormat::File,
    };
    assert!(full_file_fallback(&file).is_none());
}

#[test]
fn oversize_image_capped_small_kept() {
    assert_eq!(capped_size(4000, 3000, 1280), Some((1280, 960)));
    assert_eq!(capped_size(3000, 4000, 1280), Some((960, 1280)));
    // A panorama's short edge never rounds down to nothing.
    assert_eq!(capped_size(20_000, 100, 1280), Some((1280, 6)));
    assert_eq!(capped_size(100_000, 1, 256), Some((256, 1)));
    assert_eq!(capped_size(1280, 960, 1280), None);
    assert_eq!(capped_size(64, 64, 1280), None);
    // Zero or negative sizes are left to the decoder.
    assert_eq!(capped_size(0, 0, 1280), None);
    assert_eq!(capped_size(-1, 100, 1280), None);
}

#[test]
fn texture_holds_cap_and_aspect() {
    skip_without_gtk!();
    let pixbuf = gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, 512, 128)
        .expect("a test pixbuf");
    pixbuf.fill(0x00ff_00ff);
    let bytes = pixbuf
        .save_to_bufferv("png", &[])
        .expect("the pixbuf saves as PNG");
    let capped = texture_capped(&bytes, 256).expect("the PNG decodes");
    assert_eq!(capped.intrinsic_width(), 256);
    assert_eq!(capped.intrinsic_height(), 64);
    let kept = texture_capped(&bytes, 1280).expect("the PNG decodes");
    assert_eq!(kept.intrinsic_width(), 512);
    assert_eq!(kept.intrinsic_height(), 128);
    // Bytes that aren't an image give None, not a panic.
    assert!(texture_capped(b"not an image", 256).is_none());
}

#[test]
fn oversize_picture_refused() {
    assert!(!crate::support::image_size::too_many_pixels(8000, 8000));
    assert!(crate::support::image_size::too_many_pixels(8001, 8000));
    assert!(crate::support::image_size::too_many_pixels(
        i32::MAX,
        i32::MAX
    ));
}

// 8000x8000 pixels is a 256 MB texture.
#[test]
fn full_decode_has_lower_limit() {
    assert!(!super::too_many_unscaled(4000, 4000));
    assert!(super::too_many_unscaled(4001, 4000));
    assert!(super::too_many_unscaled(8000, 8000));
    assert!(super::too_many_unscaled(i32::MAX, i32::MAX));
}

#[test]
fn small_file_huge_size_undecoded() {
    skip_without_gtk!();
    let pixbuf = gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, 1, 1)
        .expect("a test pixbuf");
    let mut bytes = pixbuf
        .save_to_bufferv("png", &[])
        .expect("the pixbuf saves as PNG");
    // IHDR: length at 8, type at 12, width at 16, height at 20, CRC at 29.
    bytes[16..20].copy_from_slice(&30_000_u32.to_be_bytes());
    bytes[20..24].copy_from_slice(&30_000_u32.to_be_bytes());
    let crc = crc32(&bytes[12..29]);
    bytes[29..33].copy_from_slice(&crc.to_be_bytes());
    assert_eq!(
        crate::support::image_size::header_size(&bytes),
        Some((30_000, 30_000))
    );
    assert!(super::pixbuf_capped(&bytes, 256).is_none());
    assert!(texture_capped(&bytes, 256).is_none());
}

#[test]
fn huge_gif_refused_from_header() {
    skip_without_gtk!();
    let gif = b"GIF89a\x30\x75\x30\x75\x80\0\0\0\0\0\xff\xff\xff;";
    assert_eq!(
        crate::support::image_size::header_size(gif),
        Some((30_000, 30_000))
    );
    assert!(!crate::support::image_size::decodable_size(gif));
    assert!(super::pixbuf_capped(gif, 256).is_none());
    assert!(texture_capped(gif, 256).is_none());
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[tokio::test]
async fn picture_size_read_from_header() {
    let pixbuf = gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, 300, 120)
        .expect("a test pixbuf");
    let bytes = pixbuf
        .save_to_bufferv("png", &[])
        .expect("the pixbuf saves as PNG");
    assert_eq!(
        crate::support::image_size::image_size(&bytes).await,
        Some((300, 120))
    );
    assert_eq!(
        crate::support::image_size::image_size(b"not an image").await,
        None
    );
}

#[test]
fn same_bytes_share_texture() {
    skip_without_gtk!();
    let pixbuf = gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, 64, 64)
        .expect("a test pixbuf");
    pixbuf.fill(0x3584_e4ff);
    let bytes = pixbuf
        .save_to_bufferv("png", &[])
        .expect("the pixbuf saves as PNG");
    let ctx = glib::MainContext::new();
    let first = ctx
        .block_on(decode_avatar(bytes.clone()))
        .expect("the avatar decodes");
    let second = ctx
        .block_on(decode_avatar(bytes))
        .expect("the avatar decodes again");
    // Paintable equality is object identity. Equal means one shared texture.
    assert_eq!(first, second, "shared texture");
}

#[test]
fn fetch_stops_loaded_or_spent() {
    assert!(should_fetch_media(false, 0, 3));
    assert!(should_fetch_media(false, 2, 3));
    assert!(!should_fetch_media(false, 3, 3)); // budget spent
    assert!(!should_fetch_media(true, 0, 3)); // already loaded

    assert!(!should_fetch_media(false, 4, 3), "over budget stays spent");
    assert!(!should_fetch_media(true, 3, 3));
}

#[tokio::test]
async fn uncached_member_asks_profile() {
    use matrix_sdk::ruma::{room_id, user_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;

    use super::{member_avatar_synced_outcome, ImageFetch};

    let server = MatrixMockServer::new().await;
    let room = crate::test_support::mock_joined_room(&server, room_id!("!pic:localhost")).await;
    server.mock_get_members().error500().expect(0).mount().await;
    // The profile avatar cache needs a live session.
    crate::matrix::set_session_active(true);
    let known = user_id!("@plain:localhost");
    server
        .mock_get_profile(known)
        .ok_with_fields(Vec::new())
        .expect(1)
        .mount()
        .await;
    let down = user_id!("@down:localhost");
    server.mock_get_profile(down).error500().mount().await;

    for _ in 0..2 {
        let outcome = member_avatar_synced_outcome(&room, known).await;
        assert!(matches!(outcome, ImageFetch::Failed), "no picture is final");
    }
    let outcome = member_avatar_synced_outcome(&room, down).await;
    assert!(
        matches!(outcome, ImageFetch::Deferred(_)),
        "a failed request defers"
    );
}

#[test]
fn cache_drops_oldest_at_limit() {
    use super::{avatar_key, AvatarCache, AVATAR_CACHE_LIMIT};

    let tile: gtk::gdk::Paintable = gtk::gdk::Paintable::new_empty(4, 4);
    let mut cache = AvatarCache::default();
    let keys: Vec<_> = (0..=AVATAR_CACHE_LIMIT)
        .map(|n| avatar_key(&n.to_le_bytes()))
        .collect();
    for key in &keys {
        cache.insert(*key, tile.clone(), 0);
    }
    assert!(cache.get(&keys[0]).is_none(), "the oldest went");
    assert!(cache.get(&keys[AVATAR_CACHE_LIMIT]).is_some());
    assert_eq!(cache.paintables.len(), AVATAR_CACHE_LIMIT);
    assert_ne!(avatar_key(b"one"), avatar_key(b"two"));
    assert_eq!(avatar_key(b"ab"), avatar_key(b"ab"));
}

#[test]
fn avatar_cache_bounds_animation_files() {
    use super::{avatar_key, AvatarCache, AVATAR_CACHE_KEPT_BYTES};

    let tile: gtk::gdk::Paintable = gtk::gdk::Paintable::new_empty(4, 4);
    let mut cache = AvatarCache::default();
    let file = AVATAR_CACHE_KEPT_BYTES / 4;
    let keys: Vec<_> = (0_u8..6).map(|n| avatar_key(&[n])).collect();
    cache.insert(keys[0], tile.clone(), 0);
    for key in &keys[1..5] {
        cache.insert(*key, tile.clone(), file);
    }
    assert_eq!(cache.kept, AVATAR_CACHE_KEPT_BYTES, "four files fit");
    assert!(cache.get(&keys[0]).is_some());

    cache.insert(keys[5], tile.clone(), file);
    assert!(cache.kept <= AVATAR_CACHE_KEPT_BYTES);
    assert!(cache.get(&keys[1]).is_none(), "the oldest animation went");
    assert!(cache.get(&keys[0]).is_some(), "still avatar kept");
    assert!(cache.get(&keys[5]).is_some());

    // Inserting a key a second time doesn't count its file twice.
    cache.insert(keys[5], tile, file);
    assert!(cache.kept <= AVATAR_CACHE_KEPT_BYTES);
    assert_eq!(cache.paintables.len(), cache.order.len());
}

#[test]
fn avatar_asks_for_animated_thumbnail() {
    use matrix_sdk::ruma::api::client::media::get_content_thumbnail::v3::Method;

    use super::{thumbnail, MediaFormat, SIZE};

    let MediaFormat::Thumbnail(settings) = thumbnail() else {
        panic!("an avatar is a thumbnail");
    };
    assert!(settings.animated);
    assert_eq!(settings.method, Method::Crop);
    assert_eq!(u64::from(settings.width), u64::from(SIZE));
    assert_eq!(u64::from(settings.height), u64::from(SIZE));
}

#[test]
fn attempt_spent_outside_cooldown() {
    let attempts = std::cell::Cell::new(u8::MAX - 1);
    assert!(super::spend_attempt(&attempts));
    assert!(super::spend_attempt(&attempts));
    assert_eq!(attempts.get(), u8::MAX, "capped count");
    let attempts = std::cell::Cell::new(0);
    crate::matrix::media_limiter::pause_all(Duration::from_secs(300));
    assert!(!super::spend_attempt(&attempts), "nothing to give back");
    assert_eq!(attempts.get(), 0);
}

#[tokio::test]
async fn waiting_download_holds_no_permit() {
    use super::{with_media_permit_retry, HostTurn, THUMBNAIL_PATIENCE};
    use crate::matrix::media_limiter::free_media_permits;
    use crate::matrix::set_session_active;

    set_session_active(true);
    let gate = std::sync::Arc::new(tokio::sync::Mutex::new(()));
    let busy = std::sync::Arc::clone(&gate).lock_owned().await;
    let turn = HostTurn {
        uri: None,
        gate: Some(gate),
    };
    let free = free_media_permits();
    let queued = with_media_permit_retry(&turn, THUMBNAIL_PATIENCE, || {
        std::future::ready(Ok::<u8, matrix_sdk::Error>(7))
    });
    tokio::pin!(queued);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(50), &mut queued)
            .await
            .is_err(),
        "the host is busy"
    );
    assert_eq!(free_media_permits(), free, "no permit held");
    drop(busy);
    assert_eq!(queued.await.ok(), Some(7));
    set_session_active(false);
}

#[tokio::test]
async fn download_after_session_noop() {
    use super::{one_media_attempt, HostTurn, THUMBNAIL_PATIENCE};
    use crate::matrix::set_session_active;

    set_session_active(true);
    let gate = std::sync::Arc::new(tokio::sync::Mutex::new(()));
    let busy = std::sync::Arc::clone(&gate).lock_owned().await;
    let turn = HostTurn {
        uri: None,
        gate: Some(gate),
    };
    let sent = std::cell::Cell::new(false);
    let queued = one_media_attempt(&turn, THUMBNAIL_PATIENCE, || {
        sent.set(true);
        std::future::ready(Ok::<u8, matrix_sdk::Error>(7))
    });
    tokio::pin!(queued);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(20), &mut queued)
            .await
            .is_err()
    );
    set_session_active(false);
    drop(busy);
    assert!(queued.await.is_err());
    assert!(!sent.get(), "no request sent");
}

#[tokio::test]
async fn queued_attempt_waits_cooldown() {
    use super::{one_media_attempt, HostTurn, THUMBNAIL_PATIENCE};

    crate::matrix::set_session_active(true);
    let gate = std::sync::Arc::new(tokio::sync::Mutex::new(()));
    let busy = std::sync::Arc::clone(&gate).lock_owned().await;
    let turn = HostTurn {
        uri: None,
        gate: Some(gate),
    };
    let sent = std::cell::Cell::new(None);
    let queued = one_media_attempt(&turn, THUMBNAIL_PATIENCE, || {
        sent.set(Some(std::time::Instant::now()));
        std::future::ready(Ok::<u8, matrix_sdk::Error>(7))
    });
    tokio::pin!(queued);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(20), &mut queued)
            .await
            .is_err()
    );
    let cooldown = std::time::Duration::from_millis(300);
    let limited_at = std::time::Instant::now();
    crate::matrix::media_limiter::note_rate_limited(Some(cooldown));
    drop(busy);
    assert_eq!(queued.await.expect("the attempt runs"), 7);
    let sent = sent.get().expect("a request");
    assert!(
        sent.duration_since(limited_at) >= cooldown,
        "sent in the cooldown"
    );
}
