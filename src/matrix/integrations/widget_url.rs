//! Widgets served by a manager (such as its sticker picker) call its API with the `scalar_token` in
//! their URL, as Element does. The URL holds the token. It never reaches the log.

use url::Url;

use super::discovery::Manager;
use super::token::Token;

const TOKEN_KEY: &str = "scalar_token";

/// Origin match only. Element matches a path prefix from its config. Breve has no such list, and
/// Dimension serves widgets beside the API path.
pub(crate) fn belongs_to(manager: &Manager, widget: &Url) -> bool {
    let Ok(api) = Url::parse(&manager.api_url) else {
        return false;
    };
    api.scheme() == "https" && widget.origin() == api.origin()
}

/// Replaces any earlier `scalar_token`.
pub(crate) fn with_token(widget: &Url, token: &Token) -> Url {
    let mut url = widget.clone();
    let kept: Vec<(String, String)> = widget
        .query_pairs()
        .filter(|(key, _)| key != TOKEN_KEY)
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    url.query_pairs_mut()
        .clear()
        .extend_pairs(kept)
        .append_pair(TOKEN_KEY, token.expose());
    url
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manager(api: &str) -> Manager {
        Manager {
            api_url: api.to_owned(),
            ui_url: api.to_owned(),
            home: false,
        }
    }

    fn url(text: &str) -> Url {
        Url::parse(text).expect("a test address")
    }

    #[test]
    fn api_origin_widget_belongs() {
        let dimension = manager("https://dim.example/api/v1/scalar");
        assert!(belongs_to(
            &dimension,
            &url("https://dim.example/widgets/stickerpicker?a=1")
        ));
        assert!(belongs_to(
            &manager("https://dim.example:443/api"),
            &url("https://dim.example/w")
        ));
    }

    #[test]
    fn other_host_scheme_port_excluded() {
        let scalar = manager("https://scalar.example/api");
        assert!(!belongs_to(&scalar, &url("https://other.example/api/w")));
        assert!(!belongs_to(
            &scalar,
            &url("https://evil.scalar.example/api")
        ));
        assert!(!belongs_to(&scalar, &url("http://scalar.example/api/w")));
        assert!(!belongs_to(
            &scalar,
            &url("https://scalar.example:8443/api/w")
        ));
    }

    #[test]
    fn insecure_manager_no_widget() {
        let plain = manager("http://scalar.example/api");
        assert!(!belongs_to(&plain, &url("http://scalar.example/api/w")));
        assert!(!belongs_to(
            &manager("not a url"),
            &url("https://a.example/")
        ));
    }

    #[test]
    fn token_joins_query_replacing_earlier() {
        let token = Token::new("t&k=1".to_owned());
        let out = with_token(
            &url("https://dim.example/w?scalar_token=old&room_id=%21r%3Aexample.org&x"),
            &token,
        );
        let pairs: Vec<(String, String)> = out.query_pairs().into_owned().collect();
        assert_eq!(
            pairs,
            vec![
                ("room_id".to_owned(), "!r:example.org".to_owned()),
                ("x".to_owned(), String::new()),
                ("scalar_token".to_owned(), "t&k=1".to_owned()),
            ]
        );
        assert_eq!(out.path(), "/w");
        let bare = with_token(&url("https://dim.example/w#frag"), &token);
        assert_eq!(bare.query(), Some("scalar_token=t%26k%3D1"));
        assert_eq!(bare.fragment(), Some("frag"));
    }
}
