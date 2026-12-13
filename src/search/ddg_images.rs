//! `DuckDuckGo` image search (keyless) over an unofficial JSON endpoint.
//! The endpoint needs a per-search token from the results page, plus that page as `Referer`.

use serde::Deserialize;

use super::ImageResult;

#[derive(Deserialize)]
struct Response {
    #[serde(default)]
    results: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(default)]
    title: String,
    #[serde(default)]
    image: String,
    // A small preview for the grid. An item with none is not shown.
    #[serde(default)]
    thumbnail: String,
}

// The page that gives the search token, also the `Referer` the JSON endpoint needs.
fn token_page_url(query: &str) -> String {
    super::with_query(
        crate::config::DDG_RESULTS_BASE,
        &[("q", query), ("iax", "images"), ("ia", "images")],
    )
}

fn build_query_url(query: &str, token: &str) -> String {
    super::with_query(
        crate::config::DDG_IMAGES_API_BASE,
        &[
            ("l", "us-en"),
            ("o", "json"),
            ("q", query),
            ("vqd", token),
            ("f", ",,,"),
            ("p", "1"),
        ],
    )
}

// The token appears as `vqd="4-123…"`, `vqd='…'` or bare `vqd=…&`. All three forms are accepted.
fn extract_token(html: &str) -> Option<String> {
    let after = html.split("vqd=").skip(1);
    for candidate in after {
        let (delimiters, rest) = match candidate.as_bytes().first() {
            Some(b'"') => ("\"", &candidate[1..]),
            Some(b'\'') => ("'", &candidate[1..]),
            _ => ("&' \"", candidate),
        };
        let token: String = rest
            .chars()
            .take_while(|c| !delimiters.contains(*c) && !c.is_whitespace())
            .collect();
        if !token.is_empty() {
            return Some(token);
        }
    }
    None
}

// Drops entries with no image URL or no thumbnail.
fn parse(json: &str) -> Result<Vec<ImageResult>, String> {
    let response: Response = serde_json::from_str(json).map_err(|error| error.to_string())?;
    Ok(response
        .results
        .into_iter()
        .filter_map(|item| super::image_result(item.title, &item.image, &item.thumbnail))
        .collect())
}

pub(super) async fn search(query: &str) -> Result<Vec<ImageResult>, String> {
    let page_url = token_page_url(query);
    let page = super::fetch_text(&page_url, None).await?;
    let token = extract_token(&page)
        .ok_or_else(|| gettextrs::gettext("DuckDuckGo didn't return a search token"))?;
    let body = super::fetch_text(&build_query_url(query, &token), Some(&page_url)).await?;
    parse(&body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_page_asks_images_tab() {
        let url = url::Url::parse(&token_page_url("orange cat")).unwrap();
        let pairs: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(pairs.get("q").map(String::as_str), Some("orange cat"));
        assert_eq!(pairs.get("ia").map(String::as_str), Some("images"));
    }

    #[test]
    fn query_url_has_token_json() {
        let url = url::Url::parse(&build_query_url("orange cat", "4-99")).unwrap();
        let pairs: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(pairs.get("q").map(String::as_str), Some("orange cat"));
        assert_eq!(pairs.get("vqd").map(String::as_str), Some("4-99"));
        assert_eq!(pairs.get("o").map(String::as_str), Some("json"));
    }

    #[test]
    fn token_read_from_each_form() {
        assert_eq!(
            extract_token(r#"<script>vqd="4-123456";</script>"#).as_deref(),
            Some("4-123456")
        );
        assert_eq!(
            extract_token("var x = vqd='4-abc';").as_deref(),
            Some("4-abc")
        );
        assert_eq!(
            extract_token("/i.js?q=cat&vqd=4-xyz&f=,,,").as_deref(),
            Some("4-xyz")
        );
        assert_eq!(
            extract_token(r#"vqd=""  ... vqd="4-real""#).as_deref(),
            Some("4-real")
        );
        assert_eq!(extract_token("<html>no token here</html>"), None);
    }

    #[test]
    fn parse_drops_result_without_thumbnail() {
        let json = r#"{ "results": [
            { "title": "Cat", "image": "https://img/cat.jpg", "thumbnail": "https://t/cat" },
            { "title": "Dog", "image": "https://img/dog.png", "thumbnail": "" },
            { "title": "No image", "image": "" }
        ] }"#;
        let results = parse(json).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].thumbnail_url, "https://t/cat");
        assert_eq!(results[0].source_url, "https://img/cat.jpg");
    }

    #[test]
    fn parse_empty_and_malformed() {
        assert!(parse(r#"{ "results": [] }"#).unwrap().is_empty());
        assert!(parse("<html>rate limited</html>").is_err());
    }
}
