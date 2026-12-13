//! Rules for the Possible Spam warning on an invite. `matrix::invite_risk` gathers the facts
//! and the UI shows the text.

use matrix_sdk::deserialized_responses::DisplayName;
use wildmatch::WildMatch;

// Maximum number of rooms or lists the details name. A count covers the rest.
const NAMED_MAX: usize = 5;

// Minimum folded name length for a name comparison. A shorter name, such as a common first name,
// matches too many users.
const FOLD_MIN: usize = 6;

const STAFF_WORDS: [&str; 7] = [
    "admin",
    "support",
    "moderator",
    "security",
    "official",
    "helpdesk",
    "staff",
];

const SCAM_WORDS: [&str; 9] = [
    "crypto", "bitcoin", "airdrop", "invest", "forex", "giveaway", "nft", "casino", "trading",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ban {
    pub room_id: String,
    pub room: String,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RuleMatch {
    Exact,
    /// A glob in the rule, such as `@*:spam.example`, matches the user ID.
    Glob,
    Server,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ListHit {
    pub list: String,
    pub entity: String,
    pub kind: RuleMatch,
    pub reason: Option<String>,
}

/// A name check that matched. It isn't proof.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Look {
    /// The name equals the name of a banned account after folding.
    LikeBanned(String),
    Staff,
    Scam,
    /// The account has no name, no avatar, no shared room, and a random-looking user name.
    Throwaway,
}

/// What is known about the inviter of one invite.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Risk {
    pub bans: Vec<Ban>,
    pub hits: Vec<ListHit>,
    pub looks: Vec<Look>,
}

impl Risk {
    /// A ban or a rule moves the invite to Possible Spam. A name check alone doesn't.
    pub(crate) fn folds(&self) -> bool {
        !self.bans.is_empty() || !self.hits.is_empty()
    }

    /// `None` when nothing is known.
    pub(crate) fn line(&self) -> Option<String> {
        let rooms = count(self.bans.len());
        let banned = gettextrs::ngettext(
            "Banned in {n} of your rooms",
            "Banned in {n} of your rooms",
            rooms,
        )
        .replace("{n}", &rooms.to_string());
        match (self.bans.is_empty(), self.hits.is_empty()) {
            (false, false) => Some(
                gettextrs::gettext("{banned}, and listed on one of your ban lists")
                    .replace("{banned}", &banned),
            ),
            (false, true) => Some(banned),
            (true, false) => Some(gettextrs::gettext("Listed on one of your ban lists")),
            (true, true) => {
                (!self.looks.is_empty()).then(|| gettextrs::gettext("This might be a spam account"))
            }
        }
    }

    pub(crate) fn details(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for ban in self.bans.iter().take(NAMED_MAX) {
            lines.push(match &ban.reason {
                Some(reason) => gettextrs::gettext("Banned in {room}: {reason}")
                    .replace("{room}", &ban.room)
                    .replace("{reason}", reason),
                None => gettextrs::gettext("Banned in {room} (no reason given)")
                    .replace("{room}", &ban.room),
            });
        }
        more(&mut lines, self.bans.len());
        for hit in self.hits.iter().take(NAMED_MAX) {
            let rule = match hit.kind {
                RuleMatch::Exact => gettextrs::gettext("{list} blocks this account"),
                RuleMatch::Glob => gettextrs::gettext("{list} blocks accounts matching {entity}"),
                RuleMatch::Server => gettextrs::gettext("{list} blocks the homeserver {entity}"),
            }
            .replace("{list}", &hit.list)
            .replace("{entity}", &hit.entity);
            lines.push(match &hit.reason {
                Some(reason) => format!("{rule}: {reason}"),
                None => rule,
            });
        }
        more(&mut lines, self.hits.len());
        for look in &self.looks {
            lines.push(match look {
                Look::LikeBanned(name) => {
                    gettextrs::gettext("Name closely matches banned user {name}")
                        .replace("{name}", name)
                }
                Look::Staff => gettextrs::gettext("Name resembles a homeserver staff account"),
                Look::Scam => gettextrs::gettext("Name contains a common spam term"),
                Look::Throwaway => {
                    gettextrs::gettext("No display name or picture, and no rooms in common")
                }
            });
        }
        lines
    }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn more(lines: &mut Vec<String>, total: usize) {
    if total > NAMED_MAX {
        let rest = count(total - NAMED_MAX);
        lines.push(
            gettextrs::ngettext("And {n} more", "And {n} more", rest)
                .replace("{n}", &rest.to_string()),
        );
    }
}

/// The spec reads `*` and `?` in a user rule as a glob. A user ID can contain capitals from before
/// Matrix 1.x. It's compared case-sensitively.
pub(crate) fn user_rule_match(entity: &str, user_id: &str) -> Option<RuleMatch> {
    if entity == user_id {
        return Some(RuleMatch::Exact);
    }
    (entity.contains(['*', '?']) && !too_broad(entity) && WildMatch::new(entity).matches(user_id))
        .then_some(RuleMatch::Glob)
}

/// A rule names a host (like a server ACL) or the server name with its port. Host names compare
/// case-insensitively.
pub(crate) fn server_rule_matches(entity: &str, server: &str) -> bool {
    if too_broad(entity) {
        return false;
    }
    let rule = WildMatch::new_case_insensitive(entity);
    rule.matches(server) || rule.matches(host(server))
}

// The host of `server`, without the port. An IPv6 address keeps its brackets.
fn host(server: &str) -> &str {
    match server.strip_prefix('[') {
        Some(rest) => rest.find(']').map_or(server, |end| &server[..end + 2]),
        None => server.split(':').next().unwrap_or(server),
    }
}

/// Whether `entity` consists only of globs and punctuation, such as `*` or `@*:*`. Such a rule
/// in any room could match everybody and is ignored.
pub(crate) fn too_broad(entity: &str) -> bool {
    entity
        .chars()
        .all(|c| matches!(c, '*' | '?' | '@' | ':' | '.'))
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Account {
    pub user_id: String,
    pub display_name: Option<String>,
}

impl Account {
    fn localpart(&self) -> &str {
        let id = self.user_id.strip_prefix('@').unwrap_or(&self.user_id);
        id.split(':').next().unwrap_or_default()
    }

    fn folds(&self) -> Vec<String> {
        [Some(self.localpart()), self.display_name.as_deref()]
            .into_iter()
            .flatten()
            .map(fold)
            .filter(|folded| folded.chars().count() >= FOLD_MIN)
            .collect()
    }
}

/// `name` with look-alike letters replaced by plain ones (as the SDK compares display names),
/// and with digits, spaces and punctuation removed. Digits go first. The SDK reads a `0` as an
/// `o`.
pub(crate) fn fold(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_numeric()).collect();
    let plain = DisplayName::new(&name);
    plain
        .as_normalized_str()
        .unwrap_or(&name)
        .chars()
        .filter(|c| c.is_alphabetic())
        .flat_map(char::to_lowercase)
        .collect()
}

// The words of `name`: each run of letters, lowercased. A non-ASCII letter goes through the
// SDK's fold. A Cyrillic look-alike becomes its Latin letter. An ASCII letter doesn't. The
// fold turns an `i` into an `l`.
fn words(name: &str) -> Vec<String> {
    let plain: String = name
        .chars()
        .flat_map(|c| {
            if c.is_ascii() {
                vec![c.to_ascii_lowercase()]
            } else {
                let one = c.to_string();
                let folded = DisplayName::new(&one);
                folded
                    .as_normalized_str()
                    .unwrap_or(&one)
                    .chars()
                    .flat_map(char::to_lowercase)
                    .collect()
            }
        })
        .collect();
    plain
        .split(|c: char| !c.is_alphabetic())
        .filter(|word| !word.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

// Whether a word of `name` is one of `table`, or its plural.
fn has_word(name: &str, table: &[&str]) -> bool {
    words(name).iter().any(|word| {
        table
            .iter()
            .any(|entry| word == entry || word.strip_suffix('s') == Some(entry))
    })
}

/// Whether a user name looks random: long, and with many digits, a long run of consonants,
/// or many switches between letters and digits.
pub(crate) fn looks_random(localpart: &str) -> bool {
    if localpart.chars().count() < 8 {
        return false;
    }
    let digits = localpart.chars().filter(char::is_ascii_digit).count();
    let mut run = 0usize;
    let mut longest = 0usize;
    let switches = localpart
        .chars()
        .zip(localpart.chars().skip(1))
        .filter(|(a, b)| a.is_ascii_digit() != b.is_ascii_digit())
        .count();
    for c in localpart.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphabetic() && !"aeiouy".contains(c) {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    digits >= 4 || longest >= 5 || switches >= 4
}

#[derive(Debug, Clone, Default)]
pub(crate) struct NameFacts {
    pub inviter: Account,
    pub has_avatar_url: bool,
    /// Rooms shared with the inviter; `None` when the homeserver can't say.
    pub shared_rooms: Option<usize>,
    pub banned: Vec<Account>,
}

pub(crate) fn looks(facts: &NameFacts) -> Vec<Look> {
    let mut found = Vec::new();
    let mine = facts.inviter.folds();
    let like = facts.banned.iter().find(|banned| {
        banned.user_id != facts.inviter.user_id
            && banned.folds().iter().any(|theirs| mine.contains(theirs))
    });
    if let Some(banned) = like {
        found.push(Look::LikeBanned(
            banned
                .display_name
                .clone()
                .unwrap_or_else(|| banned.user_id.clone()),
        ));
    }
    let names = [
        Some(facts.inviter.localpart()),
        facts.inviter.display_name.as_deref(),
    ];
    if names
        .iter()
        .flatten()
        .any(|name| has_word(name, &STAFF_WORDS))
    {
        found.push(Look::Staff);
    }
    if names
        .iter()
        .flatten()
        .any(|name| has_word(name, &SCAM_WORDS))
    {
        found.push(Look::Scam);
    }
    let no_name = facts
        .inviter
        .display_name
        .as_deref()
        .is_none_or(|name| name.trim().is_empty() || name == facts.inviter.localpart());
    if no_name
        && !facts.has_avatar_url
        && facts.shared_rooms == Some(0)
        && looks_random(facts.inviter.localpart())
    {
        found.push(Look::Throwaway);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(user_id: &str, name: Option<&str>) -> Account {
        Account {
            user_id: user_id.to_owned(),
            display_name: name.map(ToOwned::to_owned),
        }
    }

    fn ban(room: &str, reason: Option<&str>) -> Ban {
        Ban {
            room_id: format!("!{room}:example.org"),
            room: room.to_owned(),
            reason: reason.map(ToOwned::to_owned),
        }
    }

    fn hit(kind: RuleMatch) -> ListHit {
        ListHit {
            list: "Community bans".to_owned(),
            entity: "@*:spam.example".to_owned(),
            kind,
            reason: Some("spam".to_owned()),
        }
    }

    #[test]
    fn unknown_risk_no_line() {
        let risk = Risk::default();
        assert_eq!(risk.line(), None);
        assert!(!risk.folds());
        assert!(risk.details().is_empty());
    }

    #[test]
    fn line_counts_rooms_with_ban() {
        let one = Risk {
            bans: vec![ban("Book club", None)],
            ..Risk::default()
        };
        assert_eq!(one.line().as_deref(), Some("Banned in 1 of your rooms"));
        assert!(one.folds());
        let two = Risk {
            bans: vec![ban("Book club", Some("spam")), ban("Garden", None)],
            ..Risk::default()
        };
        assert_eq!(two.line().as_deref(), Some("Banned in 2 of your rooms"));
        assert_eq!(
            two.details(),
            [
                "Banned in Book club: spam",
                "Banned in Garden (no reason given)"
            ]
        );
    }

    #[test]
    fn list_rule_combines_with_ban() {
        let list = Risk {
            hits: vec![hit(RuleMatch::Exact)],
            ..Risk::default()
        };
        assert_eq!(
            list.line().as_deref(),
            Some("Listed on one of your ban lists")
        );
        assert!(list.folds());
        let both = Risk {
            bans: vec![ban("Book club", None)],
            hits: vec![hit(RuleMatch::Glob)],
            ..Risk::default()
        };
        assert_eq!(
            both.line().as_deref(),
            Some("Banned in 1 of your rooms, and listed on one of your ban lists")
        );
    }

    #[test]
    fn each_rule_kind_own_detail() {
        let risk = Risk {
            hits: vec![
                hit(RuleMatch::Exact),
                hit(RuleMatch::Glob),
                hit(RuleMatch::Server),
            ],
            ..Risk::default()
        };
        assert_eq!(
            risk.details(),
            [
                "Community bans blocks this account: spam",
                "Community bans blocks accounts matching @*:spam.example: spam",
                "Community bans blocks the homeserver @*:spam.example: spam",
            ]
        );
    }

    #[test]
    fn name_check_alone_soft_line() {
        let risk = Risk {
            looks: vec![Look::Scam],
            ..Risk::default()
        };
        assert_eq!(risk.line().as_deref(), Some("This might be a spam account"));
        assert!(!risk.folds());
    }

    #[test]
    fn bans_list_five_then_count() {
        let risk = Risk {
            bans: (0..8).map(|n| ban(&format!("Room {n}"), None)).collect(),
            ..Risk::default()
        };
        let details = risk.details();
        assert_eq!(details.len(), 6);
        assert_eq!(details[5], "And 3 more");
    }

    #[test]
    fn user_rule_matches_exact_glob() {
        assert_eq!(
            user_rule_match("@spam:example.org", "@spam:example.org"),
            Some(RuleMatch::Exact)
        );
        assert_eq!(
            user_rule_match("@Spam:example.org", "@spam:example.org"),
            None,
            "user ID has case"
        );
        assert_eq!(
            user_rule_match("@*:spam.example", "@anyone:spam.example"),
            Some(RuleMatch::Glob)
        );
        assert_eq!(
            user_rule_match("@bot??:example.org", "@bot42:example.org"),
            Some(RuleMatch::Glob)
        );
        assert_eq!(
            user_rule_match("@bot??:example.org", "@bot4:example.org"),
            None
        );
        assert_eq!(user_rule_match("@*:spam.example", "@a:good.example"), None);
        assert_eq!(
            user_rule_match("@other:example.org", "@spam:example.org"),
            None
        );
    }

    #[test]
    fn plain_rule_never_glob() {
        // A dot or a bracket is plain text in a rule.
        assert_eq!(
            user_rule_match("@a.b:example.org", "@axb:example.org"),
            None
        );
        assert_eq!(user_rule_match("@[ab]:example.org", "@a:example.org"), None);
    }

    #[test]
    fn server_rule_matches_homeserver() {
        assert!(server_rule_matches("spam.example", "spam.example"));
        assert!(server_rule_matches("*.spam.example", "a.spam.example"));
        assert!(server_rule_matches("SPAM.example", "spam.example"));
        assert!(!server_rule_matches("spam.example", "good.example"));
        assert!(!server_rule_matches("*.spam.example", "spam.example"));
    }

    #[test]
    fn server_rule_matches_host_port() {
        assert!(server_rule_matches("spam.example", "spam.example:8448"));
        assert!(server_rule_matches(
            "spam.example:8448",
            "spam.example:8448"
        ));
        assert!(!server_rule_matches("spam.example:8448", "spam.example"));
        assert!(server_rule_matches("[::1]", "[::1]:8448"));
        assert_eq!(host("[::1]:8448"), "[::1]");
        assert_eq!(host("spam.example"), "spam.example");
    }

    #[test]
    fn look_alike_letter_spells_word() {
        let cyrillic = NameFacts {
            inviter: account("@someone:example.org", Some("Аdmin team")),
            ..NameFacts::default()
        };
        assert_eq!(looks(&cyrillic), [Look::Staff]);
    }

    #[test]
    fn globs_alone_match_nobody() {
        assert_eq!(user_rule_match("@*:*", "@alice:good.example"), None);
        assert_eq!(user_rule_match("*", "@alice:good.example"), None);
        assert!(!server_rule_matches("*", "good.example"));
        assert!(!server_rule_matches("*.*", "good.example"));
        assert_eq!(
            user_rule_match("@*:spam.example", "@a:spam.example"),
            Some(RuleMatch::Glob)
        );
    }

    #[test]
    fn fold_drops_digits_punctuation_lookalikes() {
        assert_eq!(fold("Spammer_123"), "spammer");
        assert_eq!(fold("spammer2020"), fold("spammer123"), "0 is a digit");
        assert_eq!(fold("sp4mmer-99"), fold("spmmer"));
        assert_eq!(fold("ѕраммеr"), fold("spammer"), "Cyrillic look-alike");
    }

    #[test]
    fn name_like_banned_is_look() {
        let facts = NameFacts {
            inviter: account("@spammer456:other.example", None),
            banned: vec![account("@spammer123:example.org", Some("Spam King"))],
            ..NameFacts::default()
        };
        assert_eq!(looks(&facts), [Look::LikeBanned("Spam King".to_owned())]);
    }

    #[test]
    fn short_or_banned_never_match() {
        let same = NameFacts {
            inviter: account("@spammer:example.org", None),
            banned: vec![account("@spammer:example.org", None)],
            ..NameFacts::default()
        };
        assert!(looks(&same).is_empty());
        let short = NameFacts {
            inviter: account("@alex1990:example.org", Some("David")),
            banned: vec![account("@alex2:example.org", Some("David"))],
            ..NameFacts::default()
        };
        assert!(looks(&short).is_empty(), "a common short name");
    }

    #[test]
    fn staff_scam_word_is_look() {
        let staff = NameFacts {
            inviter: account("@bob:example.org", Some("Matrix Support Team")),
            ..NameFacts::default()
        };
        assert_eq!(looks(&staff), [Look::Staff]);
        let scam = NameFacts {
            inviter: account("@crypto_king:example.org", None),
            ..NameFacts::default()
        };
        assert_eq!(looks(&scam), [Look::Scam]);
        // A word that only contains the entry, or starts with it, is not a match.
        for name in [
            "Badminton club",
            "Staffan",
            "Cryptography club",
            "Investigations",
        ] {
            let plain = NameFacts {
                inviter: account("@someone:example.org", Some(name)),
                ..NameFacts::default()
            };
            assert!(looks(&plain).is_empty(), "{name}");
        }
    }

    // A word with an `i` still matches. The SDK's fold doesn't apply here.
    #[test]
    fn each_table_word_can_match() {
        for word in STAFF_WORDS.iter().chain(SCAM_WORDS.iter()) {
            let facts = NameFacts {
                inviter: account("@someone:example.org", Some(&format!("The {word} team"))),
                ..NameFacts::default()
            };
            assert!(!looks(&facts).is_empty(), "{word}");
        }
        let plural = NameFacts {
            inviter: account("@someone:example.org", Some("The Admins")),
            ..NameFacts::default()
        };
        assert_eq!(looks(&plural), [Look::Staff]);
    }

    #[test]
    fn throwaway_needs_every_trait() {
        let throwaway = |name: Option<&str>, picture: bool, shared: Option<usize>| NameFacts {
            inviter: account("@xk7qz9pw2m:example.org", name),
            has_avatar_url: picture,
            shared_rooms: shared,
            ..NameFacts::default()
        };
        assert_eq!(looks(&throwaway(None, false, Some(0))), [Look::Throwaway]);
        assert_eq!(
            looks(&throwaway(Some("xk7qz9pw2m"), false, Some(0))),
            [Look::Throwaway],
            "name equals user name"
        );
        assert!(looks(&throwaway(Some("Ana"), false, Some(0))).is_empty());
        assert!(looks(&throwaway(None, true, Some(0))).is_empty());
        assert!(looks(&throwaway(None, false, Some(1))).is_empty());
        assert!(looks(&throwaway(None, false, None)).is_empty());
    }

    #[test]
    fn digit_consonant_names_look_random() {
        assert!(looks_random("xk7qz9pw2m"));
        assert!(looks_random("user84719"));
        assert!(looks_random("bcdfghjkl"));
        assert!(!looks_random("alice"));
        assert!(!looks_random("bob1990"), "too short");
        assert!(!looks_random("annabelle"));
    }
}
