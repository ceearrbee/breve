//! The KLIPY API. The key is in the URL path. Log URLs only via [`crate::support::net::describe`].

use serde::Deserialize;

use super::{Gif, KeyCheck};

#[derive(Deserialize)]
struct Response {
    data: Page,
}

#[derive(Deserialize)]
struct Page {
    data: Vec<Item>,
}

// A result. An ad, which only a key with ads enabled receives, has no file.
#[derive(Deserialize)]
struct Item {
    #[serde(default, rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    title: String,
    file: Option<Sizes>,
}

#[derive(Deserialize)]
struct Sizes {
    sm: Formats,
    md: Formats,
}

#[derive(Deserialize)]
struct Formats {
    gif: Media,
}

#[derive(Deserialize)]
struct Media {
    url: String,
}

// Returns the GIFs of a page in KLIPY's order. An item that isn't a GIF is dropped, but the rest
// stays.
fn parse(json: &str) -> Result<Vec<Gif>, String> {
    let response: Response = serde_json::from_str(json).map_err(|error| error.to_string())?;
    Ok(response
        .data
        .data
        .into_iter()
        .filter(|item| item.kind.as_deref().is_none_or(|kind| kind == "gif"))
        // The grid plays the small GIF. The send uses the medium GIF.
        .filter_map(|item| {
            let file = item.file?;
            Some(Gif {
                id: String::new(),
                title: item.title,
                preview_url: file.sm.gif.url,
                full_url: file.md.gif.url,
                creator: None,
            })
        })
        .collect())
}

/// Searches KLIPY for `query` in `country`, and a blank `query` gets the trending GIFs.
pub(super) async fn search(
    key: &str,
    query: &str,
    country: Option<&str>,
) -> Result<Vec<Gif>, String> {
    let query = query.trim();
    let endpoint = if query.is_empty() {
        "trending"
    } else {
        "search"
    };
    let url = format!("{}/{key}/gifs/{endpoint}", crate::config::KLIPY_API_BASE);
    let body = crate::support::net::get_text(&url, |mut request| {
        request = request.query(&[("per_page", "24"), ("customer_id", "breve")]);
        if !query.is_empty() {
            request = request.query(&[("q", query)]);
        }
        if let Some(country) = country {
            request = request.query(&[("locale", country)]);
        }
        request
    })
    .await?;
    parse(&body)
}

/// Checks `key` with one request that sends no search terms and asks for one trending GIF.
pub(super) async fn check_key(key: &str) -> KeyCheck {
    let url = format!(
        "{}/{}/gifs/trending",
        crate::config::KLIPY_API_BASE,
        key.trim()
    );
    let status = crate::support::net::status_of(&url, |request| {
        request.query(&[("per_page", "1"), ("customer_id", "breve")])
    })
    .await;
    super::key_check_of(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"{"result":true,"data":{"data":[
        {"id":2484942301552561,"slug":"chatty-cat","title":"Chatty Cat","type":"gif",
         "file":{"hd":{"gif":{"url":"hd-1","width":220,"height":229,"size":273268}},
                 "md":{"gif":{"url":"md-1","width":220,"height":229,"size":271080}},
                 "sm":{"gif":{"url":"sm-1","width":220,"height":229,"size":271080}},
                 "xs":{"gif":{"url":"xs-1","width":87,"height":90,"size":99848}}},
         "tags":[],"blur_preview":"data:image/jpeg;base64,AA"},
        {"id":2484942301552562,"slug":"no-title","type":"gif",
         "file":{"md":{"gif":{"url":"md-2","width":220,"height":220,"size":1000}},
                 "sm":{"gif":{"url":"sm-2","width":220,"height":220,"size":1000}}}}
    ],"current_page":1,"per_page":2,"has_next":true,"meta":{}}}"#;

    #[test]
    fn page_parses_in_order() {
        let gifs = parse(PAGE).expect("the page parses");
        let urls: Vec<_> = gifs
            .iter()
            .map(|g| (g.preview_url.as_str(), g.full_url.as_str()))
            .collect();
        assert_eq!(urls, [("sm-1", "md-1"), ("sm-2", "md-2")]);
        assert_eq!(gifs[0].title, "Chatty Cat");
        assert_eq!(gifs[1].title, "");
    }

    #[test]
    fn ad_leaves_rest_of_page() {
        let page = PAGE.replace(
            r#"{"id":2484942301552562"#,
            r#"{"type":"ad","content":"<div></div>","width":300,"height":250},
               {"id":2484942301552562"#,
        );
        let gifs = parse(&page).expect("the page parses");
        let urls: Vec<_> = gifs.iter().map(|g| g.full_url.as_str()).collect();
        assert_eq!(urls, ["md-1", "md-2"]);
    }

    #[test]
    fn page_of_ads_is_empty() {
        let page = r#"{"result":true,"data":{"data":[
            {"type":"ad","content":"<div></div>","width":300,"height":250}
        ]}}"#;
        assert!(parse(page).expect("the page parses").is_empty());
    }

    #[test]
    fn non_page_body_is_error() {
        assert!(parse("<html>").is_err());
        assert!(parse(r#"{"result":false}"#).is_err());
    }
}
