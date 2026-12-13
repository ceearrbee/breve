//! Link preview the sender put in the message (MSC4095, `com.beeper.linkpreviews`).
//! A card reads it first and the homeserver doesn't fetch the link's page.

const KEY: &str = "com.beeper.linkpreviews";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Bundled {
    pub url: String,
    pub title: String,
    pub description: String,
    /// Image `mxc://` URI. An encrypted image is skipped.
    pub image: Option<String>,
}

/// The preview in `content` whose `matched_url` is `url`; `None` without a title and image.
pub(crate) fn bundled(content: &serde_json::Value, url: &str) -> Option<Bundled> {
    let previews = content.get(KEY)?.as_array()?;
    let preview = previews
        .iter()
        .find(|preview| preview.get("matched_url").and_then(|v| v.as_str()) == Some(url))?;
    let text = |key: &str| {
        preview
            .get(key)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    let encrypted = preview.get("beeper:image:encryption").is_some();
    let image = preview
        .get("og:image")
        .and_then(serde_json::Value::as_str)
        .filter(|image| image.starts_with("mxc://") && !encrypted)
        .map(str::to_owned);
    let bundled = Bundled {
        url: url.to_owned(),
        title: text("og:title"),
        description: text("og:description"),
        image,
    };
    (!bundled.title.is_empty() || bundled.image.is_some()).then_some(bundled)
}

#[cfg(test)]
mod tests {
    use super::bundled;
    use serde_json::json;

    #[test]
    fn reads_preview_for_link() {
        let content = json!({
            "body": "see https://a.example/x",
            "com.beeper.linkpreviews": [
                {"matched_url": "https://other.example", "og:title": "Other"},
                {"matched_url": "https://a.example/x", "og:title": " Page ",
                 "og:description": "About", "og:image": "mxc://h/pic"},
            ],
        });
        let found = bundled(&content, "https://a.example/x").expect("a preview");
        assert_eq!(found.title, "Page");
        assert_eq!(found.description, "About");
        assert_eq!(found.image.as_deref(), Some("mxc://h/pic"));
    }

    #[test]
    fn bundled_skips_empty_encrypted_images() {
        assert!(bundled(&json!({"body": "x"}), "https://a.example").is_none());
        let empty = json!({"com.beeper.linkpreviews": [{"matched_url": "https://a.example"}]});
        assert!(bundled(&empty, "https://a.example").is_none());
        let sealed = json!({"com.beeper.linkpreviews": [{
            "matched_url": "https://a.example", "og:title": "T",
            "og:image": "mxc://h/p", "beeper:image:encryption": {"v": "v2"},
        }]});
        let found = bundled(&sealed, "https://a.example").expect("the title stays");
        assert_eq!(found.image, None);
        let not_mxc = json!({"com.beeper.linkpreviews": [{
            "matched_url": "https://a.example", "og:image": "https://tracker.example/p",
        }]});
        assert!(
            bundled(&not_mxc, "https://a.example").is_none(),
            "only homeserver media"
        );
    }
}
