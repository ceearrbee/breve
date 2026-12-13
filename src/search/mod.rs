//! In-chat search over a table of keyless providers.
//! Web results insert as Markdown links, and image results are re-uploaded as `m.image`.

mod bing_images;
mod ddg;
mod ddg_images;
mod images;
mod wikimedia;
mod wikipedia;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SearchResult {
    pub title: String,
    pub snippet: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ImageResult {
    pub title: String,
    /// A small preview from the provider for the picker grid, never the full image.
    pub thumbnail_url: String,
    /// The full image, downloaded and re-uploaded as an `m.image`.
    pub source_url: String,
}

/// Drops entries with no thumbnail, so the grid never requests tiles from the full-image host.
pub(super) fn image_result(
    title: String,
    source_url: &str,
    thumbnail_url: &str,
) -> Option<ImageResult> {
    let (source_url, thumbnail_url) = (source_url.trim(), thumbnail_url.trim());
    (!source_url.is_empty() && !thumbnail_url.is_empty()).then(|| ImageResult {
        title,
        thumbnail_url: thumbnail_url.to_owned(),
        source_url: source_url.to_owned(),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Provider {
    /// Stable id stored in settings and matched by [`search`].
    pub(crate) id: &'static str,
    pub(crate) name: &'static str,
}

// A web provider. Each variant has a row and an arm. A new one can't fall back to the default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WebEngine {
    DuckDuckGo,
    Wikipedia,
}

impl WebEngine {
    const ALL: [Self; 2] = [Self::DuckDuckGo, Self::Wikipedia];

    const fn provider(self) -> Provider {
        match self {
            Self::DuckDuckGo => Provider {
                id: "ddg",
                name: "DuckDuckGo",
            },
            Self::Wikipedia => Provider {
                id: "wikipedia",
                name: "Wikipedia",
            },
        }
    }

    fn from_id(id: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|engine| engine.provider().id == id)
            .unwrap_or(Self::ALL[0])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ImageEngine {
    DuckDuckGo,
    Bing,
    Openverse,
    Wikimedia,
}

impl ImageEngine {
    const ALL: [Self; 4] = [
        Self::DuckDuckGo,
        Self::Bing,
        Self::Openverse,
        Self::Wikimedia,
    ];

    const fn provider(self) -> Provider {
        match self {
            Self::DuckDuckGo => Provider {
                id: "ddg-images",
                name: "DuckDuckGo",
            },
            Self::Bing => Provider {
                id: "bing-images",
                name: "Bing",
            },
            Self::Openverse => Provider {
                id: "openverse",
                name: "Openverse",
            },
            Self::Wikimedia => Provider {
                id: "wikimedia",
                name: "Wikimedia Commons",
            },
        }
    }

    fn from_id(id: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|engine| engine.provider().id == id)
            .unwrap_or(Self::ALL[0])
    }
}

/// The web providers, in display order. The first is the default. A new variant needs an entry here.
pub(crate) const PROVIDERS: &[Provider] =
    &[WebEngine::ALL[0].provider(), WebEngine::ALL[1].provider()];

/// The image providers, in display order. The first is the default. A new variant needs an entry here.
pub(crate) const IMAGE_PROVIDERS: &[Provider] = &[
    ImageEngine::ALL[0].provider(),
    ImageEngine::ALL[1].provider(),
    ImageEngine::ALL[2].provider(),
    ImageEngine::ALL[3].provider(),
];

/// An unknown `provider_id` falls back to the default web provider.
pub(crate) async fn search(provider_id: &str, query: &str) -> Result<Vec<SearchResult>, String> {
    match WebEngine::from_id(provider_id) {
        WebEngine::Wikipedia => wikipedia::search(query).await,
        WebEngine::DuckDuckGo => ddg::search(query).await,
    }
}

/// An unknown `provider_id` falls back to the default image provider.
pub(crate) async fn search_images(
    provider_id: &str,
    query: &str,
) -> Result<Vec<ImageResult>, String> {
    match ImageEngine::from_id(provider_id) {
        ImageEngine::Wikimedia => wikimedia::search(query).await,
        ImageEngine::Openverse => images::search(query).await,
        ImageEngine::Bing => bing_images::search(query).await,
        ImageEngine::DuckDuckGo => ddg_images::search(query).await,
    }
}

/// The provider's human results page for `query`, to open in a browser or share.
pub(crate) fn results_page_url(provider_id: &str, query: &str) -> String {
    match WebEngine::from_id(provider_id) {
        WebEngine::Wikipedia => wikipedia::results_page_url(query),
        WebEngine::DuckDuckGo => ddg::results_page_url(query),
    }
}

/// Markdown `[title](url)` for a result. Brackets in the title become parentheses, line breaks
/// become spaces, and backticks and backslashes drop, so the link renders. Unsafe URL characters
/// are encoded. A non-web URL gives the title alone, a blank title gives the URL.
pub(crate) fn format_result_markdown(title: &str, url: &str) -> String {
    let title = title.replace(['`', '\\'], "");
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let is_web =
        url::Url::parse(url.trim()).is_ok_and(|parsed| matches!(parsed.scheme(), "http" | "https"));
    if !is_web {
        return title;
    }
    let url = encode_destination(url);
    if title.is_empty() {
        return url;
    }
    let safe_title = title.replace('[', "(").replace(']', ")");
    format!("[{safe_title}]({url})")
}

fn encode_destination(url: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(url.len());
    for c in url.trim().chars() {
        if matches!(c, '(' | ')' | '<' | '>' | '\\') || c.is_whitespace() || c.is_control() {
            let mut buf = [0; 4];
            for byte in c.encode_utf8(&mut buf).bytes() {
                let _ = write!(out, "%{byte:02X}");
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// `base` is a URL from [`crate::config`], and each provider's tests parse the result.
#[expect(clippy::expect_used, reason = "build invariant")]
pub(super) fn with_query(base: &str, pairs: &[(&str, &str)]) -> String {
    let mut url = url::Url::parse(base).expect("crate::config addresses parse");
    url.query_pairs_mut().extend_pairs(pairs);
    url.into()
}

/// Fetches through [`crate::support::net`], which applies the timeout, redirect limit and size cap.
/// `referer` is the page the request comes from, which the `DuckDuckGo` image JSON endpoint needs.
pub(super) async fn fetch_text(url: &str, referer: Option<&str>) -> Result<String, String> {
    crate::support::net::get_text(url, |request| match referer {
        Some(referer) => request.header(reqwest::header::REFERER, referer),
        None => request,
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_wraps_title_and_url() {
        assert_eq!(
            format_result_markdown("Rust", "https://example.com/rust"),
            "[Rust](https://example.com/rust)"
        );
    }

    #[test]
    fn markdown_neutralizes_title_brackets() {
        assert_eq!(
            format_result_markdown("Rust [lang]", "https://e.com"),
            "[Rust (lang)](https://e.com)"
        );
    }

    #[test]
    fn result_without_thumbnail_is_hidden() {
        let result = |source: &str, thumbnail: &str| image_result("t".into(), source, thumbnail);
        assert!(result("https://i/a.png", "").is_none());
        assert!(result("https://i/a.png", "  ").is_none());
        assert!(result("", "https://t/a").is_none());
        let hit = result("https://i/a.png", "https://t/a").expect("a result");
        assert_eq!(hit.thumbnail_url, "https://t/a");
        assert_eq!(hit.source_url, "https://i/a.png");
    }

    #[test]
    fn markdown_encodes_blank_control() {
        assert_eq!(
            format_result_markdown("R", "https://e.com/a\nb\tc\rd\\e"),
            "[R](https://e.com/a%0Ab%09c%0Dd%5Ce)"
        );
    }

    #[test]
    fn markdown_links_only_web_addresses() {
        assert_eq!(format_result_markdown("R", "javascript:alert(1)"), "R");
        assert_eq!(format_result_markdown("R", "data:text/html,x"), "R");
        assert_eq!(format_result_markdown("", "javascript:alert(1)"), "");
        assert_eq!(
            format_result_markdown("R", "HTTPS://e.com/x"),
            "[R](HTTPS://e.com/x)"
        );
    }

    #[test]
    fn markdown_title_drops_backtick_backslash() {
        assert_eq!(
            format_result_markdown("a `b \\] c", "https://e.com"),
            "[a b ) c](https://e.com)"
        );
    }

    #[test]
    fn markdown_link_escapes_address() {
        assert_eq!(
            format_result_markdown("Rust\n(lang)", "https://e.com/a)b c"),
            "[Rust (lang)](https://e.com/a%29b%20c)"
        );
        assert_eq!(
            format_result_markdown("R", "https://en.wikipedia.org/wiki/Rust_(language)"),
            "[R](https://en.wikipedia.org/wiki/Rust_%28language%29)"
        );
    }

    #[test]
    fn markdown_blank_title_uses_url() {
        assert_eq!(
            format_result_markdown("   ", "https://e.com"),
            "https://e.com"
        );
    }

    #[test]
    fn resolve_unknown_id_uses_default() {
        assert_eq!(WebEngine::from_id("nope"), WebEngine::DuckDuckGo);
        assert_eq!(WebEngine::from_id("wikipedia"), WebEngine::Wikipedia);
        assert_eq!(ImageEngine::from_id("nope"), ImageEngine::DuckDuckGo);
    }

    #[test]
    fn provider_ids_distinct_resolve() {
        assert_eq!(PROVIDERS, WebEngine::ALL.map(WebEngine::provider));
        assert_eq!(IMAGE_PROVIDERS, ImageEngine::ALL.map(ImageEngine::provider));
        for engine in WebEngine::ALL {
            assert_eq!(WebEngine::from_id(engine.provider().id), engine);
        }
        for engine in ImageEngine::ALL {
            assert_eq!(ImageEngine::from_id(engine.provider().id), engine);
        }
        for list in [PROVIDERS, IMAGE_PROVIDERS] {
            let ids: std::collections::HashSet<_> = list.iter().map(|p| p.id).collect();
            assert_eq!(ids.len(), list.len());
        }
    }
}
