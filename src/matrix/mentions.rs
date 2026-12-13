//! Parses a composed message body into MSC3952 intentional mentions.

use matrix_sdk::ruma::events::Mentions;
use matrix_sdk::ruma::matrix_uri::MatrixId;
use matrix_sdk::ruma::MatrixToUri;

/// A Markdown link to a `matrix.to` user becomes a user mention (as ruma parses it), and a bare
/// `@room` token becomes a room mention. Link text and plain-text user IDs mention nobody, as a
/// display name can contain one.
pub(crate) fn parse_mentions(body: &str) -> Mentions {
    let mut mentions = Mentions::new();
    let targets = body
        .split("](")
        .skip(1)
        .filter_map(|rest| rest.split(|c: char| c == ')' || c.is_whitespace()).next());
    for token in targets {
        if let Ok(uri) = MatrixToUri::parse(token) {
            if let MatrixId::User(user) = uri.id() {
                mentions.user_ids.insert(user.clone());
            }
        }
    }
    mentions.room = body
        .split(|c: char| c.is_whitespace())
        .any(|t| t.trim_end_matches(|c: char| !c.is_alphanumeric()) == "@room");
    mentions
}

#[cfg(test)]
mod tests {
    use super::parse_mentions;

    #[test]
    fn encoded_paren_link_names_person() {
        let m = parse_mentions("[Eve](https://matrix.to/#/@x%29%3Cb%3Ey:evil.example) hi");
        assert!(
            m.user_ids
                .iter()
                .any(|u| u.as_str() == "@x)<b>y:evil.example"),
            "{:?}",
            m.user_ids
        );
    }

    #[test]
    fn extracts_user_links_and_room() {
        let m = parse_mentions("[Bob](https://matrix.to/#/@bob:example.org) and @room hi");
        assert!(m.user_ids.iter().any(|u| u.as_str() == "@bob:example.org"));
        assert!(m.room);
    }

    #[test]
    fn mentions_ignore_room_alias_links() {
        let m = parse_mentions(
            "see [#r](https://matrix.to/#/#alias:example.org) [x](https://matrix.to/#/!room:example.org) plain",
        );
        assert!(m.user_ids.is_empty());
        assert!(!m.room);
    }

    #[test]
    fn link_text_url_no_mention() {
        let m = parse_mentions(
            "[https://matrix.to/#/@admin:example.org](https://matrix.to/#/@bob:example.org) and https://matrix.to/#/@carol:example.org",
        );
        let ids: Vec<&str> = m.user_ids.iter().map(|u| u.as_str()).collect();
        assert_eq!(ids, ["@bob:example.org"]);
    }

    // Links from other clients may have `via` servers or an encoded colon.
    #[test]
    fn query_or_encoded_link_user() {
        let m = parse_mentions(
            "[A](https://matrix.to/#/@alice:example.org?via=example.org) [C](https://matrix.to/#/%40carol%3Aexample.org)",
        );
        let mut ids: Vec<&str> = m.user_ids.iter().map(|u| u.as_str()).collect();
        ids.sort_unstable();
        assert_eq!(ids, ["@alice:example.org", "@carol:example.org"]);
    }

    #[test]
    fn decodes_percent_encoded_at() {
        let m = parse_mentions("[Bob](https://matrix.to/#/%40bob:example.org)");
        assert!(m.user_ids.iter().any(|u| u.as_str() == "@bob:example.org"));
    }
}
