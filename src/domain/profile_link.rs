//! Picks the profile that opens a Matrix link (`matrix:` or matrix.to), by matching servers.

use matrix_sdk::ruma::OwnedServerName;

use super::matrix_uri::Target;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Known<K> {
    pub(crate) key: K,
    pub(crate) server: String,
    /// True for this process's own profile.
    pub(crate) this: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LinkProfile<K> {
    Here,
    Forward(K),
    /// Several other profiles match and this one does not.
    Ask(Vec<K>),
}

/// Servers `uri` names, from its alias, room ID or user ID. A v12 room ID has no server part, so
/// its `via` servers count. A URI that does not parse names none.
pub(crate) fn servers_of(uri: &str) -> Vec<OwnedServerName> {
    let Some(target) = super::matrix_uri::parse(uri) else {
        return Vec::new();
    };
    let own = match &target {
        Target::Room(id) => id.server_name().map(ToOwned::to_owned),
        Target::Alias(alias) => Some(alias.server_name().to_owned()),
        Target::User(user) => Some(user.server_name().to_owned()),
    };
    match own {
        Some(server) => vec![server],
        None => super::matrix_uri::join_target(uri)
            .map(|(_, via)| via)
            .unwrap_or_default(),
    }
}

/// `Here` if our server matches, nothing matches, or the link has no server. One other match
/// gets `Forward`, more than one gets `Ask`.
pub(crate) fn profile_for_link<K: Clone>(uri: &str, profiles: &[Known<K>]) -> LinkProfile<K> {
    let servers = servers_of(uri);
    let matches = |known: &&Known<K>| {
        servers
            .iter()
            .any(|server| server.as_str().eq_ignore_ascii_case(&known.server))
    };
    let found: Vec<&Known<K>> = profiles.iter().filter(matches).collect();
    if found.iter().any(|known| known.this) {
        return LinkProfile::Here;
    }
    match found.as_slice() {
        [] => LinkProfile::Here,
        [one] => LinkProfile::Forward(one.key.clone()),
        several => LinkProfile::Ask(several.iter().map(|known| known.key.clone()).collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(key: &'static str, server: &str, this: bool) -> Known<&'static str> {
        Known {
            key,
            server: server.to_owned(),
            this,
        }
    }

    fn profiles() -> Vec<Known<&'static str>> {
        vec![
            known("home", "home.org", true),
            known("work", "work.example", false),
            known("club", "club.example", false),
            known("club2", "CLUB.example", false),
        ]
    }

    #[test]
    fn unknown_server_link_opens_here() {
        for uri in [
            "matrix:r/room:elsewhere.org",
            "matrix:u/alice:elsewhere.org",
            "https://matrix.to/#/!abc:elsewhere.org",
        ] {
            assert_eq!(
                profile_for_link(uri, &profiles()),
                LinkProfile::Here,
                "{uri}"
            );
        }
    }

    #[test]
    fn one_other_profile_forwards_link() {
        for uri in [
            "matrix:r/team:work.example",
            "matrix:u/bob:work.example?action=chat",
            "matrix:roomid/abc:work.example",
            "https://matrix.to/#/#team:work.example",
        ] {
            assert_eq!(
                profile_for_link(uri, &profiles()),
                LinkProfile::Forward("work"),
                "{uri}"
            );
        }
    }

    #[test]
    fn several_other_profiles_ask() {
        assert_eq!(
            profile_for_link("matrix:r/fun:club.example", &profiles()),
            LinkProfile::Ask(vec!["club", "club2"])
        );
    }

    #[test]
    fn own_profile_wins_matching_server() {
        let mut list = profiles();
        list.push(known("home2", "home.org", false));
        assert_eq!(
            profile_for_link("matrix:r/lobby:home.org", &list),
            LinkProfile::Here
        );
        list.reverse();
        assert_eq!(
            profile_for_link("matrix:u/friend:home.org", &list),
            LinkProfile::Here
        );
    }

    #[test]
    fn v12_room_id_matches_via() {
        const V12: &str = "matrix:roomid/0dZg4rUq9Wf2kVxH7cLbN1sYtE5mPaJ3oRiK8uGwD6h";
        let with_via = format!("{V12}?via=work.example");
        assert_eq!(servers_of(&with_via), ["work.example"]);
        assert_eq!(
            profile_for_link(&with_via, &profiles()),
            LinkProfile::Forward("work")
        );
        assert!(servers_of(V12).is_empty());
        assert_eq!(profile_for_link(V12, &profiles()), LinkProfile::Here);
    }

    #[test]
    fn server_room_id_ignores_via() {
        assert_eq!(
            servers_of("matrix:roomid/abc:old.example?via=work.example"),
            ["old.example"]
        );
    }

    #[test]
    fn unparsed_link_opens_here() {
        assert!(servers_of("https://example.org/").is_empty());
        assert_eq!(
            profile_for_link("https://example.org/", &profiles()),
            LinkProfile::Here
        );
    }

    #[test]
    fn no_own_forwards_to_match() {
        let list = vec![known("work", "work.example", false)];
        assert_eq!(
            profile_for_link("matrix:r/team:work.example", &list),
            LinkProfile::Forward("work")
        );
    }
}
