//! The GIPHY API. The key travels as a query parameter, so log URLs only through
//! [`crate::support::net::describe`]. No analytics: no `random_id`, `customer_id` or pingback.

use serde::Deserialize;

use super::{Gif, KeyCheck};

const LIMIT: &str = "24";
const RATING: &str = "pg-13";
// The GIF renditions of a result, without clips.
const BUNDLE: &str = "messaging_non_clips";
// The largest original that a send uses. A larger one sends `fixed_height` instead.
const SEND_MAX: u64 = 8 * 1024 * 1024;

#[derive(Deserialize)]
struct Response {
    data: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(default)]
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    username: String,
    user: Option<User>,
    #[serde(default)]
    images: Images,
}

#[derive(Default, Deserialize)]
struct User {
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    username: String,
}

#[derive(Default, Deserialize)]
struct Images {
    original: Option<Rendition>,
    fixed_width: Option<Rendition>,
    fixed_width_small: Option<Rendition>,
    fixed_height: Option<Rendition>,
}

#[derive(Deserialize)]
struct Rendition {
    #[serde(default)]
    url: String,
    // The size of the GIF in bytes, which GIPHY writes as text.
    #[serde(default)]
    size: Option<serde_json::Value>,
}

impl Rendition {
    fn bytes(&self) -> Option<u64> {
        match self.size.as_ref()? {
            serde_json::Value::String(text) => text.parse().ok(),
            value => value.as_u64(),
        }
    }
}

fn url_of(rendition: Option<&Rendition>) -> Option<&str> {
    rendition
        .map(|r| r.url.as_str())
        .filter(|url| !url.is_empty())
}

fn grid_url(images: &Images) -> Option<&str> {
    url_of(images.fixed_width.as_ref()).or_else(|| url_of(images.fixed_width_small.as_ref()))
}

// The rendition a send uploads: the original if small enough, else fixed-height, else any.
fn send_url(images: &Images) -> Option<&str> {
    let original = images.original.as_ref();
    url_of(original.filter(|r| r.bytes().is_some_and(|bytes| bytes <= SEND_MAX)))
        .or_else(|| url_of(images.fixed_height.as_ref()))
        .or_else(|| url_of(original))
        .or_else(|| grid_url(images))
}

// The caption under a GIF: the user's display name, else the user name, else nothing.
fn creator_caption(user: Option<&User>, username: &str) -> Option<String> {
    let user = user.map_or(["", ""], |user| [&user.display_name, &user.username]);
    user.into_iter()
        .chain([username])
        .map(str::trim)
        .find(|name| !name.is_empty())
        .map(str::to_owned)
}

// Endpoint and parameters of a search, or of trending for a blank `query`, without the key.
fn search_params(query: &str, lang: Option<&str>) -> (&'static str, Vec<(&'static str, String)>) {
    let query = query.trim();
    let mut params = vec![
        ("limit", LIMIT.to_owned()),
        ("rating", RATING.to_owned()),
        ("bundle", BUNDLE.to_owned()),
    ];
    if query.is_empty() {
        return ("trending", params);
    }
    params.push(("q", query.to_owned()));
    if let Some(lang) = lang {
        params.push(("lang", lang.to_owned()));
    }
    ("search", params)
}

// The GIFs of a page, in the order GIPHY gave them. A result with no image to show is dropped.
fn parse(json: &str) -> Result<Vec<Gif>, String> {
    let response: Response = serde_json::from_str(json).map_err(|error| error.to_string())?;
    Ok(response
        .data
        .into_iter()
        .filter_map(|item| {
            Some(Gif {
                preview_url: grid_url(&item.images)?.to_owned(),
                full_url: send_url(&item.images)?.to_owned(),
                creator: creator_caption(item.user.as_ref(), &item.username),
                id: item.id,
                title: item.title,
            })
        })
        .collect())
}

const IDS_PER_CALL: usize = 100;

// Returns `fetched` in the order of `requested` and drops an id that didn't come back.
fn order_by(requested: &[String], mut fetched: Vec<Gif>) -> Vec<Gif> {
    requested
        .iter()
        .filter_map(|id| {
            let pos = fetched.iter().position(|gif| &gif.id == id)?;
            Some(fetched.swap_remove(pos))
        })
        .collect()
}

// Sends one request to `endpoint` (blank for the by-id endpoint) with `key` and returns the body.
async fn get(key: &str, endpoint: &str, params: &[(&str, String)]) -> Result<String, String> {
    let mut url = format!("{}/gifs", crate::config::GIPHY_API_BASE);
    if !endpoint.is_empty() {
        url = format!("{url}/{endpoint}");
    }
    crate::support::net::get_text(&url, |request| {
        request.query(&[("api_key", key.trim())]).query(params)
    })
    .await
}

/// Searches GIPHY for `query` in `lang`, and a blank `query` gets the trending GIFs.
pub(super) async fn search(key: &str, query: &str, lang: Option<&str>) -> Result<Vec<Gif>, String> {
    let (endpoint, params) = search_params(query, lang);
    parse(&get(key, endpoint, &params).await?)
}

/// The GIFs of `ids`, in that order, looked up again. GIPHY forbids keeping copies of its URLs.
/// An id that GIPHY no longer has is dropped.
pub(crate) async fn by_ids(key: &str, ids: &[String]) -> Result<Vec<Gif>, String> {
    let mut fetched = Vec::new();
    for chunk in ids.chunks(IDS_PER_CALL) {
        let params = [("ids", chunk.join(","))];
        fetched.extend(parse(&get(key, "", &params).await?)?);
    }
    Ok(order_by(ids, fetched))
}

/// Checks `key` with one request that sends no search terms and asks for one trending GIF.
pub(super) async fn check_key(key: &str) -> KeyCheck {
    let url = format!("{}/gifs/trending", crate::config::GIPHY_API_BASE);
    let status = crate::support::net::status_of(&url, |request| {
        request.query(&[("api_key", key.trim()), ("limit", "1")])
    })
    .await;
    super::key_check_of(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"{"data":[
        {"type":"gif","id":"id-1","title":"Happy Dog GIF by Some Studio","username":"somestudio",
         "user":{"username":"somestudio","display_name":"Some Studio"},
         "images":{"original":{"url":"original-1","width":"480","height":"480","size":"2000000"},
                   "fixed_width":{"url":"fw-1","width":"200","height":"200","size":"300000"},
                   "fixed_width_small":{"url":"fws-1","width":"100","height":"100","size":"90000"},
                   "fixed_height":{"url":"fh-1","width":"200","height":"200","size":"310000"}},
         "analytics_response_payload":"x","analytics":{"onload":{"url":"pingback-1"}}},
        {"type":"gif","id":"id-2","title":"","username":"",
         "images":{"original":{"url":"original-2","size":"9000000"},
                   "fixed_width_small":{"url":"fws-2","size":"80000"},
                   "fixed_height":{"url":"fh-2","size":"400000"}}}
    ],"pagination":{"total_count":2,"count":2,"offset":0},"meta":{"status":200,"msg":"OK"}}"#;

    #[test]
    fn page_parses_in_order() {
        let gifs = parse(PAGE).expect("the page parses");
        let urls: Vec<_> = gifs
            .iter()
            .map(|g| (g.preview_url.as_str(), g.full_url.as_str()))
            .collect();
        assert_eq!(urls, [("fw-1", "original-1"), ("fws-2", "fh-2")]);
        assert_eq!(gifs[0].title, "Happy Dog GIF by Some Studio");
    }

    fn rendition(url: &str, size: Option<serde_json::Value>) -> Rendition {
        Rendition {
            url: url.to_owned(),
            size,
        }
    }

    #[test]
    fn missing_rendition_falls_back() {
        let only_original = Images {
            original: Some(rendition("o", Some("9999999999".into()))),
            ..Images::default()
        };
        assert_eq!(grid_url(&only_original), None);
        assert_eq!(
            send_url(&only_original),
            Some("o"),
            "too large, only rendition"
        );
        let numeric = Images {
            original: Some(rendition("o", Some(1000.into()))),
            fixed_height: Some(rendition("fh", None)),
            fixed_width: Some(rendition("", None)),
            fixed_width_small: Some(rendition("fws", None)),
        };
        assert_eq!(send_url(&numeric), Some("o"), "numeric size counts");
        assert_eq!(grid_url(&numeric), Some("fws"), "empty URL skipped");
        let unknown_size = Images {
            original: Some(rendition("o", None)),
            fixed_height: Some(rendition("fh", None)),
            ..Images::default()
        };
        assert_eq!(send_url(&unknown_size), Some("fh"));
        let page = r#"{"data":[{"id":"x","images":{}},{"id":"y"}]}"#;
        assert!(parse(page).expect("the page parses").is_empty());
    }

    #[test]
    fn parameters_carry_no_identifier() {
        let (endpoint, search) = search_params(" cats ", Some("en"));
        assert_eq!(endpoint, "search");
        assert!(search.contains(&("q", "cats".to_owned())));
        assert!(search.contains(&("lang", "en".to_owned())));
        assert!(search.contains(&("rating", "pg-13".to_owned())));
        let (endpoint, trending) = search_params("  ", Some("en"));
        assert_eq!(endpoint, "trending");
        assert!(trending.iter().all(|(name, _)| *name != "q"));
        for (name, _) in search.iter().chain(&trending) {
            assert!(
                !["random_id", "customer_id", "api_key"].contains(name),
                "{name}"
            );
        }
    }

    #[test]
    fn caption_names_creator() {
        let gifs = parse(PAGE).expect("the page parses");
        assert_eq!(gifs[0].creator.as_deref(), Some("Some Studio"));
        assert_eq!(gifs[0].id, "id-1");
        assert_eq!(gifs[1].creator, None, "blank user name");
        let user = User {
            display_name: " ".to_owned(),
            username: "studio".to_owned(),
        };
        assert_eq!(creator_caption(Some(&user), "").as_deref(), Some("studio"));
        assert_eq!(creator_caption(None, "maker").as_deref(), Some("maker"));
        assert_eq!(creator_caption(Some(&User::default()), " "), None);
    }

    #[test]
    fn lookup_keeps_saved_order() {
        let gif = |id: &str| Gif {
            id: id.to_owned(),
            title: String::new(),
            preview_url: String::new(),
            full_url: String::new(),
            creator: None,
        };
        let requested: Vec<String> = ["c", "gone", "a", "b"].map(str::to_owned).to_vec();
        let ordered = order_by(&requested, vec![gif("a"), gif("b"), gif("c")]);
        let ids: Vec<_> = ordered.iter().map(|g| g.id.as_str()).collect();
        assert_eq!(ids, ["c", "a", "b"]);
        assert!(order_by(&requested, Vec::new()).is_empty());
    }

    #[test]
    fn refusal_is_error() {
        let refused = r#"{"meta":{"status":401,"msg":"Unauthorized"}}"#;
        assert!(parse(refused).is_err());
        assert!(parse("<html>").is_err());
    }
}
