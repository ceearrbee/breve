//! The lines of the sheet shown before a join, about what can happen to your messages. A safe
//! fact is a green line, a risk is orange, and a ban list is a stop.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    Safe,
    Risk,
    Note,
    Stop,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Line {
    pub tone: Tone,
    pub title: String,
    pub detail: Option<String>,
}

impl Line {
    fn new(tone: Tone, title: String, detail: Option<String>) -> Self {
        Self {
            tone,
            title,
            detail,
        }
    }
}

/// Each `None` is a fact the homeserver didn't give.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SheetFacts {
    pub encrypted: Option<bool>,
    /// `joined`, `invited`, `shared` or `world_readable`.
    pub history: Option<String>,
    pub world_readable: bool,
    pub bridges: Vec<String>,
    /// How many days the homeserver keeps a message.
    pub retention_days: Option<u64>,
    /// A ban list that includes the room: the list's name and its reason.
    pub flagged: Option<(String, Option<String>)>,
}

/// The lines for "Your messages", with the stop first.
pub(crate) fn lines(facts: &SheetFacts) -> Vec<Line> {
    let mut out = Vec::new();
    if let Some((list, reason)) = &facts.flagged {
        out.push(Line::new(
            Tone::Stop,
            gettextrs::gettext("Listed on ban list {list}").replace("{list}", list),
            reason
                .as_ref()
                .map(|reason| gettextrs::gettext("Reason: {reason}").replace("{reason}", reason)),
        ));
    }
    match facts.encrypted {
        Some(true) => out.push(Line::new(
            Tone::Safe,
            gettextrs::gettext("Encrypted"),
            Some(gettextrs::gettext("Only members can read messages.")),
        )),
        Some(false) => out.push(Line::new(
            Tone::Risk,
            gettextrs::gettext("Not encrypted"),
            Some(gettextrs::gettext(
                "Admins of each homeserver in the room can read messages.",
            )),
        )),
        None => {}
    }
    let history = if facts.world_readable {
        Some("world_readable")
    } else {
        facts.history.as_deref()
    };
    match history {
        Some("world_readable") => out.push(Line::new(
            Tone::Risk,
            gettextrs::gettext("Anyone can read, even without an account"),
            Some(gettextrs::gettext(
                "Messages may appear in search engines and public archives.",
            )),
        )),
        Some("shared") => out.push(Line::new(
            Tone::Risk,
            gettextrs::gettext("People who join later can read earlier messages"),
            None,
        )),
        Some("joined" | "invited") => out.push(Line::new(
            Tone::Safe,
            gettextrs::gettext("Members can only read messages sent after they join"),
            Some(gettextrs::gettext(
                "People who join later can't read earlier messages.",
            )),
        )),
        _ => {}
    }
    for bridge in &facts.bridges {
        out.push(Line::new(
            Tone::Risk,
            gettextrs::gettext("Bridged to {network}").replace("{network}", bridge),
            Some(
                gettextrs::gettext(
                    "People on {network} can see your messages, display name, and picture.",
                )
                .replace("{network}", bridge),
            ),
        ));
    }
    if let Some(days) = facts.retention_days {
        out.push(Line::new(
            Tone::Note,
            gettextrs::gettext("The homeserver keeps messages for {days} days.")
                .replace("{days}", &days.to_string()),
            None,
        ));
    }
    out
}

/// The main risks of a room, as one line in a list of rooms (the suggested rooms, Join All).
pub(crate) fn main_risk(facts: &SheetFacts) -> Option<String> {
    let risks: Vec<String> = lines(facts)
        .into_iter()
        .filter(|line| matches!(line.tone, Tone::Risk | Tone::Stop))
        .map(|line| line.title)
        .take(2)
        .collect();
    (!risks.is_empty()).then(|| risks.join(" · "))
}

// The most servers the sheet names. A link can list many.
const SHOWN_SERVERS: usize = 5;

/// The servers a link or `/join` routes the join through, or `None` when it names none. The
/// link text can differ from its target. The sheet shows them.
pub(crate) fn via_line(via: &[&str]) -> Option<String> {
    if via.is_empty() {
        return None;
    }
    let shown: Vec<&str> = via.iter().take(SHOWN_SERVERS).copied().collect();
    let mut line = gettextrs::gettext("Through {servers}").replace("{servers}", &shown.join(", "));
    if via.len() > SHOWN_SERVERS {
        let more = u32::try_from(via.len() - SHOWN_SERVERS).unwrap_or(u32::MAX);
        line = crate::support::i18n::ngettext(
            "{list}, and {n} more homeserver",
            "{list}, and {n} more homeservers",
            more,
        )
        .replace("{list}", &line);
    }
    Some(line)
}

/// Whether the sheet asks to join: the caller said so, or the loaded join rule only takes
/// a request. An invite or a membership lets the account join whatever the rule. A
/// knock-restricted room lets members of its spaces join, and the sheet tries a join.
pub(crate) fn asks(
    given: bool,
    rule: Option<crate::domain::directory::JoinRule>,
    held: Option<crate::domain::directory::Membership>,
) -> bool {
    use crate::domain::directory::{JoinRule, Membership};
    if matches!(held, Some(Membership::Invite | Membership::Join)) {
        return given;
    }
    given || rule == Some(JoinRule::Knock)
}

/// Whether a refused join can become a request: the room takes one, and the account is neither
/// banned nor already invited, joined or asking.
pub(crate) fn asks_after_refusal(
    rule: Option<crate::domain::directory::JoinRule>,
    held: Option<crate::domain::directory::Membership>,
) -> bool {
    use crate::domain::directory::{JoinRule, Membership};
    rule == Some(JoinRule::KnockRestricted) && matches!(held, None | Some(Membership::Leave))
}

/// The line under a user who runs the room, with the number of rooms shared with them.
pub(crate) fn shared_line(shared: usize) -> String {
    match shared {
        0 => gettextrs::gettext("No rooms with you"),
        1 => gettextrs::gettext("In 1 room with you"),
        n => gettextrs::gettext("In {count} rooms with you").replace("{count}", &n.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn via_line_names_five_servers() {
        assert_eq!(via_line(&[]), None);
        assert_eq!(
            via_line(&["a.org", "b.org"]).as_deref(),
            Some("Through a.org, b.org")
        );
        let many = [
            "1.org", "2.org", "3.org", "4.org", "5.org", "6.org", "7.org",
        ];
        assert_eq!(
            via_line(&many).as_deref(),
            Some("Through 1.org, 2.org, 3.org, 4.org, 5.org, and 2 more homeservers")
        );
        assert_eq!(
            via_line(&many[..6]).as_deref(),
            Some("Through 1.org, 2.org, 3.org, 4.org, 5.org, and 1 more homeserver")
        );
    }

    #[test]
    fn knock_room_asks_to_join() {
        use crate::domain::directory::{JoinRule, Membership};
        assert!(asks(false, Some(JoinRule::Knock), None));
        assert!(asks(false, Some(JoinRule::Knock), Some(Membership::Leave)));
        assert!(asks(true, None, None));
        assert!(!asks(false, Some(JoinRule::Public), None));
        assert!(!asks(false, Some(JoinRule::KnockRestricted), None));
        assert!(!asks(false, None, None));
    }

    #[test]
    fn refused_space_room_takes_request() {
        use crate::domain::directory::{JoinRule, Membership};
        let rule = Some(JoinRule::KnockRestricted);
        assert!(asks_after_refusal(rule, None));
        assert!(asks_after_refusal(rule, Some(Membership::Leave)));
        for held in [
            Membership::Invite,
            Membership::Join,
            Membership::Knock,
            Membership::Ban,
        ] {
            assert!(!asks_after_refusal(rule, Some(held)), "{held:?}");
        }
        for other in [JoinRule::Public, JoinRule::Restricted, JoinRule::Invite] {
            assert!(!asks_after_refusal(Some(other), None), "{other:?}");
        }
        assert!(!asks_after_refusal(None, None));
    }

    #[test]
    fn invite_to_knock_room_joins() {
        use crate::domain::directory::{JoinRule, Membership};
        assert!(!asks(
            false,
            Some(JoinRule::Knock),
            Some(Membership::Invite)
        ));
        assert!(!asks(false, Some(JoinRule::Knock), Some(Membership::Join)));
    }

    #[test]
    fn quiet_room_has_green_lines() {
        let facts = SheetFacts {
            encrypted: Some(true),
            history: Some("joined".to_owned()),
            ..SheetFacts::default()
        };
        let tones: Vec<Tone> = lines(&facts).iter().map(|line| line.tone).collect();
        assert_eq!(tones, [Tone::Safe, Tone::Safe]);
        assert_eq!(main_risk(&facts), None);
    }

    #[test]
    fn risky_room_lists_each_risk() {
        let facts = SheetFacts {
            encrypted: Some(false),
            world_readable: true,
            history: Some("shared".to_owned()),
            bridges: vec!["Discord".to_owned()],
            retention_days: Some(90),
            ..SheetFacts::default()
        };
        let titles: Vec<String> = lines(&facts).into_iter().map(|line| line.title).collect();
        assert_eq!(
            titles,
            [
                "Not encrypted",
                "Anyone can read, even without an account",
                "Bridged to Discord",
                "The homeserver keeps messages for 90 days."
            ]
        );
        assert_eq!(
            main_risk(&facts).as_deref(),
            Some("Not encrypted · Anyone can read, even without an account")
        );
    }

    #[test]
    fn ban_list_first_as_stop() {
        let facts = SheetFacts {
            flagged: Some(("Community Bans".to_owned(), Some("spam".to_owned()))),
            ..SheetFacts::default()
        };
        let first = &lines(&facts)[0];
        assert_eq!(first.tone, Tone::Stop);
        assert!(first.title.contains("Community Bans"));
        assert!(first.detail.as_deref().is_some_and(|d| d.contains("spam")));
    }

    #[test]
    fn missing_fact_gives_no_line() {
        assert!(lines(&SheetFacts::default()).is_empty());
    }

    #[test]
    fn shared_line_counts_rooms() {
        assert_eq!(shared_line(0), "No rooms with you");
        assert_eq!(shared_line(1), "In 1 room with you");
        assert_eq!(shared_line(3), "In 3 rooms with you");
    }
}
