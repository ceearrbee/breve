//! Openverse image search (keyless): openly licensed images with a thumbnail and a source URL.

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
    url: String,
    // A thumbnail from Openverse, for the grid. An item with none is not shown.
    #[serde(default)]
    thumbnail: String,
}

fn build_query_url(query: &str) -> String {
    super::with_query(
        crate::config::OPENVERSE_API_BASE,
        &[("q", query), ("page_size", "30")],
    )
}

// Drops entries with no URL or no thumbnail.
fn parse(json: &str) -> Result<Vec<ImageResult>, String> {
    let response: Response = serde_json::from_str(json).map_err(|error| error.to_string())?;
    Ok(response
        .results
        .into_iter()
        .filter_map(|item| super::image_result(item.title, &item.url, &item.thumbnail))
        .collect())
}

pub(super) async fn search(query: &str) -> Result<Vec<ImageResult>, String> {
    let body = super::fetch_text(&build_query_url(query), None).await?;
    parse(&body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_has_query_page_size() {
        let url = url::Url::parse(&build_query_url("orange cat")).unwrap();
        let pairs: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(pairs.get("q").map(String::as_str), Some("orange cat"));
        assert_eq!(pairs.get("page_size").map(String::as_str), Some("30"));
    }

    #[test]
    fn parse_drops_result_without_thumbnail() {
        let json = r#"{ "results": [
            { "title": "Cat", "url": "https://img/cat.jpg", "thumbnail": "https://thumb/cat" },
            { "title": "Dog", "url": "https://img/dog.png", "thumbnail": "" },
            { "title": "No url", "url": "" }
        ] }"#;
        let results = parse(json).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].thumbnail_url, "https://thumb/cat");
        assert_eq!(results[0].source_url, "https://img/cat.jpg");
    }

    #[test]
    fn parse_empty_and_malformed() {
        assert!(parse(r#"{ "results": [] }"#).unwrap().is_empty());
        assert!(parse("nope").is_err());
    }
}
