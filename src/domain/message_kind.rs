/// Event kind for filtering, where a text message with a web link counts as `Link`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    /// Text, notice, emote, or an event this device cannot decrypt.
    #[default]
    Message,
    Link,
    Media,
    File,
    RoomEvent,
}

pub(crate) fn of_text(body: &str) -> Kind {
    if has_web_link(body) {
        Kind::Link
    } else {
        Kind::Message
    }
}

/// Matches `http` and `https` case-insensitively.
pub(crate) fn has_web_link(body: &str) -> bool {
    body.split(|c: char| c.is_whitespace() || c == '<' || c == '(' || c == '[')
        .any(|word| {
            let word = word.to_ascii_lowercase();
            ["http://", "https://"].iter().any(|scheme| {
                word.strip_prefix(scheme)
                    .is_some_and(|rest| rest.chars().next().is_some_and(char::is_alphanumeric))
            })
        })
}

#[cfg(test)]
mod tests {
    use super::{has_web_link, of_text, Kind};

    #[test]
    fn web_address_is_link() {
        assert_eq!(of_text("see https://example.org/a"), Kind::Link);
        assert_eq!(of_text("HTTP://Example.org"), Kind::Link);
        assert_eq!(of_text("(https://example.org)"), Kind::Link);
        assert_eq!(of_text("plain words"), Kind::Message);
    }

    #[test]
    fn bad_scheme_host_not_link() {
        assert!(!has_web_link("https://"));
        assert!(!has_web_link("xhttps://example.org"));
        assert!(!has_web_link("ftp://example.org"));
        assert!(!has_web_link(""));
    }
}
