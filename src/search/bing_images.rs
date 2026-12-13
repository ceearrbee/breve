//! Bing image search (keyless), beside [`super::ddg_images`].
//! The endpoint is unofficial, and each result is escaped JSON in an `m="…"` attribute.

use serde::Deserialize;

use super::ImageResult;

// The `m=` payload of one result, with Bing's short field names.
#[derive(Deserialize)]
struct Meta {
    // Full image URL (downloaded and sent).
    #[serde(default)]
    murl: String,
    #[serde(default)]
    turl: String,
    #[serde(default)]
    t: String,
}

fn build_query_url(query: &str) -> String {
    super::with_query(
        crate::config::BING_IMAGES_API_BASE,
        &[
            ("q", query),
            ("first", "0"),
            ("count", "35"),
            ("mmasync", "1"),
        ],
    )
}

// `&amp;` is replaced last, so an escaped `&amp;quot;` doesn't decode twice.
fn unescape(value: &str) -> String {
    value
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn meta_attributes(html: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find("m=\"") {
        rest = &rest[start + 3..];
        match rest.find('"') {
            Some(end) => {
                found.push(&rest[..end]);
                rest = &rest[end + 1..];
            }
            None => break,
        }
    }
    found
}

// Skips `m=` blobs with no image or thumbnail. No results gives an empty list and no error.
fn parse(html: &str) -> Vec<ImageResult> {
    meta_attributes(html)
        .into_iter()
        .filter_map(|raw| serde_json::from_str::<Meta>(&unescape(raw)).ok())
        .filter_map(|meta| super::image_result(meta.t, &meta.murl, &meta.turl))
        .collect()
}

pub(super) async fn search(query: &str) -> Result<Vec<ImageResult>, String> {
    let body = super::fetch_text(&build_query_url(query), None).await?;
    Ok(parse(&body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_url_has_query_count() {
        let url = url::Url::parse(&build_query_url("orange cat")).unwrap();
        let pairs: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(pairs.get("q").map(String::as_str), Some("orange cat"));
        assert_eq!(pairs.get("count").map(String::as_str), Some("35"));
    }

    #[test]
    fn entities_decode_without_double_decoding() {
        assert_eq!(unescape("&quot;a&quot;"), "\"a\"");
        assert_eq!(unescape("a&amp;quot;b"), "a&quot;b");
        assert_eq!(unescape("&lt;i&gt;"), "<i>");
    }

    #[test]
    fn bing_parses_escaped_results() {
        let html = concat!(
            r#"<a class="iusc" m="{&quot;murl&quot;:&quot;https://i/cat.jpg&quot;,"#,
            r#"&quot;turl&quot;:&quot;https://t/cat&quot;,&quot;t&quot;:&quot;Cat&quot;}">"#,
            r#"<a class="iusc" m="{&quot;murl&quot;:&quot;https://i/dog.png&quot;,"#,
            r#"&quot;t&quot;:&quot;Dog&quot;}">"#,
            r#"<a class="iusc" m="{&quot;murl&quot;:&quot;https://i/owl.png&quot;,"#,
            r#"&quot;turl&quot;:&quot;https://t/owl&quot;,&quot;t&quot;:&quot;Owl&quot;}">"#,
            // Not a result blob, and a result with no image: both skipped.
            r#"<div m="{&quot;other&quot;:1}"><a m="{&quot;murl&quot;:&quot;&quot;}">"#,
        );
        let results = parse(html);
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].title, "Cat");
        assert_eq!(results[0].source_url, "https://i/cat.jpg");
        assert_eq!(results[0].thumbnail_url, "https://t/cat");
        assert_eq!(results[1].title, "Owl");
        assert_eq!(results[1].thumbnail_url, "https://t/owl");
    }

    #[test]
    fn unparsable_page_yields_no_results() {
        assert!(parse("<html>blocked</html>").is_empty());
        // An unterminated attribute does not loop or panic.
        assert!(parse(r#"<a m="{&quot;murl"#).is_empty());
    }
}
