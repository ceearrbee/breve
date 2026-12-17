//! Homeserver errors as text the user can act on, from a typed SDK error ([`of_error`]) or SDK
//! text ([`known_reason`]). Both use one table of codes.

use matrix_sdk::ruma::api::error::ErrorCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reason {
    Forbidden,
    RateLimited,
    NotFound,
    TooLarge,
    SignedOut,
    Offline,
    /// The homeserver refused a read that comes before a change. It didn't refuse the change
    /// itself.
    ReadRefused,
    /// An admin locked the account. No request goes through until it's unlocked.
    Locked,
    Suspended,
    /// Breve didn't remove the image details and didn't send the image.
    PictureDetails,
    /// The homeserver doesn't recognize the request (`M_UNRECOGNIZED`).
    Unsupported,
}

impl Reason {
    pub(crate) fn words(self) -> String {
        match self {
            Self::Forbidden => gettextrs::gettext("You don't have permission to do this."),
            Self::RateLimited => {
                gettextrs::gettext("Too many requests to the homeserver. Try again in a minute.")
            }
            Self::NotFound => gettextrs::gettext("The homeserver can't find it."),
            Self::TooLarge => gettextrs::gettext("Too large for the homeserver."),
            Self::SignedOut => gettextrs::gettext("You were signed out. Sign in again."),
            Self::Offline => gettextrs::gettext(
                "The homeserver didn't answer. Make sure you have a network connection.",
            ),
            Self::ReadRefused => gettextrs::gettext(
                "The homeserver didn't return the room's current state, so the change wasn't \
                 sent.",
            ),
            Self::Locked => gettextrs::gettext(
                "Your homeserver administrator locked your account. Ask them to unlock it.",
            ),
            Self::PictureDetails => gettextrs::gettext(
                "Couldn't remove details from this picture, so it wasn't sent. To send it as is, \
                 turn off Remove picture details in Settings.",
            ),
            Self::Unsupported => gettextrs::gettext("Your homeserver doesn't support this."),
            Self::Suspended => gettextrs::gettext(
                "Your homeserver administrator suspended your account. You can't send messages \
                 until the suspension is lifted.",
            ),
        }
    }
}

// `None` for a code with no text of its own.
fn of_code(code: &ErrorCode) -> Option<Reason> {
    Some(match code {
        ErrorCode::Forbidden => Reason::Forbidden,
        ErrorCode::LimitExceeded => Reason::RateLimited,
        ErrorCode::NotFound => Reason::NotFound,
        ErrorCode::TooLarge => Reason::TooLarge,
        ErrorCode::UnknownToken => Reason::SignedOut,
        ErrorCode::UserLocked => Reason::Locked,
        ErrorCode::UserSuspended => Reason::Suspended,
        ErrorCode::Unrecognized => Reason::Unsupported,
        _ => return None,
    })
}

// Reads the Matrix code, or a request that never reached the homeserver.
fn of_http(error: &matrix_sdk::HttpError) -> Option<Reason> {
    if let Some(kind) = error.client_api_error_kind() {
        return of_code(&kind.errcode());
    }
    match error {
        matrix_sdk::HttpError::Reqwest(error) if error.is_connect() || error.is_timeout() => {
            Some(Reason::Offline)
        }
        _ => None,
    }
}

/// Uses the first SDK error in the source chain.
pub(crate) fn of_error(error: &(dyn std::error::Error + 'static)) -> Option<Reason> {
    let mut next = Some(error);
    while let Some(error) = next {
        if let Some(error) = error.downcast_ref::<matrix_sdk::Error>() {
            return of_sdk(error);
        }
        // `source` skips the error that a transparent error wraps.
        if let Some(matrix_sdk_ui::timeline::Error::EventCacheError(cache)) =
            error.downcast_ref::<matrix_sdk_ui::timeline::Error>()
        {
            if let Some(reason) = of_cache(cache) {
                return Some(reason);
            }
        }
        if let Some(cache) = error.downcast_ref::<matrix_sdk::event_cache::EventCacheError>() {
            if let Some(reason) = of_cache(cache) {
                return Some(reason);
            }
        }
        if let Some(paginator) = error.downcast_ref::<matrix_sdk::paginators::PaginatorError>() {
            return of_paginator(paginator);
        }
        if let Some(http) = error.downcast_ref::<matrix_sdk::HttpError>() {
            return of_http(http);
        }
        // `source` skips the request error that a transparent error wraps.
        if let Some(crate::matrix::RawReadError::Http(http)) =
            error.downcast_ref::<crate::matrix::RawReadError>()
        {
            return of_http(http);
        }
        next = error.source();
    }
    None
}

fn of_sdk(error: &matrix_sdk::Error) -> Option<Reason> {
    if let matrix_sdk::Error::Http(http) = error {
        return of_http(http);
    }
    error
        .client_api_error_kind()
        .and_then(|kind| of_code(&kind.errcode()))
}

fn of_cache(error: &matrix_sdk::event_cache::EventCacheError) -> Option<Reason> {
    use matrix_sdk::event_cache::EventCacheError as Cache;
    match error {
        Cache::PaginationError(sdk) => of_sdk(sdk),
        Cache::InitialPaginationError(paginator) => of_paginator(paginator),
        _ => None,
    }
}

fn of_paginator(error: &matrix_sdk::paginators::PaginatorError) -> Option<Reason> {
    use matrix_sdk::paginators::PaginatorError as Paginator;
    match error {
        Paginator::EventNotFound(_) => Some(Reason::NotFound),
        Paginator::SdkError(sdk) => of_sdk(sdk),
        Paginator::InvalidPreviousState { .. } => None,
    }
}

/// Falls back to the error's text, then to a general sentence.
pub(crate) fn reason_of(error: &(dyn std::error::Error + 'static)) -> String {
    of_error(error).map_or_else(|| reason(&error.to_string()), Reason::words)
}

/// The Matrix error code in SDK text, such as `M_FORBIDDEN` in `[403 / M_FORBIDDEN]`. A code starts
/// the text or follows a space, `[` or a quote mark. An `M_` inside a request URL (a room ID, say)
/// isn't a code.
pub(crate) fn code_in(error: &str) -> Option<ErrorCode> {
    let at = error.match_indices("M_").map(|(at, _)| at).find(|&at| {
        error[..at]
            .chars()
            .next_back()
            .is_none_or(|before| before.is_whitespace() || matches!(before, '[' | '"' | '\''))
    })?;
    let code: String = error[at..]
        .chars()
        .take_while(|c| c.is_ascii_uppercase() || *c == '_')
        .collect();
    Some(ErrorCode::from(code.as_str()))
}

// Reads a server answer by its code alone. Its free text is never taken for a network failure.
fn reason_in(error: &str) -> Option<Reason> {
    match code_in(error) {
        Some(code) => of_code(&code),
        None => offline(error).then_some(Reason::Offline),
    }
}

/// The sentence for a Matrix error code or a failure to reach the homeserver in `error`.
/// `None` if the text names neither.
pub(crate) fn known_reason(error: &str) -> Option<String> {
    reason_in(error).map(Reason::words)
}

/// Falls back to a general sentence if the text names no code.
pub(crate) fn reason(error: &str) -> String {
    known_reason(error).unwrap_or_else(|| gettextrs::gettext("The homeserver didn't accept it."))
}

// Matches the phrases of reqwest and of `support::net::describe`.
fn offline(error: &str) -> bool {
    let error = error.to_ascii_lowercase();
    [
        "error sending request",
        "connection refused",
        "connection reset",
        "connection closed",
        "timed out",
        "dns error",
        "did not answer in time",
        "could not connect",
        "the request to the service failed",
    ]
    .iter()
    .any(|sign| error.contains(sign))
}

/// Holds the text for the log and a reason the user can act on, taken from the typed error when
/// there is one. A `Result<_, String>` keeps only the text. Code that shows an error to the user
/// returns this type.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Failure {
    pub(crate) text: String,
    pub(crate) reason: Option<Reason>,
}

impl Failure {
    /// Treats the failure as a read before a change. A refusal becomes [`Reason::ReadRefused`] and
    /// doesn't count as a refusal of the change.
    pub(crate) fn into_read(self) -> Self {
        match self.reason {
            Some(Reason::Forbidden) => Self {
                reason: Some(Reason::ReadRefused),
                ..self
            },
            _ => self,
        }
    }

    pub(crate) fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            reason: None,
        }
    }

    /// The reason's sentence, from the typed error or else from a code in the text. `None` if
    /// neither gives one.
    pub(crate) fn words(&self) -> Option<String> {
        self.reason
            .map(Reason::words)
            .or_else(|| known_reason(&self.text))
    }

    /// `head` (a sentence without a full stop), followed by the reason if there is one.
    pub(crate) fn after(&self, head: &str) -> String {
        match self.words() {
            Some(reason) => format!("{head}. {reason}"),
            None => head.to_owned(),
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

impl<E: std::error::Error + 'static> From<E> for Failure {
    fn from(error: E) -> Self {
        Self {
            reason: of_error(&error),
            text: safe_text(&error),
        }
    }
}

// The text of `error` without request URLs, which can hold a query, a key or a room. It goes in
// a Details expander and must contain nothing private.
fn safe_text(error: &(dyn std::error::Error + 'static)) -> String {
    use crate::support::net::{describe, describe_http, describe_sdk};
    if let Some(error) = error.downcast_ref::<matrix_sdk::Error>() {
        return redact_urls(&describe_sdk(error));
    }
    if let Some(error) = error.downcast_ref::<matrix_sdk::HttpError>() {
        return redact_urls(&describe_http(error));
    }
    if let Some(error) = error.downcast_ref::<reqwest::Error>() {
        return describe(error);
    }
    redact_urls(&error.to_string())
}

// Replaces each word that contains a URL with "an address". A URL is a word with a scheme
// (`https://`, `mxc://`, any case, inside quotes or brackets) or a Matrix path.
pub(crate) fn redact_urls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if word.contains("://") || word.contains("/_matrix/") {
            out.push_str("an address");
        } else {
            out.push_str(word);
        }
        word.clear();
    };
    for c in text.chars() {
        if c.is_whitespace() {
            flush(&mut word, &mut out);
            out.push(c);
        } else {
            word.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // A members error carries the text of `support::net::describe`, and a reset connection
    // falls to its last phrase.
    #[test]
    fn transport_phrases_read_as_offline() {
        for text in [
            "failed to load room members: the request to the service failed",
            "failed to load room members: could not connect to the service",
            "failed to load room members: the service did not answer in time",
        ] {
            assert_eq!(reason_in(text), Some(Reason::Offline), "{text}");
        }
    }

    #[test]
    fn unrecognized_request_not_supported() {
        assert_eq!(of_code(&ErrorCode::Unrecognized), Some(Reason::Unsupported));
        let words = reason("[404 / M_UNRECOGNIZED] Unrecognized request");
        assert!(words.contains("doesn't support"), "{words}");
        assert_ne!(words, reason("[500 / M_UNKNOWN] Internal"));
    }

    #[tokio::test]
    async fn failure_text_hides_request_address() {
        let error = reqwest::Client::new()
            .get("http://127.0.0.1:1/_matrix/media/v3/preview_url?url=https://private.example/doc")
            .send()
            .await
            .expect_err("nothing listens on port 1");
        let sdk = matrix_sdk::Error::Http(Box::new(matrix_sdk::HttpError::Reqwest(error)));
        let failure = Failure::from(sdk);
        assert!(
            !failure.text.contains("private.example"),
            "{}",
            failure.text
        );
        assert!(!failure.text.contains("127.0.0.1"), "{}", failure.text);
        assert_eq!(failure.reason, Some(Reason::Offline));
    }

    #[test]
    fn each_address_form_is_cut() {
        for text in [
            "failed: url=https://h.example/p?k=1",
            r#"{"url":"https://h.example/p"}"#,
            "at [https://h.example/p]",
            "line one\nHTTPS://H.EXAMPLE/P",
            "media mxc://h.example/abc did not load",
            "GET /_matrix/client/v3/profile/@u:h.example failed",
        ] {
            let cut = redact_urls(text);
            assert!(
                !cut.to_ascii_lowercase().contains("h.example"),
                "{text} -> {cut}"
            );
        }
        assert_eq!(
            redact_urls("[403 / M_FORBIDDEN] no"),
            "[403 / M_FORBIDDEN] no"
        );
    }

    #[test]
    fn other_failure_text_drops_urls() {
        let error = std::io::Error::other("fetch of https://private.example/doc?k=1 failed");
        let failure = Failure::from(error);
        assert!(
            !failure.text.contains("private.example"),
            "{}",
            failure.text
        );
        assert!(failure.text.contains("failed"));
    }

    #[test]
    fn only_refusal_becomes_read_refused() {
        let refused = Failure {
            text: "no".to_owned(),
            reason: Some(Reason::Forbidden),
        };
        assert_eq!(refused.into_read().reason, Some(Reason::ReadRefused));
        let offline = Failure {
            text: String::new(),
            reason: Some(Reason::Offline),
        };
        assert_eq!(offline.into_read().reason, Some(Reason::Offline));
        assert_eq!(Failure::text("odd").into_read().reason, None);
    }

    #[test]
    fn code_reads_as_its_meaning() {
        let text = "the server returned an error: [403 / M_FORBIDDEN] You are not invited";
        let words = reason(text);
        assert_eq!(words, "You don't have permission to do this.");
        assert!(!words.contains("M_"));
        assert!(reason("[429 / M_LIMIT_EXCEEDED] Too many requests").contains("Try again"));
        assert!(reason("error sending request for url").contains("network connection"));
        assert!(reason("could not connect to the service").contains("network connection"));
        assert!(reason("[403 / M_USER_SUSPENDED] Account suspended").contains("suspended"));
        assert!(reason("[401 / M_USER_LOCKED] Account locked").contains("locked"));
    }

    #[test]
    fn unknown_text_gets_general_sentence() {
        assert_eq!(known_reason("something else"), None);
        assert_eq!(reason("something else"), "The homeserver didn't accept it.");
    }

    // A server's text is its own. A code with no sentence isn't a network failure when its
    // text says "connection".
    #[test]
    fn server_text_not_offline() {
        assert_eq!(
            reason_in("[400 / M_UNKNOWN] Connection limit reached, timed out"),
            None
        );
        assert_eq!(
            reason_in("[403 / M_FORBIDDEN] connection refused by policy"),
            Some(Reason::Forbidden)
        );
    }

    #[matrix_sdk_test::async_test]
    async fn test_typed_error_matches_text() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use wiremock::matchers::{method, path_regex};
        use wiremock::{Mock, ResponseTemplate};

        #[derive(Debug, thiserror::Error)]
        #[error("wrapped: {0}")]
        struct Wrapped(#[from] matrix_sdk::Error);

        for (code, status, expected) in [
            ("M_FORBIDDEN", 403, Reason::Forbidden),
            ("M_NOT_FOUND", 404, Reason::NotFound),
            ("M_TOO_LARGE", 413, Reason::TooLarge),
            ("M_LIMIT_EXCEEDED", 429, Reason::RateLimited),
        ] {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            Mock::given(method("PUT"))
                .and(path_regex("displayname"))
                .respond_with(
                    ResponseTemplate::new(status)
                        .set_body_json(serde_json::json!({"errcode": code, "error": "no"})),
                )
                .mount(server.server())
                .await;
            let error = client
                .account()
                .set_display_name(Some("Ana"))
                .await
                .expect_err("a refusal");
            assert_eq!(of_error(&error), Some(expected), "{error}");
            assert_eq!(reason_in(&error.to_string()), Some(expected), "{error}");
            let wrapped = Wrapped(error);
            assert_eq!(of_error(&wrapped), Some(expected));
        }
    }

    // A typed reason wins, then a code in the text. With neither, the head stands alone.
    // The text never reaches the user's sentence.
    #[test]
    fn failure_gives_reason_after_head() {
        let typed = Failure {
            text: "something odd".to_owned(),
            reason: Some(Reason::TooLarge),
        };
        assert_eq!(
            typed.after("It did not go"),
            format!("It did not go. {}", Reason::TooLarge.words())
        );

        let coded = Failure::text("[403 / M_FORBIDDEN] no");
        assert_eq!(coded.words(), Some(Reason::Forbidden.words()));

        let plain = Failure::text("the pins of the room did not read");
        assert_eq!(plain.words(), None);
        assert_eq!(plain.after("It did not go"), "It did not go");
        assert!(
            !plain.after("It did not go").contains("pins"),
            "text stays in log"
        );
    }

    // An `M_` inside a URL isn't a code. A request that never went out still reads as a network
    // failure. A code after a space or `[` counts.
    #[test]
    fn m_inside_address_not_code() {
        let offline = "error sending request for url \
                       (https://hs.example/_matrix/client/v3/rooms/!abcM_xyz:hs/state/M_FOO)";
        assert_eq!(code_in(offline), None);
        assert_eq!(known_reason(offline), Some(Reason::Offline.words()));
        assert_eq!(
            code_in("[403 / M_FORBIDDEN] no"),
            Some(ErrorCode::Forbidden)
        );
        assert_eq!(code_in("M_NOT_FOUND"), Some(ErrorCode::NotFound));
    }
}
