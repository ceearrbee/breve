//! `Wikipedia` `OpenSearch` provider (keyless). The API returns a 4-element
//! array `[query, [titles], [descriptions], [urls]]`, which zips into results.

use super::SearchResult;

fn build_query_url(query: &str) -> String {
    super::with_query(
        crate::config::WIKIPEDIA_API_BASE,
        &[
            ("action", "opensearch"),
            ("search", query),
            ("limit", "10"),
            ("namespace", "0"),
            ("format", "json"),
        ],
    )
}

pub(super) fn results_page_url(query: &str) -> String {
    super::with_query(crate::config::WIKIPEDIA_SEARCH_BASE, &[("search", query)])
}

fn parse(json: &str) -> Result<Vec<SearchResult>, String> {
    // A description is often blank. A short array is valid.
    let (_query, titles, descriptions, urls): (String, Vec<String>, Vec<String>, Vec<String>) =
        serde_json::from_str(json).map_err(|error| error.to_string())?;
    Ok(titles
        .into_iter()
        .enumerate()
        .filter_map(|(index, title)| {
            let url = urls.get(index)?.clone();
            (!url.is_empty()).then(|| SearchResult {
                title,
                snippet: descriptions.get(index).cloned().unwrap_or_default(),
                url,
            })
        })
        .collect())
}

pub(super) async fn search(query: &str) -> Result<Vec<SearchResult>, String> {
    let body = super::fetch_text(&build_query_url(query), None).await?;
    parse(&body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_url_carries_opensearch_query() {
        let url = url::Url::parse(&build_query_url("rust lang")).unwrap();
        let pairs: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(pairs.get("action").map(String::as_str), Some("opensearch"));
        assert_eq!(pairs.get("search").map(String::as_str), Some("rust lang"));
        assert_eq!(pairs.get("format").map(String::as_str), Some("json"));
    }

    #[test]
    fn parse_zips_titles_descriptions_urls() {
        let json = r#"["rust",
            ["Rust", "Rust (programming language)"],
            ["A type of iron oxide.", "A systems language."],
            ["https://en.wikipedia.org/wiki/Rust", "https://en.wikipedia.org/wiki/Rust_(programming_language)"]
        ]"#;
        let results = parse(json).unwrap();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].title, "Rust");
        assert_eq!(results[0].snippet, "A type of iron oxide.");
        assert_eq!(
            results[1].url,
            "https://en.wikipedia.org/wiki/Rust_(programming_language)"
        );
    }

    #[test]
    fn parse_tolerates_blank_descriptions() {
        let json = r#"["x", ["Title"], [], ["https://en.wikipedia.org/wiki/Title"]]"#;
        let results = parse(json).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].snippet, "");
    }

    #[test]
    fn parse_empty_results() {
        let json = r#"["nothing", [], [], []]"#;
        assert!(parse(json).unwrap().is_empty());
    }

    #[test]
    fn parse_rejects_malformed_json() {
        assert!(parse("{}").is_err());
    }
}
