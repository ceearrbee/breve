use linkify::{LinkFinder, LinkKind};

const WEB_SCHEMES: [&str; 2] = ["http", "https"];
// A schemeless link right after one of these is the server part of an ID or alias.
const ID_SIGILS: [char; 5] = ['@', ':', '#', '!', '/'];
// Sentence punctuation that is not part of a URL.
const TRAILING: [char; 11] = ['.', ',', ';', ':', '!', '?', ')', ']', '}', '"', '\''];

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Found {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) href: String,
}

pub(crate) fn find_links(text: &str) -> Vec<Found> {
    let mut finder = LinkFinder::new();
    finder.url_must_have_scheme(false);
    let mut found = Vec::new();
    for (start, token) in tokens(text) {
        if let Some(link) = scheme_link(token) {
            found.push(Found {
                start,
                end: start + link.len(),
                href: link.to_owned(),
            });
            continue;
        }
        for link in finder.links(token) {
            let before = token[..link.start()].chars().next_back();
            if let Some(href) = href_of(link.as_str(), link.kind(), before) {
                found.push(Found {
                    start: start + link.start(),
                    end: start + link.end(),
                    href,
                });
            }
        }
    }
    found
}

fn tokens(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = None;
    for (at, character) in text.char_indices() {
        match (character.is_whitespace(), start) {
            (true, Some(from)) => {
                out.push((from, &text[from..at]));
                start = None;
            }
            (false, None) => start = Some(at),
            _ => {}
        }
    }
    if let Some(from) = start {
        out.push((from, &text[from..]));
    }
    out
}

// A `matrix:` or `mailto:` link at the start of `token`, minus trailing punctuation. The
// link finder does not recognize schemes that lack `//`.
fn scheme_link(token: &str) -> Option<&str> {
    let scheme = token.get(..7)?.to_ascii_lowercase();
    let link = token.trim_end_matches(TRAILING);
    let valid = match scheme.as_str() {
        "matrix:" => crate::domain::matrix_uri::parse(link).is_some(),
        "mailto:" => link.len() > scheme.len() && url::Url::parse(link).is_ok(),
        _ => false,
    };
    valid.then_some(link)
}

// The URL a found `link` opens, or `None` for a non-web scheme or a host that follows an
// ID sigil.
fn href_of(link: &str, kind: &LinkKind, before: Option<char>) -> Option<String> {
    let href = match kind {
        LinkKind::Email => format!("mailto:{link}"),
        LinkKind::Url => {
            if let Some((scheme, _)) = link.split_once("://") {
                if !WEB_SCHEMES.contains(&scheme.to_ascii_lowercase().as_str()) {
                    return None;
                }
                link.to_owned()
            } else {
                if before.is_some_and(|sigil| ID_SIGILS.contains(&sigil)) || !names_a_host(link) {
                    return None;
                }
                format!("https://{link}")
            }
        }
        _ => return None,
    };
    url::Url::parse(&href).is_ok().then_some(href)
}

// A schemeless link names a host only under a public suffix. `notes.txt`, `e.g` and
// `1.5` are not links.
fn names_a_host(link: &str) -> bool {
    let host = link
        .split(['/', '?', '#', ':'])
        .next()
        .unwrap_or_default()
        .to_lowercase();
    psl::domain(host.as_bytes()).is_some_and(|domain| domain.suffix().is_known())
}

/// Web URLs in `text` that the timeline links, once each and in order. Only `http` and
/// `https`, normalized by the `url` crate. A `matrix.to` link is a mention or permalink and is
/// left out.
pub(crate) fn web_links(text: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    find_links(text)
        .into_iter()
        .filter_map(|found| web_link(&found.href))
        .filter(|url| seen.insert(url.clone()))
        .collect()
}

/// `href` as a normalized web URL, or `None` for another scheme, a `matrix.to` link, or a
/// URL that does not parse.
pub(crate) fn web_link(href: &str) -> Option<String> {
    let url = url::Url::parse(href.trim()).ok()?;
    let web = matches!(url.scheme(), "http" | "https");
    (web && url.host_str().is_some_and(|host| host != "matrix.to")).then(|| url.into())
}

#[cfg(test)]
mod tests {
    use super::{find_links, web_links};

    fn links(text: &str) -> Vec<(&str, String)> {
        find_links(text)
            .into_iter()
            .map(|link| (&text[link.start..link.end], link.href))
            .collect()
    }

    #[test]
    fn scheme_web_address_is_link() {
        assert_eq!(
            links("see https://a.example/x for more"),
            [("https://a.example/x", "https://a.example/x".to_owned())]
        );
        assert_eq!(
            links("go to http://a.example."),
            [("http://a.example", "http://a.example".to_owned())]
        );
    }

    #[test]
    fn schemeless_web_address_opens_https() {
        assert_eq!(
            links("try www.example.org today"),
            [("www.example.org", "https://www.example.org".to_owned())]
        );
        assert_eq!(
            links("example.com/path?q=1, then"),
            [(
                "example.com/path?q=1",
                "https://example.com/path?q=1".to_owned()
            )]
        );
    }

    #[test]
    fn email_address_opens_mail() {
        assert_eq!(
            links("write to alice@example.org"),
            [("alice@example.org", "mailto:alice@example.org".to_owned())]
        );
        assert_eq!(
            links("or mailto:bo@example.org."),
            [("mailto:bo@example.org", "mailto:bo@example.org".to_owned())]
        );
    }

    #[test]
    fn matrix_address_is_link() {
        assert_eq!(
            links("join matrix:r/breve:example.org now"),
            [(
                "matrix:r/breve:example.org",
                "matrix:r/breve:example.org".to_owned()
            )]
        );
    }

    #[test]
    fn user_id_alias_not_links() {
        assert!(links("ask @alice:example.org").is_empty());
        assert!(links("in #breve:example.org or !abc:example.org").is_empty());
    }

    #[test]
    fn number_abbrev_file_not_links() {
        assert!(links("version 1.5 of e.g. this").is_empty());
        assert!(links("open notes.txt and photo.jpg").is_empty());
        assert!(links("javascript:alert(1) and ftp://a.example/x").is_empty());
        assert!(links("just plain text").is_empty());
    }

    #[test]
    fn brackets_trailing_punctuation_stay_out() {
        assert_eq!(
            links("(see https://a.example/wiki/A_(b))."),
            [(
                "https://a.example/wiki/A_(b)",
                "https://a.example/wiki/A_(b)".to_owned()
            )]
        );
    }

    #[test]
    fn web_links_each_url_once() {
        assert_eq!(
            web_links("see https://A.example/x, example.org and https://a.example/x again"),
            ["https://a.example/x", "https://example.org/"]
        );
    }

    #[test]
    fn web_links_skip_mention_mail() {
        let text = "https://matrix.to/#/@bob:example.org mailto:a@b.example a@b.example notes.txt \
                    matrix:u/ed:hs ftp://files.example/a";
        assert_eq!(web_links(text), Vec::<String>::new());
    }
}
