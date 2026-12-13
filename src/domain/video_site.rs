//! Video ID, thumbnail and official player URL for a `YouTube` or Vimeo link. Each site's
//! terms allow only that player in another application.

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SiteVideo {
    YouTube { id: String, start: Option<u32> },
    Vimeo { id: String, hash: Option<String> },
}

/// A link to a channel, a playlist or another site gives `None`, and so does an ID that
/// could change the path or host of a request.
pub(crate) fn site_video(url: &str) -> Option<SiteVideo> {
    let parsed = url::Url::parse(url).ok()?;
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return None;
    }
    let host = parsed.host_str()?;
    let host = host.strip_prefix("www.").unwrap_or(host);
    let segments: Vec<&str> = parsed
        .path_segments()
        .map(|segments| segments.filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();
    let query = |key: &str| {
        parsed
            .query_pairs()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.into_owned())
    };
    match host {
        "youtube.com" | "m.youtube.com" => {
            let id = query("v").or_else(|| match segments.as_slice() {
                ["shorts" | "embed" | "live", id, ..] => Some((*id).to_owned()),
                _ => None,
            })?;
            let start = query("t").or_else(|| query("start"));
            youtube(id, start.as_deref())
        }
        "youtu.be" => {
            let id = (*segments.first()?).to_owned();
            youtube(id, query("t").as_deref())
        }
        "vimeo.com" => match segments.as_slice() {
            [id] => vimeo(id, None),
            [id, hash] => vimeo(id, Some(hash)),
            _ => None,
        },
        "player.vimeo.com" => match segments.as_slice() {
            ["video", id] => vimeo(id, query("h").as_deref()),
            _ => None,
        },
        _ => None,
    }
}

fn youtube(id: String, start: Option<&str>) -> Option<SiteVideo> {
    plain_id(&id).then(|| SiteVideo::YouTube {
        id,
        start: start.and_then(seconds),
    })
}

fn vimeo(id: &str, hash: Option<&str>) -> Option<SiteVideo> {
    let numeric = !id.is_empty() && id.len() <= 20 && id.chars().all(|c| c.is_ascii_digit());
    let hash =
        hash.filter(|hash| hash.len() <= 32 && hash.chars().all(|c| c.is_ascii_alphanumeric()));
    numeric.then(|| SiteVideo::Vimeo {
        id: id.to_owned(),
        hash: hash.map(ToOwned::to_owned),
    })
}

// True if the `YouTube` ID cannot change the path or host of a URL.
fn plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 32
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

// Parses a `YouTube` start time: `42`, `42s` or `1h2m3s`.
fn seconds(text: &str) -> Option<u32> {
    if let Ok(plain) = text.parse::<u32>() {
        return Some(plain);
    }
    let mut total: u32 = 0;
    let mut number = String::new();
    for c in text.chars() {
        if c.is_ascii_digit() {
            number.push(c);
            continue;
        }
        let unit = match c {
            'h' => 3600,
            'm' => 60,
            's' => 1,
            _ => return None,
        };
        let value: u32 = number.parse().ok()?;
        total = total.checked_add(value.checked_mul(unit)?)?;
        number.clear();
    }
    (number.is_empty() && total > 0).then_some(total)
}

impl SiteVideo {
    /// `YouTube` only. Vimeo serves its thumbnails through its `oEmbed` API, with no
    /// predictable path.
    pub(crate) fn thumbnail(&self) -> Option<String> {
        match self {
            Self::YouTube { id, .. } => Some(format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg")),
            Self::Vimeo { .. } => None,
        }
    }
}

#[cfg(any(test, feature = "web-embed"))]
pub(crate) mod player {
    use super::SiteVideo;

    /// True only for a URL of the player itself. Any other URL, such as the video's page,
    /// opens in the browser.
    pub(crate) fn stays_in_player(uri: &str) -> bool {
        url::Url::parse(uri).is_ok_and(|url| {
            url.scheme() == "https"
                && matches!(
                    url.host_str(),
                    Some("www.youtube-nocookie.com" | "youtube-nocookie.com" | "player.vimeo.com")
                )
        })
    }

    /// True for `about:blank` and for the page Breve generated, at the `address` Breve gave it.
    /// The main frame shows nothing else.
    pub(crate) fn own_page(uri: Option<&str>, address: &str) -> bool {
        let parse = |text: &str| url::Url::parse(text).ok();
        uri.is_some_and(|uri| {
            uri == "about:blank" || parse(uri).is_some_and(|url| parse(address) == Some(url))
        })
    }

    impl SiteVideo {
        /// Official player URL, set to play at once. `YouTube` plays from its no-cookie host
        /// and Vimeo is asked not to track. `origin` is the origin of the page that holds
        /// the player, which the player's message API needs.
        pub(crate) fn player(&self, origin: &str) -> String {
            match self {
                Self::YouTube { id, start } => {
                    let start = start.map(|s| format!("&start={s}")).unwrap_or_default();
                    let origin: String =
                        url::form_urlencoded::byte_serialize(origin.as_bytes()).collect();
                    format!(
                        "https://www.youtube-nocookie.com/embed/{id}?autoplay=1&rel=0\
                         &enablejsapi=1&origin={origin}{start}"
                    )
                }
                Self::Vimeo { id, hash } => {
                    let hash = hash.as_ref().map(|h| format!("&h={h}")).unwrap_or_default();
                    format!("https://player.vimeo.com/video/{id}?autoplay=1&dnt=1{hash}")
                }
            }
        }

        /// A page at `address` that holds the player in a frame. `YouTube`'s player refuses
        /// a page with no referrer. The page sends its origin. A player does not start
        /// without a click inside it. The page reports when the player is ready and
        /// [`PLAY`] starts it through the message API.
        pub(crate) fn page(&self, address: &str) -> String {
            format!(
                "<!doctype html><html><head><meta charset=\"utf-8\">\
                 <meta name=\"referrer\" content=\"strict-origin-when-cross-origin\">\
                 <style>html,body{{margin:0;height:100%;overflow:hidden;background:#000}}\
                 iframe{{display:block;border:0;width:100%;height:100%}}</style></head>\
                 <body><iframe src=\"{}\" allow=\"autoplay; encrypted-media; fullscreen; \
                 picture-in-picture\" allowfullscreen \
                 referrerpolicy=\"strict-origin-when-cross-origin\"></iframe>\
                 <script>{PLAY_WHEN_READY}</script></body></html>",
                self.player(&origin_of(address))
            )
        }
    }

    fn origin_of(address: &str) -> String {
        url::Url::parse(address)
            .map_or_else(|_| String::new(), |url| url.origin().ascii_serialization())
    }

    /// Name of the message that tells Breve the player is ready.
    pub(crate) const READY_HANDLER: &str = "breve";
    /// Breve runs this call to start the player. A script the page runs on its own
    /// has no click, and the player waits for one.
    pub(crate) const PLAY: &str = "brevePlay()";

    // Reports the player as ready and plays when Breve asks. Only messages from a player
    // host are accepted.
    const PLAY_WHEN_READY: &str = "(function(){var f=document.querySelector('iframe'),site='';\
    function send(m){f.contentWindow.postMessage(JSON.stringify(m),'*');}\
    window.brevePlay=function(){if(site==='youtube')send({event:'command',func:'playVideo',args:''});\
    if(site==='vimeo')send({method:'play'});};\
    window.addEventListener('message',function(e){\
    if(e.origin!=='https://www.youtube-nocookie.com'&&e.origin!=='https://player.vimeo.com')return;\
    var d;try{d=typeof e.data==='string'?JSON.parse(e.data):e.data;}catch(x){return;}\
    if(!d||site)return;\
    if(d.event==='onReady')site='youtube';else if(d.event==='ready')site='vimeo';else return;\
    var h=window.webkit&&window.webkit.messageHandlers&&window.webkit.messageHandlers.breve;\
    if(h)h.postMessage('ready');});\
    f.addEventListener('load',function(){send({event:'listening',id:1,channel:'widget'});});})();";
}

#[cfg(test)]
mod tests {
    use super::player::{own_page, stays_in_player, PLAY, READY_HANDLER};
    use super::{site_video, SiteVideo};

    #[test]
    fn page_script_matches_breve_names() {
        let page = youtube("abc", None).page("https://example.org");
        assert!(page.contains(&format!("messageHandlers.{READY_HANDLER};")));
        let function = PLAY.trim_end_matches("()");
        assert!(page.contains(&format!("window.{function}=function")));
    }

    fn youtube(id: &str, start: Option<u32>) -> SiteVideo {
        SiteVideo::YouTube {
            id: id.to_owned(),
            start,
        }
    }

    #[test]
    fn youtube_link_forms_name_video() {
        for url in [
            "https://www.youtube.com/watch?v=scn_V37K5J8",
            "https://m.youtube.com/watch?v=scn_V37K5J8",
            "https://youtu.be/scn_V37K5J8?si=abc",
            "https://www.youtube.com/shorts/scn_V37K5J8",
            "https://www.youtube.com/embed/scn_V37K5J8",
            "https://www.youtube.com/live/scn_V37K5J8",
        ] {
            assert_eq!(site_video(url), Some(youtube("scn_V37K5J8", None)), "{url}");
        }
    }

    #[test]
    fn youtube_link_parses_start_time() {
        let id = "scn_V37K5J8";
        let at = |url: &str| site_video(url).expect(url);
        assert_eq!(
            at(&format!("https://youtu.be/{id}?t=42")),
            youtube(id, Some(42))
        );
        assert_eq!(
            at(&format!("https://www.youtube.com/watch?v={id}&t=1m30s")),
            youtube(id, Some(90))
        );
        assert_eq!(
            at(&format!("https://www.youtube.com/watch?v={id}&t=1h2m3s")),
            youtube(id, Some(3723))
        );
        assert_eq!(
            at(&format!("https://www.youtube.com/watch?v={id}&t=soon")),
            youtube(id, None),
            "bad time, from start"
        );
    }

    #[test]
    fn vimeo_link_names_video_hash() {
        let vimeo = |id: &str, hash: Option<&str>| {
            Some(SiteVideo::Vimeo {
                id: id.to_owned(),
                hash: hash.map(ToOwned::to_owned),
            })
        };
        assert_eq!(
            site_video("https://vimeo.com/123456789"),
            vimeo("123456789", None)
        );
        assert_eq!(
            site_video("https://vimeo.com/123456789/abc123def"),
            vimeo("123456789", Some("abc123def"))
        );
        assert_eq!(
            site_video("https://player.vimeo.com/video/123456789?h=abc123"),
            vimeo("123456789", Some("abc123"))
        );
        assert_eq!(site_video("https://vimeo.com/channels/staffpicks"), None);
    }

    #[test]
    fn non_video_links_yield_none() {
        for url in [
            "https://youtube.com.evil.example/watch?v=abc",
            "https://notyoutube.com/watch?v=abc",
            "https://www.youtube.com/watch",
            "https://www.youtube.com/watch?v=",
            "https://www.youtube.com/watch?v=../../evil",
            "https://www.youtube.com/watch?v=a/b",
            "https://www.youtube.com/watch?v=a\"b",
            "https://www.youtube.com/playlist?list=abc",
            "https://player.vimeo.com/video/12?h=a\"b",
            "ftp://youtu.be/scn_V37K5J8",
            "not a link",
        ] {
            let video = site_video(url);
            assert!(
                video.is_none() || matches!(video, Some(SiteVideo::Vimeo { hash: None, .. })),
                "{url}"
            );
        }
    }

    #[test]
    fn player_is_official_and_autoplays() {
        let video = youtube("scn_V37K5J8", Some(42));
        assert_eq!(
            video.player("https://example.org"),
            "https://www.youtube-nocookie.com/embed/scn_V37K5J8?autoplay=1&rel=0\
             &enablejsapi=1&origin=https%3A%2F%2Fexample.org&start=42"
        );
        assert_eq!(
            video.thumbnail().as_deref(),
            Some("https://i.ytimg.com/vi/scn_V37K5J8/hqdefault.jpg")
        );
        let page = video.page("https://example.org/Breve/");
        assert!(page.contains(&format!(
            "<iframe src=\"{}\"",
            video.player("https://example.org")
        )));
        assert!(page.contains("referrerpolicy=\"strict-origin-when-cross-origin\""));
        let private = site_video("https://vimeo.com/123456789/abc123").unwrap();
        assert_eq!(
            private.player("https://example.org"),
            "https://player.vimeo.com/video/123456789?autoplay=1&dnt=1&h=abc123"
        );
        assert_eq!(private.thumbnail(), None);
    }

    #[test]
    fn only_player_urls_play_in_row() {
        assert!(stays_in_player(
            "https://www.youtube-nocookie.com/embed/abc"
        ));
        assert!(stays_in_player("https://player.vimeo.com/video/123"));
        assert!(!stays_in_player("https://www.youtube.com/watch?v=abc"));
        assert!(!stays_in_player(
            "http://www.youtube-nocookie.com/embed/abc"
        ));
        assert!(!stays_in_player(
            "https://www.youtube-nocookie.com.evil.example/"
        ));
        assert!(!stays_in_player("not an address"));
    }

    #[test]
    fn only_own_page_in_frame() {
        let address = "https://example.org/Breve/";
        assert!(own_page(Some(address), address));
        assert!(own_page(Some("about:blank"), address));
        assert!(!own_page(Some("https://evil.example/"), address));
        assert!(!own_page(
            Some("https://www.youtube-nocookie.com/embed/x"),
            address
        ));
        assert!(!own_page(Some("file:///etc/passwd"), address));
        assert!(!own_page(None, address));
    }
}
