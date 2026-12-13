use wildmatch::WildMatch;

use super::super::invite_risk::{server_rule_matches, too_broad};

/// The entity matches `room_id` or an alias exactly, or as a glob unless the glob is too broad.
/// IDs compare case-sensitively.
pub(crate) fn room_rule_matches(entity: &str, room_id: &str, aliases: &[String]) -> bool {
    let candidates = std::iter::once(room_id).chain(aliases.iter().map(String::as_str));
    if !entity.contains(['*', '?']) {
        return candidates.into_iter().any(|id| id == entity);
    }
    if too_broad(entity) {
        return false;
    }
    let rule = WildMatch::new(entity);
    candidates.into_iter().any(|id| rule.matches(id))
}

/// Matches the server in the room ID (before version 12) or the server in an alias.
pub(crate) fn server_rule_names_room(entity: &str, room_id: &str, aliases: &[String]) -> bool {
    std::iter::once(room_id)
        .chain(aliases.iter().map(String::as_str))
        .filter_map(|id| id.split_once(':').map(|(_, server)| server))
        .filter(|server| !server.is_empty())
        .any(|server| server_rule_matches(entity, server))
}

#[cfg(test)]
mod tests {
    use super::{room_rule_matches, server_rule_names_room};

    fn aliases() -> Vec<String> {
        vec!["#spam:bad.org".to_owned(), "#other:fine.org".to_owned()]
    }

    #[test]
    fn room_rule_matches_id_address() {
        assert!(room_rule_matches("!a:example.org", "!a:example.org", &[]));
        assert!(room_rule_matches(
            "#spam:bad.org",
            "!a:example.org",
            &aliases()
        ));
        assert!(
            !room_rule_matches("!A:example.org", "!a:example.org", &[]),
            "IDs are case sensitive"
        );
        assert!(!room_rule_matches(
            "!b:example.org",
            "!a:example.org",
            &aliases()
        ));
    }

    #[test]
    fn room_glob_unless_too_broad() {
        assert!(room_rule_matches("#spam*", "!a:example.org", &aliases()));
        assert!(room_rule_matches("!?:example.org", "!a:example.org", &[]));
        assert!(!room_rule_matches("*", "!a:example.org", &aliases()));
        assert!(!room_rule_matches("*:*", "!a:example.org", &aliases()));
    }

    #[test]
    fn server_rule_checks_id_addresses() {
        assert!(server_rule_names_room("example.org", "!a:example.org", &[]));
        assert!(server_rule_names_room("bad.org", "!opaque", &aliases()));
        assert!(server_rule_names_room("*.org", "!opaque", &aliases()));
        assert!(!server_rule_names_room(
            "good.org",
            "!a:example.org",
            &aliases()
        ));
        assert!(
            !server_rule_names_room("*", "!a:example.org", &aliases()),
            "too broad"
        );
    }

    #[test]
    fn server_rule_skips_opaque_room() {
        assert!(!server_rule_names_room("example.org", "!opaque", &[]));
    }
}
