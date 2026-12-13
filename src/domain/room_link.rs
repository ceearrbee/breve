#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    Next,
    Earlier,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FollowPrompt {
    pub heading: String,
    pub body: String,
    pub verb: String,
}

const NAME_CAP: usize = 80;

/// `name` and `members` come from the room summary, when there is one. `server` is the
/// server part of the room ID.
pub(crate) fn follow_words(
    direction: Direction,
    name: Option<&str>,
    server: Option<&str>,
    members: Option<u64>,
) -> FollowPrompt {
    use gettextrs::gettext;
    let (heading, lead) = match direction {
        Direction::Next => (gettext("Join the New Room?"), gettext("The new room")),
        Direction::Earlier => (
            gettext("Join the Earlier Room?"),
            gettext("The earlier room"),
        ),
    };
    let name = name.map(|name| match name.char_indices().nth(NAME_CAP) {
        Some((at, _)) => format!("{}…", &name[..at]),
        None => name.to_owned(),
    });
    let fill = crate::support::i18n::fill;
    let mut body = match (&name, server) {
        (Some(name), Some(server)) => fill(
            &gettext("{room} is “{name}” on {server}."),
            &[("{room}", &lead), ("{name}", name), ("{server}", server)],
        ),
        (Some(name), None) => fill(
            &gettext("{room} is “{name}”."),
            &[("{room}", &lead), ("{name}", name)],
        ),
        (None, Some(server)) => fill(
            &gettext("{room} is on {server}."),
            &[("{room}", &lead), ("{server}", server)],
        ),
        (None, None) => gettext("Couldn't load details about this room."),
    };
    match members {
        Some(count) => {
            body.push(' ');
            body.push_str(&crate::support::i18n::ngettext(
                "It has {n} member.",
                "It has {n} members.",
                count,
            ));
        }
        None if name.is_some() || server.is_some() => {
            body.push(' ');
            body.push_str(&gettext("Couldn't load more details."));
        }
        None => {}
    }
    FollowPrompt {
        heading,
        body,
        verb: gettext("Join"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn question_names_room_server() {
        let words = follow_words(
            Direction::Next,
            Some("Book club"),
            Some("example.org"),
            Some(3),
        );
        assert_eq!(words.heading, "Join the New Room?");
        assert_eq!(words.verb, "Join");
        assert!(words.body.contains("“Book club”"), "{}", words.body);
        assert!(words.body.contains("example.org"), "{}", words.body);
        assert!(words.body.contains("It has 3 members."), "{}", words.body);
        assert!(!words.body.contains('{'), "{}", words.body);
    }

    #[test]
    fn two_directions_have_own_headings() {
        let earlier = follow_words(Direction::Earlier, Some("Old"), Some("hs"), None);
        assert_eq!(earlier.heading, "Join the Earlier Room?");
        assert!(
            earlier.body.starts_with("The earlier room"),
            "{}",
            earlier.body
        );
    }

    #[test]
    fn one_member_reads_singular() {
        let words = follow_words(Direction::Next, Some("A"), Some("hs"), Some(1));
        assert!(words.body.contains("It has 1 member."), "{}", words.body);
    }

    #[test]
    fn room_without_summary_says_so() {
        let words = follow_words(Direction::Next, None, Some("example.org"), None);
        assert!(words.body.contains("example.org"), "{}", words.body);
        assert!(words.body.contains("Couldn't load"), "{}", words.body);
        let bare = follow_words(Direction::Next, None, None, None);
        assert!(bare.body.contains("Couldn't load"), "{}", bare.body);
    }

    #[test]
    fn long_name_cut_braces_kept() {
        let long = "x".repeat(10_000);
        let words = follow_words(Direction::Next, Some(&long), Some("hs"), None);
        assert!(words.body.chars().count() < 250, "{}", words.body.len());
        let braces = follow_words(Direction::Next, Some("{server}"), Some("hs"), None);
        assert!(braces.body.contains("“{server}”"), "{}", braces.body);
    }
}
