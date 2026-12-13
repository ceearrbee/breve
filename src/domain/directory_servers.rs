use matrix_sdk::ruma::{OwnedServerName, RoomId, ServerName};

const FROM_ROOMS: usize = 5;
/// Maximum number of servers the user added.
pub(crate) const RECENT: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Listing {
    pub server: &'static str,
    pub title: &'static str,
    pub about: &'static str,
    /// True if the server hosts the rooms it lists. A join can then go through it. A search
    /// service only indexes rooms.
    pub routes: bool,
}

/// The listings, in the order of [`crate::config::FEATURED_DIRECTORIES`]. Each one answers
/// the spec's room directory request over federation. The user's homeserver sends that
/// request, and only for a search the user starts.
pub(crate) fn listings() -> Vec<Listing> {
    let words = [
        (
            true,
            crate::support::i18n::N_("The Matrix.org directory"),
            crate::support::i18n::N_("Rooms selected by the Matrix.org Foundation"),
        ),
        (
            false,
            crate::support::i18n::N_("MatrixRooms.info"),
            crate::support::i18n::N_(
                "Searches public rooms across many servers. Your search queries are sent to this service",
            ),
        ),
    ];
    crate::config::FEATURED_DIRECTORIES
        .iter()
        .zip(words)
        .map(|(server, (routes, title, about))| Listing {
            server,
            title,
            about,
            routes,
        })
        .collect()
}

/// `choices` without the listings the user turned off. The user's own homeserver is listed
/// first and always stays.
pub(crate) fn offered(choices: Vec<String>, off: &[String]) -> Vec<String> {
    choices
        .into_iter()
        .enumerate()
        .filter(|(at, server)| *at == 0 || !off.iter().any(|seen| seen == server))
        .map(|(_, server)| server)
        .collect()
}

/// A search service can't route joins.
pub(crate) fn routes_joins(server: &str) -> bool {
    !listings()
        .iter()
        .any(|listing| listing.server == server && !listing.routes)
}

pub(crate) fn featured_on(off: &[String]) -> Vec<&'static str> {
    listings()
        .into_iter()
        .map(|listing| listing.server)
        .filter(|server| !off.iter().any(|seen| seen == server))
        .collect()
}

/// `off` after the switch for `server` changes to `on`, without duplicates.
pub(crate) fn set_listing(off: &[String], server: &str, on: bool) -> Vec<String> {
    let mut out: Vec<String> = off.iter().filter(|seen| *seen != server).cloned().collect();
    if !on {
        out.push(server.to_owned());
    }
    out
}

/// The servers to offer, without duplicates: the user's homeserver first, then the featured
/// servers, then the servers of the user's rooms (most rooms first), then the servers the
/// user added.
pub(crate) fn choices(
    own: &str,
    featured: &[&str],
    room_servers: &[String],
    recent: &[String],
) -> Vec<String> {
    let mut out: Vec<String> = vec![own.to_owned()];
    let mut add = |server: &str| {
        if !server.is_empty() && !out.iter().any(|seen| seen == server) {
            out.push(server.to_owned());
        }
    };
    for server in featured {
        add(server);
    }
    let mut counts: Vec<(&String, usize)> = Vec::new();
    for server in room_servers {
        match counts.iter_mut().find(|(seen, _)| *seen == server) {
            Some((_, count)) => *count += 1,
            None => counts.push((server, 1)),
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    for (server, _) in counts.into_iter().take(FROM_ROOMS) {
        add(server);
    }
    for server in recent {
        add(server);
    }
    out
}

/// `recent` with `server` first, without duplicates, up to [`RECENT`] entries.
pub(crate) fn remember(recent: &[String], server: &str) -> Vec<String> {
    let mut out = vec![server.to_owned()];
    out.extend(recent.iter().filter(|seen| *seen != server).cloned());
    out.truncate(RECENT);
    out
}

/// True if the user added `server` and no other source offers it. `fixed` is [`choices`] without
/// the recent servers.
pub(crate) fn forgettable(server: &str, recent: &[String], fixed: &[String]) -> bool {
    recent.iter().any(|seen| seen == server) && !fixed.iter().any(|seen| seen == server)
}

pub(crate) fn forget(recent: &[String], server: &str) -> Vec<String> {
    recent
        .iter()
        .filter(|seen| *seen != server)
        .cloned()
        .collect()
}

/// Accepts text with a scheme or path, such as a pasted URL, and returns the server name.
pub(crate) fn parse_server(text: &str) -> Option<OwnedServerName> {
    let text = text.trim();
    let host = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"))
        .unwrap_or(text);
    let host = host.split('/').next().unwrap_or_default();
    OwnedServerName::try_from(host.to_ascii_lowercase()).ok()
}

/// The server whose directory listed the room comes first, then the server in the room ID.
pub(crate) fn join_via(room_id: &RoomId, browsed: Option<&ServerName>) -> Vec<OwnedServerName> {
    let mut via: Vec<OwnedServerName> = browsed.map(ServerName::to_owned).into_iter().collect();
    if let Some(own) = room_id.server_name() {
        if !via.iter().any(|server| server == own) {
            via.push(own.to_owned());
        }
    }
    via
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::{room_id, server_name};

    use super::{
        choices, featured_on, forget, join_via, listings, parse_server, remember, set_listing,
        RECENT,
    };

    #[test]
    fn each_listing_has_text_server() {
        let all = listings();
        assert_eq!(all.len(), crate::config::FEATURED_DIRECTORIES.len());
        assert!(all
            .iter()
            .any(|listing| listing.server == "matrixrooms.info"));
        assert!(all
            .iter()
            .all(|listing| !listing.title.is_empty() && !listing.about.is_empty()));
    }

    #[test]
    fn disabled_listing_is_not_offered() {
        assert_eq!(featured_on(&[]), ["matrix.org", "matrixrooms.info"]);
        assert_eq!(featured_on(&strings(&["matrixrooms.info"])), ["matrix.org"]);
        assert_eq!(featured_on(&strings(&["unknown.org"])).len(), 2);
    }

    #[test]
    fn disabled_listing_hides_its_server() {
        let all = super::choices(
            "matrix.org",
            &featured_on(&[]),
            &strings(&["matrix.org", "matrixrooms.info", "other.org"]),
            &strings(&["matrixrooms.info"]),
        );
        let off = strings(&["matrix.org", "matrixrooms.info"]);
        assert_eq!(
            super::offered(all, &off),
            strings(&["matrix.org", "other.org"])
        );
    }

    #[test]
    fn search_service_routes_no_joins() {
        assert!(!super::routes_joins("matrixrooms.info"));
        assert!(super::routes_joins("matrix.org"));
        assert!(super::routes_joins("other.org"));
    }

    #[test]
    fn listing_switch_adds_server_once() {
        let off = set_listing(&[], "matrixrooms.info", false);
        assert_eq!(off, strings(&["matrixrooms.info"]));
        assert_eq!(set_listing(&off, "matrixrooms.info", false), off);
        assert!(set_listing(&off, "matrixrooms.info", true).is_empty());
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    #[test]
    fn own_server_first_no_duplicates() {
        let offered = choices(
            "home.example",
            &["matrix.org"],
            &strings(&[
                "b.example",
                "a.example",
                "b.example",
                "home.example",
                "matrix.org",
            ]),
            &strings(&["c.example", "a.example"]),
        );
        assert_eq!(
            offered,
            [
                "home.example",
                "matrix.org",
                "b.example",
                "a.example",
                "c.example"
            ]
        );
    }

    #[test]
    fn rooms_offer_most_common_servers() {
        let rooms = strings(&["a", "b", "c", "d", "e", "f", "f"]);
        let offered = choices("home", &[], &rooms, &[]);
        assert_eq!(offered.len(), 6);
        assert_eq!(offered[1], "f", "the most rooms first");
    }

    #[test]
    fn remembered_server_first_list_capped() {
        let recent = strings(&["a", "b"]);
        assert_eq!(remember(&recent, "b"), ["b", "a"]);
        let full: Vec<String> = (0..RECENT).map(|n| format!("s{n}.example")).collect();
        let kept = remember(&full, "new.example");
        assert_eq!(kept.len(), RECENT);
        assert_eq!(kept[0], "new.example");
    }

    #[test]
    fn typed_server_drops_scheme_path() {
        assert_eq!(
            parse_server(" https://Example.org/path ")
                .as_deref()
                .map(matrix_sdk::ruma::ServerName::as_str),
            Some("example.org")
        );
        assert_eq!(
            parse_server("matrix.org")
                .as_deref()
                .map(matrix_sdk::ruma::ServerName::as_str),
            Some("matrix.org")
        );
        assert!(parse_server("not a server").is_none());
        assert!(parse_server("").is_none());
    }

    #[test]
    fn join_tries_directory_server_first() {
        let room = room_id!("!abc:origin.example");
        let via = join_via(room, Some(server_name!("dir.example")));
        let via: Vec<&str> = via.iter().map(|server| server.as_str()).collect();
        assert_eq!(via, ["dir.example", "origin.example"]);
        let own = join_via(room, Some(server_name!("origin.example")));
        assert_eq!(own.len(), 1);
        assert_eq!(join_via(room, None).len(), 1);
    }

    #[test]
    fn only_recent_servers_forgettable() {
        let recent = strings(&["added.example", "matrix.org"]);
        let fixed = strings(&["own.example", "matrix.org"]);
        assert!(super::forgettable("added.example", &recent, &fixed));
        assert!(
            !super::forgettable("matrix.org", &recent, &fixed),
            "featured"
        );
        assert!(!super::forgettable("own.example", &recent, &fixed));
        assert!(!super::forgettable("other.example", &recent, &fixed));
    }

    #[test]
    fn forgotten_server_leaves_recent_list() {
        let recent = strings(&["a.example", "b.example"]);
        assert_eq!(forget(&recent, "a.example"), ["b.example"]);
        assert_eq!(forget(&recent, "other.example"), recent);
        assert!(forget(&[], "a.example").is_empty());
    }
}
