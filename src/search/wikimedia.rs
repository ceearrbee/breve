//! Wikimedia Commons image search (keyless) through a media-file search that returns a thumbnail
//! for the grid and the full file URL to download and re-upload as an `m.image`.

use std::collections::HashMap;

use serde::Deserialize;

use super::ImageResult;

#[derive(Deserialize)]
struct Response {
    #[serde(default)]
    query: Query,
}

#[derive(Default, Deserialize)]
struct Query {
    #[serde(default)]
    pages: HashMap<String, Page>,
}

#[derive(Deserialize)]
struct Page {
    // The rank of the hit in the search. A page with none goes last.
    #[serde(default = "last")]
    index: u32,
    #[serde(default)]
    title: String,
    #[serde(default)]
    imageinfo: Vec<ImageInfo>,
}

fn last() -> u32 {
    u32::MAX
}

#[derive(Deserialize)]
struct ImageInfo {
    #[serde(default)]
    url: String,
    #[serde(default)]
    thumburl: String,
}

fn build_query_url(query: &str) -> String {
    super::with_query(
        crate::config::WIKIMEDIA_COMMONS_API_BASE,
        &[
            ("action", "query"),
            ("generator", "search"),
            ("gsrsearch", query),
            // Namespace 6 is File: (media).
            ("gsrnamespace", "6"),
            ("gsrlimit", "30"),
            ("prop", "imageinfo"),
            ("iiprop", "url"),
            ("iiurlwidth", "320"),
            ("format", "json"),
        ],
    )
}

fn parse(json: &str) -> Result<Vec<ImageResult>, String> {
    let response: Response = serde_json::from_str(json).map_err(|error| error.to_string())?;
    let mut pages: Vec<Page> = response.query.pages.into_values().collect();
    pages.sort_by_key(|page| page.index);
    Ok(pages
        .into_iter()
        .filter_map(|page| {
            let info = page.imageinfo.into_iter().next()?;
            // Drop the "File:" prefix Commons titles have.
            let title = page
                .title
                .strip_prefix("File:")
                .unwrap_or(&page.title)
                .to_owned();
            super::image_result(title, &info.url, &info.thumburl)
        })
        .collect())
}

pub(super) async fn search(query: &str) -> Result<Vec<ImageResult>, String> {
    let body = super::fetch_text(&build_query_url(query), None).await?;
    parse(&body)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Pages are an object keyed by page ID with no order, and hits keep the rank `index` gives.
    #[test]
    fn hits_keep_rank_of_search() {
        let page = |id: u32, rank: u32| {
            format!(
                r#""{id}": {{"title": "File:{rank}.png", "index": {rank},
                "imageinfo": [{{"url": "https://u/{rank}.png", "thumburl": "https://t/{rank}.png"}}]}}"#
            )
        };
        let pages: Vec<String> = [(50, 3), (10, 5), (40, 1), (20, 4), (30, 2), (60, 6)]
            .iter()
            .map(|(id, rank)| page(*id, *rank))
            .collect();
        let json = format!(r#"{{"query": {{"pages": {{{}}}}}}}"#, pages.join(","));
        let urls: Vec<String> = parse(&json)
            .expect("a parse")
            .into_iter()
            .map(|hit| hit.source_url)
            .collect();
        let expected: Vec<String> = (1..=6)
            .map(|rank| format!("https://u/{rank}.png"))
            .collect();
        assert_eq!(urls, expected);
    }

    #[test]
    fn query_url_searches_file_namespace() {
        let url = url::Url::parse(&build_query_url("orange cat")).unwrap();
        let pairs: HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(
            pairs.get("gsrsearch").map(String::as_str),
            Some("orange cat")
        );
        assert_eq!(pairs.get("gsrnamespace").map(String::as_str), Some("6"));
        assert_eq!(pairs.get("generator").map(String::as_str), Some("search"));
    }

    #[test]
    fn parse_strips_file_prefix() {
        let json = r#"{ "query": { "pages": {
            "42": { "title": "File:Orange cat.jpg", "imageinfo": [
                { "url": "https://upload/cat.jpg", "thumburl": "https://upload/200px-cat.jpg" }
            ] }
        } } }"#;
        let results = parse(json).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "Orange cat.jpg");
        assert_eq!(results[0].thumbnail_url, "https://upload/200px-cat.jpg");
        assert_eq!(results[0].source_url, "https://upload/cat.jpg");
    }

    #[test]
    fn parse_skips_pages_without_imageinfo() {
        let json = r#"{ "query": { "pages": {
            "1": { "title": "File:NoInfo.jpg", "imageinfo": [] }
        } } }"#;
        assert!(parse(json).unwrap().is_empty());
    }

    #[test]
    fn parse_empty_and_malformed() {
        assert!(parse(r#"{ "query": { "pages": {} } }"#).unwrap().is_empty());
        assert!(parse(r#"{ "batchcomplete": "" }"#).unwrap().is_empty());
        assert!(parse("nope").is_err());
    }
}
