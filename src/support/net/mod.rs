//! Requests to services other than the homeserver, such as the GIF service and search
//! providers. Each request has time, redirect and size limits and goes out over `https` only.

mod proxy;
mod public;

#[cfg(feature = "web-embed")]
pub(crate) use proxy::{apply_to_web, ephemeral_web_session};
pub(crate) use proxy::{check_manual, set_choice, Choice as ProxyChoice, ProxyFault};

const REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

const MAX_REDIRECTS: usize = 5;

/// Maximum bytes read from a page of results.
pub(crate) const TEXT_BUDGET: usize = 8 * 1024 * 1024;

pub(crate) const IMAGE_BUDGET: usize = 32 * 1024 * 1024;
/// Largest video, in bytes, that a link plays in the conversation.
pub(crate) const VIDEO_BUDGET: usize = 100 * 1024 * 1024;
// A video takes longer than a page. This limit covers the whole request, body included.
const VIDEO_TIMEOUT: std::time::Duration = std::time::Duration::from_mins(5);

/// Shared client for these services, made on first use. Its limits keep a host that never
/// answers from holding a request open for the whole session.
pub(crate) fn client() -> Result<&'static reqwest::Client, String> {
    static CLIENT: std::sync::OnceLock<Option<reqwest::Client>> = std::sync::OnceLock::new();

    CLIENT
        .get_or_init(|| service_client(reqwest::redirect::Policy::limited(MAX_REDIRECTS)))
        .as_ref()
        .ok_or_else(|| "could not make the request".to_owned())
}

/// Client for requests that carry a credential in the body or a header, such as to an
/// integration manager. It follows no redirect: a 307 or 308 sends the same body to
/// the next host.
pub(crate) fn client_without_redirects() -> Result<&'static reqwest::Client, String> {
    static CLIENT: std::sync::OnceLock<Option<reqwest::Client>> = std::sync::OnceLock::new();

    CLIENT
        .get_or_init(|| service_client(reqwest::redirect::Policy::none()))
        .as_ref()
        .ok_or_else(|| "could not make the request".to_owned())
}

/// No-redirect client for a host that a third party chose, such as an integration manager away
/// from the homeserver. It reaches no device on the local network, like the link image fetch.
pub(crate) async fn public_client_without_redirects(
    url: &str,
) -> Result<&'static reqwest::Client, String> {
    public::client_for(url).await
}

fn service_client(redirects: reqwest::redirect::Policy) -> Option<reqwest::Client> {
    builder()
        .ok()?
        .user_agent(user_agent())
        .timeout(REQUEST_TIMEOUT)
        .connect_timeout(CONNECT_TIMEOUT)
        .redirect(redirects)
        // [`secure`] checks only the first URL, and a redirect can name `http`.
        .https_only(true)
        .build()
        .ok()
}

/// Every client of the app starts here, with the proxy of this run.
pub(crate) fn builder() -> Result<reqwest::ClientBuilder, String> {
    proxy::apply(reqwest::Client::builder(), proxy::choice()).map_err(|fault| fault.to_string())
}

/// Client for the SDK. `Ok(None)` keeps the SDK's own client, which only the system proxy
/// choice allows. That client knows the environment only.
pub(crate) fn sdk_http_client() -> Result<Option<reqwest::Client>, String> {
    sdk_http_client_under(homeserver_client(), proxy::choice())
}

fn sdk_http_client_under(
    built: Result<reqwest::Client, String>,
    choice: &proxy::Choice,
) -> Result<Option<reqwest::Client>, String> {
    match built {
        Ok(client) => Ok(Some(client)),
        Err(error) if choice.allows_fallback() => {
            tracing::warn!(%error, "keeping SDK's own homeserver client");
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// Client for `ClientBuilder::http_client`. A connect has its own limit, and the whole
/// request has the limit of the SDK's client. An SDK request can replace that limit with its
/// own, as a sync does, but the OAuth requests keep it.
pub(crate) fn homeserver_client() -> Result<reqwest::Client, String> {
    let builder = builder()?
        .user_agent(user_agent())
        // BCP 195 sets the TLS 1.2 minimum, and the SDK client uses it too.
        .min_tls_version(reqwest::tls::Version::TLS_1_2)
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(REQUEST_TIMEOUT);
    // The downcast in `tls_backend_preconfigured` fails silently on a `rustls` version
    // skew, and `build` is where that turns into an error.
    builder.build().map_err(|error| describe(&error))
}

// User agent; Wikipedia refuses a request without one.
fn user_agent() -> String {
    format!(
        "Breve/{} (+{})",
        crate::config::VERSION,
        crate::config::REPOSITORY
    )
}

/// Refuses a non-`https` URL. Anybody on the path can read or change plain `http`.
pub(crate) fn secure(url: &str) -> Result<(), String> {
    if url.starts_with("https://") {
        Ok(())
    } else {
        Err("the address is not secure".to_owned())
    }
}

/// GET `url` over `https`; `shape` adds a query, a header or a timeout. A non-success status
/// is an error. Errors go through [`describe`]: the `Display` of a reqwest error holds
/// the URL with its key and query.
pub(crate) async fn get(
    url: &str,
    shape: impl FnOnce(reqwest::RequestBuilder) -> reqwest::RequestBuilder,
) -> Result<reqwest::Response, String> {
    secure(url)?;
    shape(client()?.get(url))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| describe(&error))
}

/// [`get`], with the body as text, up to [`TEXT_BUDGET`] bytes.
pub(crate) async fn get_text(
    url: &str,
    shape: impl FnOnce(reqwest::RequestBuilder) -> reqwest::RequestBuilder,
) -> Result<String, String> {
    let body = read_capped(get(url, shape).await?, TEXT_BUDGET).await?;
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// The status of a GET to `url`, or `None` for no answer. A key check reads only
/// the status.
pub(crate) async fn status_of(
    url: &str,
    shape: impl FnOnce(reqwest::RequestBuilder) -> reqwest::RequestBuilder,
) -> Option<u16> {
    secure(url).ok()?;
    let response = shape(client().ok()?.get(url)).send().await.ok()?;
    Some(response.status().as_u16())
}

/// Downloads the image at `url` over `https`, up to [`IMAGE_BUDGET`] bytes. Another user or a
/// third party chose the URL. A host on a private network is refused.
pub(crate) async fn fetch_image(url: &str) -> Result<Vec<u8>, String> {
    read_capped(
        public::get(url, std::convert::identity).await?,
        IMAGE_BUDGET,
    )
    .await
}

pub(crate) async fn fetch_video(url: &str) -> Result<Vec<u8>, String> {
    let response = public::get(url, |request| request.timeout(VIDEO_TIMEOUT)).await?;
    let kind = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok());
    if !is_video_type(kind) {
        return Err("the address does not hold a video".to_owned());
    }
    read_capped(response, VIDEO_BUDGET).await
}

// Whether a `Content-Type` can hold a video. Plain bytes pass: many hosts serve video
// that way, and the URL already ends in a video extension. A host that names no type fails:
// the decoders don't read what nobody named.
fn is_video_type(kind: Option<&str>) -> bool {
    let Some(kind) = kind else {
        return false;
    };
    let essence = kind.split(';').next().unwrap_or_default().trim();
    essence.eq_ignore_ascii_case("application/octet-stream")
        || essence
            .get(..6)
            .is_some_and(|head| head.eq_ignore_ascii_case("video/"))
}

/// Reads the body of `response`, stopping at `budget` bytes so an endless body can't fill memory.
pub(crate) async fn read_capped(
    mut response: reqwest::Response,
    budget: usize,
) -> Result<Vec<u8>, String> {
    // A length header over the budget stops the download before it starts.
    if response
        .content_length()
        .is_some_and(|len| len > budget as u64)
    {
        return Err("the answer from the service is too large".to_owned());
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| describe(&error))? {
        if body.len() + chunk.len() > budget {
            return Err("the answer from the service is too large".to_owned());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// Describes a failed request with no URL, query text or key. The `Display` of a
/// `reqwest` error holds the URL. The text goes to the log only.
pub(crate) fn describe(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        "the service did not answer in time".to_owned()
    } else if error.is_connect() {
        "could not connect to the service".to_owned()
    } else if error.is_decode() || error.is_body() {
        "the answer from the service was not readable".to_owned()
    } else if error.is_redirect() {
        "the service sent too many redirects".to_owned()
    } else if let Some(status) = error.status() {
        refused(status)
    } else if error.is_builder() {
        "could not make the request".to_owned()
    } else {
        "the request to the service failed".to_owned()
    }
}

/// [`describe`] for an SDK request. A server answer keeps its code and words, which can name
/// a room or user (the log writer cuts those). A transport failure drops the request URL.
pub(crate) fn describe_http(error: &matrix_sdk::HttpError) -> String {
    match error {
        matrix_sdk::HttpError::Reqwest(error) => describe(error),
        other => other.to_string(),
    }
}

/// [`describe_http`] for an SDK error.
pub(crate) fn describe_sdk(error: &matrix_sdk::Error) -> String {
    match error {
        matrix_sdk::Error::Http(error) => describe_http(error),
        other => other.to_string(),
    }
}

// The status code is the useful half of the answer, and it names nothing private.
fn refused(status: reqwest::StatusCode) -> String {
    format!("the service refused the request ({status})")
}

#[cfg(test)]
mod tests {

    #[test]
    fn fallback_only_for_system_proxy() {
        let failed = || Err("could not make the request".to_owned());
        assert!(matches!(
            super::sdk_http_client_under(failed(), &super::proxy::Choice::System),
            Ok(None)
        ));
        assert!(super::sdk_http_client_under(failed(), &super::proxy::Choice::None).is_err());
        let manual = super::proxy::Choice::read("manual", "p:3128").expect("an address");
        assert!(super::sdk_http_client_under(failed(), &manual).is_err());
        let built = reqwest::Client::new();
        assert!(matches!(
            super::sdk_http_client_under(Ok(built), &manual),
            Ok(Some(_))
        ));
    }
    // The SDK's OAuth requests set no limit of their own, so the client bounds the request.
    #[tokio::test]
    async fn silent_homeserver_request_times_out() {
        let silent = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let address = silent.local_addr().expect("an address");
        let client = super::homeserver_client().expect("the client builds");
        let request = client
            .get(format!("http://{address}/"))
            .timeout(std::time::Duration::from_millis(300))
            .send();
        let answer = tokio::time::timeout(std::time::Duration::from_secs(5), request).await;
        assert!(
            answer.expect("the request ends").is_err(),
            "nobody answered"
        );
        assert_eq!(super::REQUEST_TIMEOUT, std::time::Duration::from_secs(30));
    }

    #[tokio::test]
    async fn sdk_failure_loses_url() {
        use super::{describe_http, describe_sdk};
        let error = reqwest::Client::new()
            .get("http://127.0.0.1:1/_matrix/media/v3/preview_url?url=https://private.example/doc")
            .send()
            .await
            .expect_err("nothing listens on port 1");
        assert!(
            error.to_string().contains("private.example"),
            "raw error names host"
        );
        let http = matrix_sdk::HttpError::Reqwest(error);
        let text = describe_http(&http);
        assert!(!text.contains("private.example"), "{text}");
        assert!(!text.contains("preview_url"), "{text}");
        let text = describe_sdk(&matrix_sdk::Error::Http(Box::new(http)));
        assert!(!text.contains("private.example"), "{text}");
    }
    #[test]
    fn video_needs_type_or_bytes() {
        use super::is_video_type;
        assert!(is_video_type(Some("video/mp4")));
        assert!(is_video_type(Some("Video/WebM; codecs=vp9")));
        assert!(is_video_type(Some("application/octet-stream")));
        assert!(!is_video_type(None), "no type fails");
        assert!(
            !is_video_type(Some("text/html; charset=UTF-8")),
            "a page that refuses"
        );
        assert!(!is_video_type(Some("image/png")));
        assert!(!is_video_type(Some("vid")));
    }

    // A `reqwest` error's `Display` holds the URL, so the key and query would reach the log.
    #[tokio::test]
    async fn description_holds_no_url() {
        let client = reqwest::Client::new();
        let error = client
            // `.invalid` never resolves, so this test needs no network.
            .get("https://breve.invalid/secret-key/gifs/search?q=private+words")
            .send()
            .await
            .expect_err("a request to an invalid host fails");

        assert!(
            error.to_string().contains("breve.invalid"),
            "reqwest message holds URL"
        );

        let described = super::describe(&error);
        for leak in ["http", "breve.invalid", "secret-key", "private"] {
            assert!(
                !described.contains(leak),
                "{described:?} must not carry {leak:?}"
            );
        }
        assert!(!described.is_empty());
    }

    #[tokio::test]
    async fn link_to_loopback_is_refused() {
        assert!(super::fetch_image("https://127.0.0.1/a.png").await.is_err());
        assert!(super::fetch_image("https://[::1]/a.png").await.is_err());
    }

    // The client refuses `http` itself, also at a redirect, where [`super::secure`]
    // doesn't look. Port 9 on loopback needs no network.
    #[tokio::test]
    async fn client_refuses_plain_http() {
        let error = super::client()
            .expect("the client builds")
            .get("http://127.0.0.1:9/")
            .send()
            .await
            .expect_err("a plain address fails");
        assert!(error.is_builder(), "{error:?} went to the network");
    }

    #[tokio::test]
    async fn no_redirect_client_separate() {
        let strict = super::client_without_redirects().expect("the client builds");
        let shared = super::client().expect("the client builds");
        assert!(!std::ptr::eq(strict, shared));
        let error = strict
            .get("http://127.0.0.1:9/")
            .send()
            .await
            .expect_err("a plain address fails");
        assert!(error.is_builder(), "{error:?} went to the network");
    }

    #[test]
    fn refusal_message_names_code_only() {
        let message = super::refused(reqwest::StatusCode::TOO_MANY_REQUESTS);
        assert!(message.contains("429"));
        assert!(!message.contains("http"));
    }

    // A result can name any URL, plain `http` included, but only `https` goes out.
    #[test]
    fn only_secure_address_sent() {
        assert!(super::secure("https://example.org/cat.png").is_ok());

        for refused in [
            "http://example.org/cat.png",
            "HTTPS://example.org/cat.png",
            "file:///etc/shadow",
            "ftp://example.org/cat.png",
            "//example.org/cat.png",
            "",
        ] {
            assert!(super::secure(refused).is_err(), "{refused:?} went out");
        }
    }
}
