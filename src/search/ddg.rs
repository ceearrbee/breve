//! `DuckDuckGo` Instant Answer provider (keyless). Returns the abstract as the lead
//! result and flattens `RelatedTopics`, nested topic groups included, into the rest.

use serde::Deserialize;

use super::SearchResult;

// The Instant Answer response, with only the fields that Breve reads. Keys are PascalCase.
#[derive(Deserialize)]
struct Response {
    #[serde(default, rename = "Heading")]
    heading: String,
    #[serde(default, rename = "AbstractText")]
    abstract_text: String,
    #[serde(default, rename = "AbstractURL")]
    abstract_url: String,
    #[serde(default, rename = "RelatedTopics")]
    related_topics: Vec<Topic>,
}

#[derive(Deserialize)]
struct Topic {
    #[serde(default, rename = "Text")]
    text: String,
    #[serde(default, rename = "FirstURL")]
    first_url: String,
    // An entry can be a group of nested topics rather than a direct result.
    #[serde(default, rename = "Topics")]
    topics: Vec<Topic>,
}

fn build_query_url(query: &str) -> String {
    super::with_query(
        crate::config::DDG_API_BASE,
        &[
            ("q", query),
            ("format", "json"),
            ("no_html", "1"),
            ("t", "breve"),
        ],
    )
}

pub(super) fn results_page_url(query: &str) -> String {
    super::with_query(crate::config::DDG_RESULTS_BASE, &[("q", query)])
}

fn parse(json: &str) -> Result<Vec<SearchResult>, String> {
    let response: Response = serde_json::from_str(json).map_err(|error| error.to_string())?;
    let mut results = Vec::new();
    if !response.abstract_url.is_empty() {
        let title = if response.heading.is_empty() {
            response.abstract_text.clone()
        } else {
            response.heading
        };
        results.push(SearchResult {
            title,
            snippet: response.abstract_text,
            url: response.abstract_url,
        });
    }
    collect_topics(&response.related_topics, &mut results);
    Ok(results)
}

fn collect_topics(topics: &[Topic], out: &mut Vec<SearchResult>) {
    for topic in topics {
        if !topic.first_url.is_empty() && !topic.text.is_empty() {
            out.push(SearchResult {
                title: topic.text.clone(),
                snippet: String::new(),
                url: topic.first_url.clone(),
            });
        }
        if !topic.topics.is_empty() {
            collect_topics(&topic.topics, out);
        }
    }
}

pub(super) async fn search(query: &str) -> Result<Vec<SearchResult>, String> {
    let body = super::fetch_text(&build_query_url(query), None).await?;
    parse(&body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_url_encodes_query_flags() {
        let url = url::Url::parse(&build_query_url("rust lang")).unwrap();
        let pairs: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(pairs.get("q").map(String::as_str), Some("rust lang"));
        assert_eq!(pairs.get("format").map(String::as_str), Some("json"));
        assert_eq!(pairs.get("no_html").map(String::as_str), Some("1"));
    }

    #[test]
    fn parse_abstract_then_topics() {
        let json = r#"{
            "Heading": "Rust",
            "AbstractText": "A systems programming language.",
            "AbstractURL": "https://en.wikipedia.org/wiki/Rust_(programming_language)",
            "RelatedTopics": [
                { "Text": "Rustc compiler", "FirstURL": "https://duckduckgo.com/c/Rustc" },
                { "Name": "Group", "Topics": [
                    { "Text": "Cargo", "FirstURL": "https://duckduckgo.com/c/Cargo" }
                ] },
                { "Text": "no url", "FirstURL": "" }
            ]
        }"#;
        let results = parse(json).unwrap();
        assert_eq!(results.len(), 3);
        assert_eq!(results[0].title, "Rust");
        assert_eq!(results[0].snippet, "A systems programming language.");
        assert_eq!(results[1].title, "Rustc compiler");
        assert_eq!(results[2].title, "Cargo");
    }

    #[test]
    fn parse_empty_answer_yields_nothing() {
        let json =
            r#"{ "Heading": "", "AbstractText": "", "AbstractURL": "", "RelatedTopics": [] }"#;
        assert!(parse(json).unwrap().is_empty());
    }

    #[test]
    fn parse_rejects_malformed_json() {
        assert!(parse("not json").is_err());
    }
}
