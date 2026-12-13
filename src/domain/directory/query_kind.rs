use matrix_sdk::ruma::{OwnedRoomOrAliasId, OwnedServerName};

use super::super::matrix_uri::{self, Target};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum QueryKind {
    /// A room ID or alias, and the servers the link says to join through.
    Room {
        target: OwnedRoomOrAliasId,
        via: Vec<OwnedServerName>,
    },
    /// A link to a user, which Join a Room can't open.
    NotARoom,
    Search,
}

pub(crate) fn read(text: &str) -> QueryKind {
    let text = text.trim();
    if let Some((target, via)) = matrix_uri::join_target(text) {
        return QueryKind::Room { target, via };
    }
    if matches!(matrix_uri::parse(text), Some(Target::User(_)))
        || matrix_sdk::ruma::UserId::parse(text).is_ok()
    {
        return QueryKind::NotARoom;
    }
    QueryKind::Search
}

/// The trimmed clipboard text, if it names one room. Other text, such as a long or
/// multi-line copy, isn't used to fill the field.
pub(crate) fn from_clipboard(text: &str) -> Option<String> {
    const LONGEST: usize = 512;
    let text = text.trim();
    let one_line = !text.contains(['\n', '\r']);
    (one_line && text.len() <= LONGEST && matches!(read(text), QueryKind::Room { .. }))
        .then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{from_clipboard, read, QueryKind};

    #[test]
    fn clipboard_fills_only_room() {
        assert_eq!(
            from_clipboard("  #rust:example.org\n").as_deref(),
            Some("#rust:example.org")
        );
        assert!(from_clipboard("https://matrix.to/#/#rust:example.org").is_some());
        assert!(from_clipboard("@alice:example.org").is_none());
        assert!(from_clipboard("a shopping list").is_none());
        assert!(from_clipboard("#a:example.org\n#b:example.org").is_none());
        let long = format!("#{}:example.org", "a".repeat(600));
        assert!(from_clipboard(&long).is_none());
    }

    fn room(text: &str) -> (String, Vec<String>) {
        match read(text) {
            QueryKind::Room { target, via } => (
                target.to_string(),
                via.iter().map(ToString::to_string).collect(),
            ),
            other => panic!("{text} is not a room: {other:?}"),
        }
    }

    #[test]
    fn alias_id_give_no_servers() {
        assert_eq!(
            room("#rust:example.org"),
            ("#rust:example.org".to_owned(), vec![])
        );
        assert_eq!(
            room("!a:example.org"),
            ("!a:example.org".to_owned(), vec![])
        );
    }

    #[test]
    fn whitespace_around_address_trimmed() {
        assert_eq!(room("  #rust:example.org \n").0, "#rust:example.org");
    }

    #[test]
    fn link_parses_target_and_via() {
        let (target, via) = room("https://matrix.to/#/!a:example.org?via=one.org&via=two.org");
        assert_eq!(target, "!a:example.org");
        assert_eq!(via, ["one.org", "two.org"]);
        let (target, via) = room("matrix:roomid/a:example.org?via=one.org");
        assert_eq!(target, "!a:example.org");
        assert_eq!(via, ["one.org"]);
        assert_eq!(room("matrix:r/rust:example.org").0, "#rust:example.org");
    }

    #[test]
    fn person_link_is_not_room() {
        assert_eq!(read("@bob:example.org"), QueryKind::NotARoom);
        assert_eq!(
            read("https://matrix.to/#/@bob:example.org"),
            QueryKind::NotARoom
        );
        assert_eq!(read("matrix:u/bob:example.org"), QueryKind::NotARoom);
    }

    #[test]
    fn plain_words_partial_alias_search() {
        assert_eq!(read("rust"), QueryKind::Search);
        assert_eq!(read("#rust"), QueryKind::Search);
        assert_eq!(read(""), QueryKind::Search);
        assert_eq!(
            read("https://example.org/#/!a:example.org"),
            QueryKind::Search
        );
    }

    #[test]
    fn alias_capitals_stay_as_typed() {
        assert_eq!(room("#Rust:Example.org").0, "#Rust:Example.org");
    }
}
