use super::refresh_failure_is_final;
use super::{
    begin_session_generation, current_session_generation, is_current_generation,
    retire_session_generation, save_current, save_retry_pause, session_is, within_save_limit,
    Saved, SessionError, SAVE_ROUNDS,
};
use matrix_sdk::authentication::SessionTokens;
use std::cell::{Cell, RefCell};
use std::time::Duration;

fn tokens(access: &str) -> SessionTokens {
    SessionTokens {
        access_token: access.to_owned(),
        refresh_token: Some(format!("refresh-{access}")),
    }
}

const PARK_TIME: Duration = Duration::from_secs(5);

fn settle<T>(work: impl std::future::Future<Output = T>) -> T {
    futures_util::FutureExt::now_or_never(work).expect("no step waits")
}

#[test]
fn newest_tokens_saved_once() {
    let saves = Cell::new(0);
    let result = settle(save_current(
        || true,
        || Some(tokens("a1")),
        || {
            saves.set(saves.get() + 1);
            async { Ok(tokens("a1")) }
        },
    ));
    assert!(result.is_ok());
    assert_eq!(saves.get(), 1);
}

#[test]
fn refresh_during_slow_save_resaved() {
    let held = RefCell::new(tokens("a1"));
    let written = RefCell::new(Vec::new());
    let result = settle(save_current(
        || true,
        || Some(held.borrow().clone()),
        || {
            let sent = held.borrow().clone();
            written.borrow_mut().push(sent.access_token.clone());
            if written.borrow().len() == 1 {
                *held.borrow_mut() = tokens("a2");
            }
            async move { Ok::<_, SessionError>(sent) }
        },
    ));
    assert!(result.is_ok());
    assert_eq!(*written.borrow(), ["a1", "a2"]);
}

#[test]
fn failed_write_not_repeated() {
    let saves = Cell::new(0);
    let result = settle(save_current(
        || true,
        || Some(tokens("a1")),
        || {
            saves.set(saves.get() + 1);
            async { Err::<SessionTokens, _>(SessionError::NoSession) }
        },
    ));
    assert!(matches!(result, Err(SessionError::NoSession)));
    assert_eq!(saves.get(), 1);
}

#[test]
fn changing_tokens_fail_after_rounds() {
    let saves = Cell::new(0_u32);
    let result = settle(save_current(
        || true,
        || Some(tokens(&format!("newer-{}", saves.get()))),
        || {
            saves.set(saves.get() + 1);
            async { Ok::<_, SessionError>(tokens("old")) }
        },
    ));
    assert!(matches!(result, Err(SessionError::Io(_))), "{result:?}");
    assert_eq!(saves.get(), SAVE_ROUNDS, "bounded");
}

#[test]
fn client_without_tokens_saves_once() {
    let saves = Cell::new(0);
    let result = settle(save_current(
        || true,
        || None,
        || {
            saves.set(saves.get() + 1);
            async { Ok::<_, SessionError>(tokens("a1")) }
        },
    ));
    assert!(result.is_ok());
    assert_eq!(saves.get(), 1);
}

#[test]
fn ended_session_not_saved_again() {
    let held = RefCell::new(tokens("a1"));
    let written = RefCell::new(Vec::new());
    let ended = Cell::new(false);
    let result = settle(save_current(
        || !ended.get(),
        || Some(held.borrow().clone()),
        || {
            let sent = held.borrow().clone();
            written.borrow_mut().push(sent.access_token.clone());
            *held.borrow_mut() = tokens("a2");
            ended.set(true);
            async move { Ok::<_, SessionError>(sent) }
        },
    ));
    assert_eq!(result.ok(), Some(Saved::SessionEnded));
    assert_eq!(*written.borrow(), ["a1"], "no second write");
}

#[test]
fn ended_session_round_not_saved() {
    let saves = Cell::new(0);
    let result = settle(save_current(
        || false,
        || Some(tokens("a1")),
        || {
            saves.set(saves.get() + 1);
            async { Ok::<_, SessionError>(tokens("a1")) }
        },
    ));
    assert_eq!(result.ok(), Some(Saved::SessionEnded));
    assert_eq!(saves.get(), 0);
}

#[matrix_sdk_test::async_test]
async fn test_only_unknown_token_stands() {
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    let generation = begin_session_generation();

    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server.mock_who_am_i().ok().mock_once().mount().await;
    assert!(
        !super::refusal_stands(&client, generation, Duration::ZERO).await,
        "the token works"
    );

    for soft_logout in [false, true] {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .mock_who_am_i()
            .error_unknown_token(soft_logout)
            .mock_once()
            .mount()
            .await;
        assert!(
            super::refusal_stands(&client, generation, Duration::ZERO).await,
            "soft logout {soft_logout}"
        );
    }

    // An answer about something else shows nothing about the token.
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server.mock_who_am_i().error_unrecognized().mount().await;
    assert!(!super::refusal_stands(&client, generation, Duration::ZERO).await);

    // No answer at all, as with no network: the session stays.
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    assert!(!super::refusal_stands(&client, generation, Duration::ZERO).await);
}

#[test]
fn only_final_answer_confirms_refusal() {
    use super::whoami_confirms_refusal as confirms;
    use crate::matrix::media_limiter::fixtures::api_error;
    use matrix_sdk::authentication::oauth::error::{
        BasicErrorResponseType, RequestTokenError, StandardErrorResponse,
    };
    use matrix_sdk::authentication::oauth::OAuthError;
    use matrix_sdk::ruma::api::error::{ErrorKind, UnknownTokenErrorData};
    use matrix_sdk::ruma::exports::http::StatusCode;
    use matrix_sdk::{HttpError, RefreshTokenError};
    use std::sync::Arc;
    let http = |status, kind| {
        let matrix_sdk::Error::Http(http) = api_error(status, kind, "x") else {
            unreachable!("the fixture is an HTTP error")
        };
        *http
    };
    let unknown = || {
        http(
            StatusCode::UNAUTHORIZED,
            ErrorKind::UnknownToken(UnknownTokenErrorData::default()),
        )
    };
    let refresh_failed = |status| {
        HttpError::RefreshToken(RefreshTokenError::MatrixAuth(Arc::new(http(
            status,
            ErrorKind::Unknown,
        ))))
    };
    assert!(confirms(&unknown()));
    assert!(confirms(&HttpError::Cached(Arc::new(unknown()))));
    let refused = RefreshTokenError::MatrixAuth(Arc::new(unknown()));
    assert!(confirms(&HttpError::RefreshToken(refused)));

    for status in [
        StatusCode::TOO_MANY_REQUESTS,
        StatusCode::BAD_GATEWAY,
        StatusCode::INTERNAL_SERVER_ERROR,
        StatusCode::NOT_FOUND,
        StatusCode::FORBIDDEN,
    ] {
        assert!(
            !confirms(&http(status, ErrorKind::Unknown)),
            "{status} wrongly confirms"
        );
    }
    // A 4xx other than 429 on refresh is final, as in `refresh_failure_is_final`. A server that
    // consumed the refresh token answers 403.
    for status in [
        StatusCode::FORBIDDEN,
        StatusCode::BAD_REQUEST,
        StatusCode::NOT_FOUND,
    ] {
        assert!(confirms(&refresh_failed(status)), "{status}");
    }
    // A proxy's page in place of a Matrix error says nothing about the token.
    let page = |status| {
        use matrix_sdk::ruma::api::client::uiaa::UiaaResponse;
        use matrix_sdk::ruma::api::error::{ErrorBody, FromHttpResponseError};
        let body = ErrorBody::Json(serde_json::json!({ "page": "maintenance" }));
        let error = HttpError::from(Box::new(FromHttpResponseError::Server(
            UiaaResponse::MatrixError(body.into_error(status)),
        )));
        HttpError::RefreshToken(RefreshTokenError::MatrixAuth(Arc::new(error)))
    };
    for status in [StatusCode::FORBIDDEN, StatusCode::BAD_REQUEST] {
        assert!(!confirms(&page(status)), "{status} with no Matrix error");
    }
    for status in [
        StatusCode::TOO_MANY_REQUESTS,
        StatusCode::BAD_GATEWAY,
        StatusCode::INTERNAL_SERVER_ERROR,
    ] {
        assert!(!confirms(&refresh_failed(status)), "{status}");
    }
    assert!(confirms(&HttpError::RefreshToken(
        RefreshTokenError::RefreshTokenRequired
    )));

    // An OAuth refresh ends the session on `invalid_grant` alone, as the SDK does.
    let oauth = |kind| {
        HttpError::RefreshToken(RefreshTokenError::OAuth(Arc::new(
            OAuthError::RefreshToken(RequestTokenError::ServerResponse(
                StandardErrorResponse::new(kind, None, None),
            )),
        )))
    };
    assert!(confirms(&oauth(BasicErrorResponseType::InvalidGrant)));
    for kind in [
        BasicErrorResponseType::InvalidClient,
        BasicErrorResponseType::Extension("server_error".to_owned()),
        BasicErrorResponseType::Extension("temporarily_unavailable".to_owned()),
    ] {
        assert!(!confirms(&oauth(kind.clone())), "{kind:?}");
    }

    let unreached = || {
        HttpError::Reqwest(
            reqwest::Client::new()
                .get("not a url")
                .build()
                .expect_err("a bad address"),
        )
    };
    assert!(!confirms(&unreached()));
    let lost = RefreshTokenError::MatrixAuth(Arc::new(unreached()));
    assert!(!confirms(&HttpError::RefreshToken(lost)));
}

#[matrix_sdk_test::async_test]
async fn test_ended_session_refusal_ignored() {
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let generation = begin_session_generation();
    retire_session_generation();
    assert!(!super::refusal_stands(&client, generation, Duration::ZERO).await);
}

#[test]
fn ui_hears_rejection_after_park() {
    use super::{expiry_signal, park_then_announce, Ended, REFUSED};
    use matrix_sdk::ruma::api::error::UnknownTokenErrorData;
    use matrix_sdk::SessionChange;
    let runtime = crate::test_support::current_runtime();
    let period = Duration::from_millis(20);
    let quiet = Duration::from_millis(150);
    let generation = begin_session_generation();
    let (tx, mut changes) = tokio::sync::broadcast::channel(4);
    let mut refused = REFUSED.subscribe();

    assert!(tx
        .send(SessionChange::UnknownToken(UnknownTokenErrorData::default()))
        .is_ok());
    let waited = runtime.block_on(async {
        tokio::time::timeout(
            quiet,
            expiry_signal(&mut changes, &mut refused, generation, period),
        )
        .await
    });
    assert!(waited.is_err(), "no signal before verdict");

    // Another session's verdict is not this one's.
    REFUSED.send_replace(Some(Ended {
        generation: generation.wrapping_sub(1),
        soft_logout: false,
    }));
    let waited = runtime.block_on(async {
        tokio::time::timeout(
            quiet,
            expiry_signal(&mut changes, &mut refused, generation, period),
        )
        .await
    });
    assert!(waited.is_err());

    let parked = Cell::new(false);
    let ended = Some(Ended {
        generation,
        soft_logout: false,
    });
    runtime.block_on(park_then_announce(generation, PARK_TIME, async {
        assert_ne!(*REFUSED.subscribe().borrow(), ended, "first");
        parked.set(true);
        Ok(())
    }));
    assert!(parked.get());
    let signal = runtime.block_on(expiry_signal(
        &mut changes,
        &mut refused,
        generation,
        period,
    ));
    assert_eq!(signal, Some(false));

    let mut late = REFUSED.subscribe();
    let signal = runtime.block_on(expiry_signal(&mut changes, &mut late, generation, period));
    assert_eq!(signal, Some(false));

    // A session that ended meanwhile hears nothing.
    retire_session_generation();
    let signal = runtime.block_on(expiry_signal(&mut changes, &mut late, generation, period));
    assert_eq!(signal, None);
}

#[test]
fn soft_logout_waits_for_check() {
    use super::{announce, expiry_signal, REFUSED};
    use matrix_sdk::ruma::api::error::UnknownTokenErrorData;
    use matrix_sdk::SessionChange;
    let runtime = crate::test_support::current_runtime();
    let generation = begin_session_generation();
    let (tx, mut changes) = tokio::sync::broadcast::channel(4);
    let mut refused = REFUSED.subscribe();
    let mut soft = UnknownTokenErrorData::new();
    soft.soft_logout = true;
    assert!(tx.send(SessionChange::TokensRefreshed).is_ok());
    assert!(tx.send(SessionChange::UnknownToken(soft)).is_ok());
    let waited = runtime.block_on(async {
        tokio::time::timeout(
            Duration::from_millis(150),
            expiry_signal(
                &mut changes,
                &mut refused,
                generation,
                Duration::from_millis(20),
            ),
        )
        .await
    });
    assert!(waited.is_err(), "no signal before verdict");

    announce(generation, true);
    let signal = runtime.block_on(expiry_signal(
        &mut changes,
        &mut refused,
        generation,
        Duration::from_secs(60),
    ));
    assert_eq!(signal, Some(true));
}

#[test]
fn stalled_park_ends_session() {
    use super::{park_then_announce, Ended, REFUSED};
    let runtime = crate::test_support::current_runtime();
    let ended = |generation| {
        Some(Ended {
            generation,
            soft_logout: false,
        })
    };
    let generation = begin_session_generation();
    runtime.block_on(park_then_announce(
        generation,
        Duration::from_millis(20),
        std::future::pending(),
    ));
    assert_eq!(*REFUSED.subscribe().borrow(), ended(generation), "stalled");

    let generation = begin_session_generation();
    runtime.block_on(park_then_announce(generation, PARK_TIME, async {
        Err(SessionError::NoSession)
    }));
    assert_eq!(*REFUSED.subscribe().borrow(), ended(generation), "failed");
}

type Log = std::sync::Arc<std::sync::Mutex<Vec<&'static str>>>;

fn note(log: &Log, step: &'static str) {
    log.lock().expect("the log").push(step);
}

fn watch_and_listen(
    client: &matrix_sdk::Client,
) -> (tokio::sync::mpsc::UnboundedReceiver<bool>, Log) {
    let log = Log::default();
    let generation = begin_session_generation();
    let changes = client.subscribe_to_session_changes();
    let parking = std::sync::Arc::clone(&log);
    let park = move || {
        let log = std::sync::Arc::clone(&parking);
        async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            note(&log, "parked");
            Ok::<(), SessionError>(())
        }
    };
    crate::support::runtime::spawn_detached(super::watch_refusals(
        client.clone(),
        changes,
        generation,
        Duration::ZERO,
        park,
    ));
    (super::listen_session_expired(client), log)
}

#[matrix_sdk_test::async_test]
async fn test_confirmed_rejection_parks_then_ends() {
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server
        .mock_who_am_i()
        .error_unknown_token(false)
        .mount()
        .await;
    let (mut expired, log) = watch_and_listen(&client);

    assert!(client.whoami().await.is_err());
    let heard = tokio::time::timeout(Duration::from_secs(10), expired.recv())
        .await
        .expect("a signal in time");
    note(&log, "signal");

    assert_eq!(heard, Some(false));
    assert_eq!(*log.lock().expect("the log"), ["parked", "signal"]);
    retire_session_generation();
}

#[matrix_sdk_test::async_test]
async fn test_soft_logout_ends_without_parking() {
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server
        .mock_who_am_i()
        .error_unknown_token(true)
        .mount()
        .await;
    let (mut expired, log) = watch_and_listen(&client);

    assert!(client.whoami().await.is_err());
    let heard = tokio::time::timeout(Duration::from_secs(10), expired.recv())
        .await
        .expect("a signal in time");

    assert_eq!(heard, Some(true));
    assert!(log.lock().expect("the log").is_empty());
    retire_session_generation();
}

#[matrix_sdk_test::async_test]
async fn test_unconfirmed_rejection_ends_nothing() {
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    // The first request is rejected, as by a lagging worker, and the check that follows works.
    server
        .mock_who_am_i()
        .error_unknown_token(false)
        .mock_once()
        .with_priority(1)
        .mount()
        .await;
    server.mock_who_am_i().ok().mount().await;
    let (mut expired, log) = watch_and_listen(&client);

    assert!(client.whoami().await.is_err());
    let quiet = tokio::time::timeout(Duration::from_millis(1500), expired.recv()).await;
    assert!(quiet.is_err(), "UI heard valid session: {quiet:?}");
    assert!(log.lock().expect("the log").is_empty());
    retire_session_generation();
}

#[test]
fn drain_empties_queue_after_lag() {
    use tokio::sync::broadcast::{channel, error::TryRecvError};
    let (tx, mut rx) = channel::<u8>(1);
    for each in 0..4 {
        assert!(tx.send(each).is_ok());
    }
    super::drain(&mut rx);
    assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
    assert!(tx.send(9).is_ok());
    assert_eq!(rx.try_recv().ok(), Some(9), "a later change arrives");
}

#[test]
fn watcher_ends_session_or_channel() {
    use matrix_sdk::SessionChange;
    let runtime = crate::test_support::current_runtime();
    let (tx, mut rx) = tokio::sync::broadcast::channel(4);
    let generation = begin_session_generation();
    assert!(tx.send(SessionChange::TokensRefreshed).is_ok());
    let next = runtime.block_on(super::next_change(
        &mut rx,
        generation,
        Duration::from_secs(60),
    ));
    assert!(matches!(next, Some(SessionChange::TokensRefreshed)));

    retire_session_generation();
    let next = runtime.block_on(super::next_change(
        &mut rx,
        generation,
        Duration::from_millis(20),
    ));
    assert!(next.is_none());

    // A change that arrives after the session ended is dropped.
    assert!(tx.send(SessionChange::TokensRefreshed).is_ok());
    let next = runtime.block_on(super::next_change(
        &mut rx,
        generation,
        Duration::from_secs(60),
    ));
    assert!(next.is_none());

    let generation = begin_session_generation();
    drop(tx);
    let next = runtime.block_on(super::next_change(
        &mut rx,
        generation,
        Duration::from_secs(60),
    ));
    assert!(next.is_none(), "closed channel ends");
}

#[test]
fn only_refusal_ends_refresh() {
    use crate::matrix::media_limiter::fixtures::api_error;
    use matrix_sdk::ruma::api::error::ErrorKind;
    use matrix_sdk::ruma::exports::http::StatusCode;
    let of = |status, kind| {
        let matrix_sdk::Error::Http(http) = api_error(status, kind, "x") else {
            unreachable!("the fixture is an HTTP error")
        };
        matrix_sdk::RefreshTokenError::MatrixAuth(std::sync::Arc::new(*http))
    };
    assert!(refresh_failure_is_final(&of(
        StatusCode::UNAUTHORIZED,
        ErrorKind::UnknownToken(matrix_sdk::ruma::api::error::UnknownTokenErrorData::default())
    )));
    assert!(refresh_failure_is_final(
        &matrix_sdk::RefreshTokenError::RefreshTokenRequired
    ));
    for status in [
        StatusCode::TOO_MANY_REQUESTS,
        StatusCode::BAD_GATEWAY,
        StatusCode::INTERNAL_SERVER_ERROR,
    ] {
        assert!(
            !refresh_failure_is_final(&of(status, ErrorKind::Unknown)),
            "{status}"
        );
    }
    let unanswered = matrix_sdk::RefreshTokenError::MatrixAuth(std::sync::Arc::new(
        matrix_sdk::HttpError::RefreshToken(matrix_sdk::RefreshTokenError::RefreshTokenRequired),
    ));
    assert!(!refresh_failure_is_final(&unanswered));
}

#[test]
fn silent_save_times_out() {
    let runtime = crate::test_support::current_runtime();
    let stalled = runtime.block_on(within_save_limit(
        Duration::from_millis(20),
        std::future::pending(),
    ));
    assert!(
        matches!(stalled, Err(SessionError::Io(ref error)) if error.kind() == std::io::ErrorKind::TimedOut),
        "{stalled:?}"
    );
}

#[test]
fn timely_save_passes_result_through() {
    let runtime = crate::test_support::current_runtime();
    let limit = Duration::from_secs(5);
    assert!(runtime
        .block_on(within_save_limit(limit, async { Ok(()) }))
        .is_ok());
    let refused = runtime.block_on(within_save_limit(limit, async {
        Err(SessionError::NoSession)
    }));
    assert!(matches!(refused, Err(SessionError::NoSession)));
}

#[test]
fn failed_save_retry_pause_grows() {
    assert_eq!(save_retry_pause(1), Duration::from_secs(5));
    assert_eq!(save_retry_pause(2), Duration::from_secs(10));
    assert_eq!(save_retry_pause(7), Duration::from_mins(5));
    assert_eq!(save_retry_pause(u32::MAX), Duration::from_mins(5));
}

#[test]
fn token_write_runs_any_runtime() {
    use super::block_until_done;
    use tokio::runtime::Builder;

    let work = || async {
        tokio::task::yield_now().await;
        42
    };
    assert_eq!(block_until_done(work()).expect("ran"), 42, "no runtime");
    let current = crate::test_support::current_runtime();
    let on_current = current.block_on(async { block_until_done(work()) });
    assert_eq!(on_current.expect("ran"), 42);
    let multi = Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("rt");
    let on_worker = multi.block_on(async {
        tokio::spawn(async move { block_until_done(work()) })
            .await
            .expect("task")
    });
    assert_eq!(on_worker.expect("ran"), 42);
}

#[test]
fn token_write_panic_is_error() {
    let failed = super::block_until_done(async { panic!("a test panic") });
    let error = failed.expect_err("the panic is an error");
    assert_eq!(error.to_string(), "the token write thread panicked");
}

#[test]
fn session_current_only_while_active() {
    crate::matrix::set_session_active(true);
    let generation = begin_session_generation();
    assert_eq!(current_session_generation(), generation);
    assert!(session_is(generation));
    crate::matrix::set_session_active(false);
    assert!(!session_is(generation), "an expiry ends it");
    crate::matrix::set_session_active(true);
    retire_session_generation();
    assert!(!session_is(generation), "log out ends");
    let next = begin_session_generation();
    assert!(session_is(next));
    assert!(!session_is(generation), "stays ended");
    crate::matrix::set_session_active(false);
}

#[test]
fn generation_stale_after_log_out() {
    let first = begin_session_generation();
    assert!(is_current_generation(first));
    retire_session_generation();
    assert!(!is_current_generation(first));

    let second = begin_session_generation();
    assert!(is_current_generation(second));
    let third = begin_session_generation();
    assert!(!is_current_generation(second));
    assert!(is_current_generation(third));
}

#[test]
fn newer_session_takes_retry_over() {
    assert!(super::take_save_retry(1));
    assert!(!super::take_save_retry(1), "one task per session");
    assert!(super::take_save_retry(2));
    super::release_save_retry(1);
    assert!(!super::take_save_retry(2), "old task frees nothing");
    super::release_save_retry(2);
    assert!(super::take_save_retry(2));
    super::release_save_retry(2);
}

/// A proxy 5xx on refresh reaches no verdict: the SDK reports no unknown token and the session
/// stays (SDK #7038; 0.19 signed out on any refresh failure).
#[matrix_sdk_test::async_test]
async fn test_refresh_5xx_retains_session() {
    use matrix_sdk::authentication::matrix::MatrixSession;
    use matrix_sdk::store::RoomLoadSettings;
    use matrix_sdk::test_utils::client::{mock_session_meta, mock_session_tokens_with_refresh};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::TestAuthToken;

    let server = MatrixMockServer::new().await;
    let client = server
        .client_builder()
        .unlogged()
        .on_builder(matrix_sdk::ClientBuilder::handle_refresh_tokens)
        .build()
        .await;
    let session = MatrixSession {
        meta: mock_session_meta(),
        tokens: mock_session_tokens_with_refresh(),
    };
    client
        .matrix_auth()
        .restore_session(session, RoomLoadSettings::default())
        .await
        .expect("the restore");
    server
        .mock_refresh(Some(TestAuthToken::RefreshDefault))
        .error500()
        .expect(1)
        .mount()
        .await;
    server
        .mock_who_am_i()
        .error_unknown_token(true)
        .expect(1)
        .mount()
        .await;
    let mut changes = client.subscribe_to_session_changes();
    let (mut expired, log) = watch_and_listen(&client);

    assert!(client.whoami().await.is_err());
    let quiet = tokio::time::timeout(Duration::from_millis(1500), expired.recv()).await;

    assert!(quiet.is_err(), "UI heard 5xx end");
    assert!(changes.try_recv().is_err(), "no session change");
    assert!(log.lock().expect("the log").is_empty());
    retire_session_generation();
}
