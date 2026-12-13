use matrix_sdk::ruma::matrix_uri::MatrixId;
use matrix_sdk::ruma::{
    MatrixToUri, MatrixUri, OwnedRoomAliasId, OwnedRoomId, OwnedRoomOrAliasId, OwnedServerName,
    OwnedUserId, RoomAliasId, RoomId,
};

/// Prefix of a `matrix.to` link. A Markdown link starting with it is a user or room mention.
pub(crate) const MATRIX_TO: &str = "https://matrix.to/#/";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Room(OwnedRoomId),
    Alias(OwnedRoomAliasId),
    User(OwnedUserId),
}

/// Parses a `matrix:` URI or `matrix.to` link; `None` if it names nothing the app can open.
pub(crate) fn parse(uri: &str) -> Option<Target> {
    let uri = uri.trim();
    let id = if let Ok(address) = MatrixUri::parse(uri) {
        address.id().clone()
    } else {
        MatrixToUri::parse(uri).ok()?.id().clone()
    };
    reduce(&id)
}

/// Accepts a bare `#alias:server` or `!id:server`, or a `matrix:` URI or `matrix.to` link to
/// a room, plus the servers the link routes through. A user link gives `None`.
pub(crate) fn join_target(text: &str) -> Option<(OwnedRoomOrAliasId, Vec<OwnedServerName>)> {
    let text = text.trim();
    if let Ok(id) = OwnedRoomOrAliasId::try_from(text) {
        return Some((id, Vec::new()));
    }
    let (id, via) = if let Ok(address) = MatrixUri::parse(text) {
        (address.id().clone(), address.via().to_vec())
    } else {
        let link = MatrixToUri::parse(text).ok()?;
        (link.id().clone(), link.via().to_vec())
    };
    let room = match reduce(&id)? {
        Target::Room(room) => OwnedRoomOrAliasId::from(room),
        Target::Alias(alias) => OwnedRoomOrAliasId::from(alias),
        Target::User(_) => return None,
    };
    Some((room, via))
}

/// Parses `/join` arguments: a room as [`join_target`] reads it, then extra servers that
/// add to the link's. `None` if the first word names no room or a later word is not a
/// server name.
pub(crate) fn join_args(text: &str) -> Option<(OwnedRoomOrAliasId, Vec<OwnedServerName>)> {
    let mut words = text.split_whitespace();
    let (room, mut via) = join_target(words.next()?)?;
    for word in words {
        let server = OwnedServerName::try_from(word).ok()?;
        if !via.contains(&server) {
            via.push(server);
        }
    }
    Some((room, via))
}

/// `matrix.to` link for the room: the alias if it has one, else the room ID plus servers
/// to route through. It grants no access, and an invite-only room still needs an invite.
pub(crate) fn invite_link(
    alias: Option<&RoomAliasId>,
    room_id: &RoomId,
    via: &[OwnedServerName],
) -> String {
    match alias {
        Some(alias) => alias.matrix_to_uri().to_string(),
        None => room_id.matrix_to_uri_via(via.iter().cloned()).to_string(),
    }
}

// A permalink to one event reduces to its room.
fn reduce(id: &MatrixId) -> Option<Target> {
    match id {
        MatrixId::Room(room) => Some(Target::Room(room.clone())),
        MatrixId::RoomAlias(alias) => Some(Target::Alias(alias.clone())),
        MatrixId::User(user) => Some(Target::User(user.clone())),
        MatrixId::Event(room_or_alias, _) => {
            if room_or_alias.is_room_id() {
                RoomId::parse(room_or_alias.as_str()).ok().map(Target::Room)
            } else {
                RoomAliasId::parse(room_or_alias.as_str())
                    .ok()
                    .map(Target::Alias)
            }
        }
        // Ruma marks this enum non-exhaustive.
        _ => None,
    }
}

/// `@alice:example.org` gives `alice`, which serves as the name of a user with no display name.
/// A string that is not a user ID is returned whole.
pub(crate) fn localpart(mxid: &str) -> &str {
    let bare = mxid.strip_prefix('@').unwrap_or(mxid);
    bare.split_once(':').map_or(bare, |(local, _)| local)
}

#[cfg(test)]
mod tests {
    use super::{join_args, parse, Target};

    #[test]
    fn invite_link_alias_or_id() {
        use matrix_sdk::ruma::{room_alias_id, room_id, server_name};
        let room = room_id!("!abc:example.org");
        assert_eq!(
            super::invite_link(Some(room_alias_id!("#trip:example.org")), room, &[]),
            "https://matrix.to/#/%23trip:example.org"
        );
        let link = super::invite_link(None, room, &[server_name!("example.org").to_owned()]);
        assert!(
            link.starts_with("https://matrix.to/#/!abc:example.org"),
            "{link}"
        );
        assert!(link.contains("via=example.org"), "{link}");
    }

    #[test]
    fn join_args_read_room_servers() {
        let (room, via) = join_args("#trip:example.org one.example two.example").expect("a room");
        assert_eq!(room.as_str(), "#trip:example.org");
        let via: Vec<&str> = via.iter().map(|server| server.as_str()).collect();
        assert_eq!(via, ["one.example", "two.example"]);
        let (_, via) = join_args(
            "https://matrix.to/#/!abc:example.org?via=example.org one.example example.org",
        )
        .expect("a link");
        let via: Vec<&str> = via.iter().map(|server| server.as_str()).collect();
        assert_eq!(
            via,
            ["example.org", "one.example"],
            "via servers deduplicated"
        );
        assert!(join_args("#trip:example.org not a server!").is_none());
        assert!(
            join_args("@alice:example.org").is_none(),
            "user ID rejected"
        );
        assert!(join_args("   ").is_none());
    }

    #[test]
    fn web_link_is_not_target() {
        assert_eq!(parse("https://example.org/page"), None);
        assert_eq!(parse("https://matrix.org/ecosystem/"), None);
        assert_eq!(parse("mailto:a@example.org"), None);
    }

    #[test]
    fn join_takes_bare_address_link() {
        use super::join_target;
        let (id, via) = join_target(" #breve:mozilla.org ").expect("an alias");
        assert_eq!(id.as_str(), "#breve:mozilla.org");
        assert!(via.is_empty());
        let (id, via) =
            join_target("https://matrix.to/#/!abc:example.org?via=example.org").expect("a room");
        assert_eq!(id.as_str(), "!abc:example.org");
        assert_eq!(via.len(), 1);
        let (id, _) = join_target("https://matrix.to/#/%23breve:mozilla.org").expect("an alias");
        assert_eq!(id.as_str(), "#breve:mozilla.org");
        let (id, _) = join_target("matrix:r/breve:mozilla.org").expect("an alias");
        assert_eq!(id.as_str(), "#breve:mozilla.org");
    }

    #[test]
    fn join_rejects_person_plain_text() {
        use super::join_target;
        assert!(join_target("https://matrix.to/#/@bob:example.org").is_none());
        assert!(join_target("breve").is_none());
        assert!(join_target("").is_none());
    }

    #[test]
    fn matrix_to_link_names_room() {
        let out = parse("https://matrix.to/#/!abc:example.org");
        assert_eq!(
            out,
            Some(Target::Room("!abc:example.org".try_into().unwrap()))
        );
    }

    #[test]
    fn matrix_to_link_names_alias() {
        let out = parse("https://matrix.to/#/%23breve:mozilla.org");
        assert_eq!(
            out,
            Some(Target::Alias("#breve:mozilla.org".try_into().unwrap()))
        );
    }

    #[test]
    fn matrix_to_link_names_person() {
        let out = parse("https://matrix.to/#/@bob:example.org");
        assert_eq!(
            out,
            Some(Target::User("@bob:example.org".try_into().unwrap()))
        );
    }

    #[test]
    fn permalink_reduces_to_room() {
        let out = parse("https://matrix.to/#/!abc:example.org/$event?via=example.org");
        assert_eq!(
            out,
            Some(Target::Room("!abc:example.org".try_into().unwrap()))
        );
    }

    #[test]
    fn matrix_scheme_names_room_alias() {
        assert_eq!(
            parse("matrix:roomid/abc:example.org"),
            Some(Target::Room("!abc:example.org".try_into().unwrap()))
        );
        assert_eq!(
            parse("matrix:r/breve:mozilla.org"),
            Some(Target::Alias("#breve:mozilla.org".try_into().unwrap()))
        );
    }

    #[test]
    fn matrix_scheme_names_person() {
        assert_eq!(
            parse("matrix:u/bob:example.org"),
            Some(Target::User("@bob:example.org".try_into().unwrap()))
        );
    }

    #[test]
    fn unopenable_address_gives_none() {
        assert_eq!(parse("https://example.org/hello"), None);
        assert_eq!(parse(""), None);
        assert_eq!(parse("matrix:"), None);
        assert_eq!(parse("https://matrix.to/#/not-an-id"), None);
    }

    // GApplication delivers the URI as a GFile. A matrix.to link keeps its target in
    // the fragment, which the GFile must preserve.
    #[test]
    fn address_survives_gfile_round_trip() {
        for raw in [
            "https://matrix.to/#/!abc:example.org",
            "https://matrix.to/#/@bob:example.org",
            "matrix:r/breve:mozilla.org",
        ] {
            use gtk::gio::prelude::FileExt;
            let round_tripped = gtk::gio::File::for_uri(raw).uri();
            assert_eq!(parse(&round_tripped), parse(raw), "{raw} file form matches");
            assert!(parse(&round_tripped).is_some(), "{raw} reduced to nothing");
        }
    }

    #[test]
    fn surrounding_whitespace_is_ignored() {
        let out = parse("  https://matrix.to/#/!abc:example.org  ");
        assert_eq!(
            out,
            Some(Target::Room("!abc:example.org".try_into().unwrap()))
        );
    }
}
