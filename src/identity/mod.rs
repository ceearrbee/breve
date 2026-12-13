//! One person with several accounts. It collapses a room's accounts into identities. This file
//! and `store` hold no GTK types or client.

use std::collections::{HashMap, HashSet};

use matrix_sdk::deserialized_responses::DisplayName;

pub(crate) mod editor;
pub(crate) mod index;
pub(crate) mod picker;
pub(crate) mod store;

#[derive(Clone, Debug, Default)]
pub(crate) struct Account {
    pub user_id: String,
    pub display_name: Option<String>,
    pub power_level: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Identity {
    /// The anchor's bare user ID. Surfaces hash it for a color. A one-account user keeps theirs.
    pub key: String,
    /// The anchor's homeserver name. The caller applies the nickname and name-or-ID rule.
    pub display_name: Option<String>,
    /// Sorted and never empty.
    pub accounts: Vec<String>,
    /// Highest level among hand-linked parts, then the lowest among parts joined by name. A name
    /// proves nothing.
    pub power_level: i64,
}

/// Collapses `accounts` into identities. Manual links always hold and are transitive.
/// `auto_by_name` joins equal trimmed display names, and `keep_apart` accounts join nobody. Names
/// the SDK finds ambiguous are refused, and normalized forms never match.
pub(crate) fn group_accounts(
    accounts: &[Account],
    manual: &[Vec<String>],
    keep_apart: &[String],
    auto_by_name: bool,
) -> Vec<Identity> {
    let apart = |user_id: &str| keep_apart.iter().any(|kept| kept == user_id);
    let mut union = Union::new(accounts.len());
    let anchors = link_manual(accounts, manual, &apart, &mut union);
    let linked: Vec<usize> = (0..accounts.len()).map(|at| union.root(at)).collect();
    if auto_by_name {
        link_by_name(accounts, &apart, &mut union);
    }
    let mut identities: Vec<Identity> = groups_of(accounts.len(), &mut union)
        .into_values()
        .map(|members| identity_of(accounts, &members, &anchors, &linked))
        .collect();
    identities.sort_by(|a, b| a.key.cmp(&b.key));
    identities
}

// The account named first anchors, and the user keeps the name they were opened under.
fn link_manual(
    accounts: &[Account],
    manual: &[Vec<String>],
    apart: &impl Fn(&str) -> bool,
    union: &mut Union,
) -> HashSet<usize> {
    let at_of: HashMap<&str, usize> = accounts
        .iter()
        .enumerate()
        .map(|(at, account)| (account.user_id.as_str(), at))
        .collect();
    let mut anchors: HashSet<usize> = HashSet::new();
    for link in manual {
        let mut linked = link
            .iter()
            .filter(|user_id| !apart(user_id))
            .filter_map(|user_id| at_of.get(user_id.as_str()).copied());
        let Some(first) = linked.next() else {
            continue;
        };
        anchors.insert(first);
        for other in linked {
            union.join(first, other);
        }
    }
    anchors
}

// Joins accounts that share a trimmed display name the SDK finds unambiguous.
fn link_by_name(accounts: &[Account], apart: &impl Fn(&str) -> bool, union: &mut Union) {
    let mut by_name: HashMap<&str, usize> = HashMap::new();
    for (at, account) in accounts.iter().enumerate() {
        if apart(&account.user_id) {
            continue;
        }
        let name = account.display_name.as_deref().unwrap_or_default().trim();
        if name.is_empty() || DisplayName::new(name).is_inherently_ambiguous() {
            continue;
        }
        match by_name.get(name) {
            Some(&other) => union.join(other, at),
            None => {
                by_name.insert(name, at);
            }
        }
    }
}

fn groups_of(len: usize, union: &mut Union) -> HashMap<usize, Vec<usize>> {
    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for at in 0..len {
        groups.entry(union.root(at)).or_default().push(at);
    }
    groups
}

// The anchor is the account linked first, else the lowest user ID, so name and color stay stable.
#[expect(clippy::expect_used, reason = "build invariant")]
fn identity_of(
    accounts: &[Account],
    members: &[usize],
    anchors: &HashSet<usize>,
    linked: &[usize],
) -> Identity {
    let lowest = |at: &usize| accounts[*at].user_id.as_str();
    let anchor = members
        .iter()
        .copied()
        .filter(|at| anchors.contains(at))
        .min_by_key(|at| lowest(at))
        .or_else(|| members.iter().copied().min_by_key(|at| lowest(at)))
        .expect("a group holds at least one account");
    let mut user_ids: Vec<String> = members
        .iter()
        .map(|&at| accounts[at].user_id.clone())
        .collect();
    user_ids.sort_unstable();
    Identity {
        key: accounts[anchor].user_id.clone(),
        display_name: accounts[anchor].display_name.clone(),
        accounts: user_ids,
        power_level: power_of(accounts, members, linked),
    }
}

fn power_of(accounts: &[Account], members: &[usize], linked: &[usize]) -> i64 {
    let mut parts: HashMap<usize, i64> = HashMap::new();
    for &at in members {
        let level = accounts[at].power_level;
        parts
            .entry(linked[at])
            .and_modify(|high| *high = (*high).max(level))
            .or_insert(level);
    }
    parts.into_values().min().unwrap_or_default()
}

#[cfg(test)]
pub(crate) fn distinguisher(accounts: &[String], user_id: &str) -> String {
    accounts
        .iter()
        .position(|id| id == user_id)
        .map(|at| account_marks(accounts).swap_remove(at))
        .unwrap_or_default()
}

// The shortest mark telling a user's accounts apart: the server name if localparts match, else
// the localpart. A shared mark becomes the whole user ID, and one account has none. A raid of
// same-named accounts is one huge identity, so this makes fixed passes on the GTK thread.
fn account_marks(accounts: &[String]) -> Vec<String> {
    if accounts.len() < 2 {
        return vec![String::new(); accounts.len()];
    }
    let first = localpart(&accounts[0]);
    let same = accounts.iter().all(|id| localpart(id) == first);
    let shorts: Vec<&str> = accounts
        .iter()
        .map(|id| if same { server_name(id) } else { localpart(id) })
        .collect();
    let mut count: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for short in &shorts {
        *count.entry(short).or_default() += 1;
    }
    accounts
        .iter()
        .zip(&shorts)
        .map(|(id, short)| {
            if count[short] > 1 {
                id.clone()
            } else {
                (*short).to_owned()
            }
        })
        .collect()
}

/// Marks for each account of `groups` (one account list per user). A mark shared by two users
/// becomes the whole user ID, so name plus mark then tells accounts apart. A lone account has none.
pub(crate) fn room_marks(groups: &[Vec<String>]) -> std::collections::HashMap<String, String> {
    let mut marks: std::collections::HashMap<String, String> = groups
        .iter()
        .flat_map(|accounts| {
            accounts
                .iter()
                .cloned()
                .zip(account_marks(accounts))
                .filter(|(_, mark)| !mark.is_empty())
        })
        .collect();
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for mark in marks.values() {
        *seen.entry(mark.clone()).or_default() += 1;
    }
    for (id, mark) in &mut marks {
        if seen.get(mark.as_str()).is_some_and(|count| *count > 1) {
            mark.clone_from(id);
        }
    }
    marks
}

/// The name over a message. The SDK appends the user ID to a name another member also holds.
/// With the mark beside the name the ID is redundant and dropped. The hover keeps the ID.
pub(crate) fn header_name<'a>(sender: &'a str, user_id: &str, mark_beside: bool) -> &'a str {
    if !mark_beside {
        return sender;
    }
    sender
        .strip_suffix(&format!(" ({user_id})"))
        .unwrap_or(sender)
}

/// Each account's name and mark, like "Alice (matrix.org) · Alice (evil.example)", so a group
/// still shows who each account claims to be. `accounts` is `(name, user ID)`. One has no line.
pub(crate) fn account_line(accounts: &[(String, String)]) -> String {
    if accounts.len() < 2 {
        return String::new();
    }
    let ids: Vec<String> = accounts.iter().map(|(_, id)| id.clone()).collect();
    accounts
        .iter()
        .zip(account_marks(&ids))
        .map(|((name, _), mark)| format!("{name} ({mark})"))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// A run holds for one user and one account. `above` is the previous message's (key, user ID).
pub(crate) fn continues_run(above: Option<(&str, &str)>, key: &str, user_id: &str) -> bool {
    above == Some((key, user_id))
}

/// One entry per identity, keeping order. `key_of` maps an ID to its identity. The first ID
/// stands.
pub(crate) fn group_by_identity(
    user_ids: &[String],
    key_of: impl Fn(&str) -> String,
) -> Vec<Vec<String>> {
    let mut people: Vec<Vec<String>> = Vec::new();
    let mut at_of: HashMap<String, usize> = HashMap::new();
    for user_id in user_ids {
        let key = key_of(user_id);
        if let Some(&at) = at_of.get(&key) {
            people[at].push(user_id.clone());
        } else {
            at_of.insert(key, people.len());
            people.push(vec![user_id.clone()]);
        }
    }
    people
}

pub(crate) use crate::domain::matrix_uri::localpart;

/// The server name of a user ID, port included. It is empty for a string without a colon.
pub(crate) fn server_name(mxid: &str) -> &str {
    mxid.split_once(':').map_or("", |(_, server)| server)
}

// Disjoint sets over account positions make a link transitive without a second pass.
struct Union {
    parent: Vec<usize>,
}

impl Union {
    fn new(len: usize) -> Self {
        Self {
            parent: (0..len).collect(),
        }
    }

    fn root(&mut self, mut at: usize) -> usize {
        while self.parent[at] != at {
            self.parent[at] = self.parent[self.parent[at]];
            at = self.parent[at];
        }
        at
    }

    // Joins two sets. The lower position wins, and the result doesn't depend on link order.
    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        if a != b {
            self.parent[a.max(b)] = a.min(b);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn grouped_person_names_each_account() {
        let accounts = [
            ("Alice".to_owned(), "@alice:matrix.org".to_owned()),
            ("Alice".to_owned(), "@alice:evil.example".to_owned()),
        ];
        assert_eq!(
            super::account_line(&accounts),
            "Alice (matrix.org) · Alice (evil.example)"
        );
        let renamed = [
            ("Bob".to_owned(), "@bob:example.org".to_owned()),
            ("Alice at work".to_owned(), "@alice:example.org".to_owned()),
        ];
        assert_eq!(
            super::account_line(&renamed),
            "Bob (bob) · Alice at work (alice)"
        );
        assert_eq!(super::account_line(&accounts[..1]), "");
        assert_eq!(super::account_line(&[]), "");
    }

    use super::*;

    fn acc(user_id: &str, display_name: Option<&str>, power_level: i64) -> Account {
        Account {
            user_id: user_id.to_owned(),
            display_name: display_name.map(ToOwned::to_owned),
            power_level,
        }
    }

    fn accounts_of(identities: &[Identity], user_id: &str) -> Vec<String> {
        identities
            .iter()
            .find(|identity| identity.accounts.iter().any(|id| id == user_id))
            .map(|identity| identity.accounts.clone())
            .unwrap_or_default()
    }

    fn auto(accounts: &[Account]) -> Vec<Identity> {
        group_accounts(accounts, &[], &[], true)
    }

    #[test]
    fn same_name_forms_one_person() {
        let identities = auto(&[
            acc("@alice:matrix.org", Some("Alice"), 0),
            acc("@alice:example.org", Some("Alice"), 0),
            acc("@bob:matrix.org", Some("Bob"), 0),
        ]);
        assert_eq!(identities.len(), 2);
        assert_eq!(
            accounts_of(&identities, "@alice:matrix.org"),
            ["@alice:example.org", "@alice:matrix.org"]
        );
        assert_eq!(
            accounts_of(&identities, "@bob:matrix.org"),
            ["@bob:matrix.org"]
        );
    }

    // A name isn't an identifier, so nothing beyond a trim is read into it.
    #[test]
    fn name_is_matched_after_trim() {
        let identities = auto(&[
            acc("@alice:example.org", Some(" Alice "), 0),
            acc("@bob:example.org", Some("Alice"), 0),
        ]);
        assert_eq!(identities.len(), 1);
    }

    #[test]
    fn blank_names_stay_separate() {
        let identities = auto(&[
            acc("@alice:example.org", None, 0),
            acc("@bob:example.org", None, 0),
            acc("@carol:example.org", Some("   "), 0),
            acc("@dave:example.org", Some(""), 0),
        ]);
        assert_eq!(identities.len(), 4);
    }

    // SDK normalization reads "Alice" and a Cyrillic "\u{0410}lice" as confusable. The rule
    // only uses it to refuse, so the two stay apart.
    #[test]
    fn confusable_name_not_same() {
        let identities = auto(&[
            acc("@alice:example.org", Some("Alice"), 0),
            acc("@bob:example.org", Some("\u{0410}lice"), 0),
        ]);
        assert_eq!(identities.len(), 2);
    }

    #[test]
    fn user_id_names_never_merge() {
        let identities = auto(&[
            acc("@alice:example.org", Some("@carol:example.org"), 0),
            acc("@bob:example.org", Some("@carol:example.org"), 0),
        ]);
        assert_eq!(identities.len(), 2);
    }

    #[test]
    fn hidden_character_blocks_grouping() {
        let identities = auto(&[
            acc("@alice:example.org", Some("Ali\u{200b}ce"), 0),
            acc("@bob:example.org", Some("Ali\u{200b}ce"), 0),
        ]);
        assert_eq!(identities.len(), 2);
    }

    #[test]
    fn rule_off_accounts_stand_alone() {
        let accounts = [
            acc("@alice:matrix.org", Some("Alice"), 0),
            acc("@alice:example.org", Some("Alice"), 0),
        ];
        let identities = group_accounts(&accounts, &[], &[], false);
        assert_eq!(identities.len(), 2);
    }

    #[test]
    fn single_account_keyed_by_id() {
        let identities = group_accounts(
            &[acc("@alice:matrix.org", Some("Alice"), 0)],
            &[],
            &[],
            true,
        );
        assert_eq!(identities[0].key, "@alice:matrix.org");
    }

    #[test]
    fn manual_link_groups_differing_names() {
        let accounts = [
            acc("@alice:matrix.org", Some("Alice"), 0),
            acc("@work:example.org", Some("A. Smith"), 0),
        ];
        let manual = [vec![
            "@alice:matrix.org".to_owned(),
            "@work:example.org".to_owned(),
        ]];
        let identities = group_accounts(&accounts, &manual, &[], false);
        assert_eq!(identities.len(), 1);
        assert_eq!(identities[0].accounts.len(), 2);
    }

    #[test]
    fn manual_link_is_transitive() {
        let accounts = [
            acc("@alice:example.org", Some("A"), 0),
            acc("@bob:example.org", Some("B"), 0),
            acc("@carol:example.org", Some("C"), 0),
        ];
        let manual = [
            vec![
                "@alice:example.org".to_owned(),
                "@bob:example.org".to_owned(),
            ],
            vec![
                "@bob:example.org".to_owned(),
                "@carol:example.org".to_owned(),
            ],
        ];
        let identities = group_accounts(&accounts, &manual, &[], false);
        assert_eq!(identities.len(), 1);
        assert_eq!(
            identities[0].accounts,
            [
                "@alice:example.org",
                "@bob:example.org",
                "@carol:example.org"
            ]
        );
    }

    #[test]
    fn first_linked_account_anchors() {
        let accounts = [
            acc("@alice:example.org", None, 0),
            acc("@bob:example.org", None, 0),
            acc("@carol:example.org", None, 0),
        ];
        let manual = [vec![
            "@gone:example.org".to_owned(),
            "@carol:example.org".to_owned(),
            "@alice:example.org".to_owned(),
        ]];
        let mut union = Union::new(3);
        let anchors = link_manual(&accounts, &manual, &|_: &str| false, &mut union);
        assert_eq!(anchors, HashSet::from([2]));
        assert_eq!(union.root(2), 0);
        assert_eq!(union.root(1), 1);
    }

    #[test]
    fn groups_bucket_by_root() {
        let mut union = Union::new(4);
        union.join(0, 2);
        union.join(1, 3);
        let groups = groups_of(4, &mut union);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[&0], vec![0, 2]);
        assert_eq!(groups[&1], vec![1, 3]);
    }

    #[test]
    fn manual_link_absent_account_ignored() {
        let accounts = [acc("@alice:example.org", Some("A"), 0)];
        let manual = [vec![
            "@alice:example.org".to_owned(),
            "@gone:example.org".to_owned(),
        ]];
        let identities = group_accounts(&accounts, &manual, &[], false);
        assert_eq!(identities.len(), 1);
        assert_eq!(identities[0].accounts, ["@alice:example.org"]);
    }

    #[test]
    fn keep_apart_beats_manual_link() {
        let accounts = [
            acc("@alice:example.org", Some("A"), 0),
            acc("@bob:example.org", Some("B"), 0),
        ];
        let manual = [vec![
            "@alice:example.org".to_owned(),
            "@bob:example.org".to_owned(),
        ]];
        let identities =
            group_accounts(&accounts, &manual, &["@bob:example.org".to_owned()], false);
        assert_eq!(identities.len(), 2);
    }

    #[test]
    fn keep_apart_beats_automatic_rule() {
        let accounts = [
            acc("@alice:example.org", Some("Alice"), 0),
            acc("@bob:example.org", Some("Alice"), 0),
            acc("@carol:example.org", Some("Alice"), 0),
        ];
        let identities = group_accounts(&accounts, &[], &["@bob:example.org".to_owned()], true);
        assert_eq!(identities.len(), 2);
        assert_eq!(
            accounts_of(&identities, "@alice:example.org"),
            ["@alice:example.org", "@carol:example.org"]
        );
        assert_eq!(
            accounts_of(&identities, "@bob:example.org"),
            ["@bob:example.org"]
        );
    }

    // An account copying an admin's name must not sort as an admin.
    #[test]
    fn name_group_takes_lowest_power() {
        let identities = auto(&[
            acc("@alice:example.org", Some("Alice"), 0),
            acc("@bob:example.org", Some("Alice"), 100),
        ]);
        assert_eq!(identities.len(), 1);
        assert_eq!(identities[0].power_level, 0);
    }

    #[test]
    fn manual_link_takes_highest_power() {
        let accounts = [
            acc("@alice:example.org", Some("Alice"), 0),
            acc("@bob:example.org", Some("Al"), 100),
        ];
        let link = vec![vec![
            "@alice:example.org".to_owned(),
            "@bob:example.org".to_owned(),
        ]];
        let identities = group_accounts(&accounts, &link, &[], true);
        assert_eq!(identities.len(), 1);
        assert_eq!(identities[0].power_level, 100);
    }

    #[test]
    fn mixed_group_takes_lowest_power() {
        let accounts = [
            acc("@alice:example.org", Some("Alice"), 50),
            acc("@bob:example.org", Some("Alice work"), 100),
            acc("@carol:example.org", Some("Alice"), 10),
        ];
        let link = vec![vec![
            "@alice:example.org".to_owned(),
            "@bob:example.org".to_owned(),
        ]];
        let grouped = group_accounts(&accounts, &link, &[], true);
        assert_eq!(grouped.len(), 1);
        assert_eq!(grouped[0].power_level, 10);
        let higher = [
            acc("@alice:example.org", Some("Alice"), 50),
            acc("@bob:example.org", Some("Alice work"), 100),
            acc("@carol:example.org", Some("Alice"), 100),
        ];
        assert_eq!(
            group_accounts(&higher, &link, &[], true)[0].power_level,
            100
        );
    }

    #[test]
    fn manual_link_anchor_first_named() {
        let accounts = [
            acc("@zoe:example.org", Some("Zoe at work"), 0),
            acc("@amy:example.org", Some("Amy"), 0),
        ];
        // The user opened Zoe's profile and linked Amy to it, so Zoe anchors
        // even though Amy sorts first.
        let manual = [vec![
            "@zoe:example.org".to_owned(),
            "@amy:example.org".to_owned(),
        ]];
        let identities = group_accounts(&accounts, &manual, &[], false);
        assert_eq!(identities[0].key, "@zoe:example.org");
        assert_eq!(identities[0].display_name.as_deref(), Some("Zoe at work"));
    }

    #[test]
    fn auto_group_key_lowest_id() {
        let first = auto(&[
            acc("@zoe:example.org", Some("Alice"), 0),
            acc("@amy:example.org", Some("Alice"), 0),
        ]);
        let second = auto(&[
            acc("@amy:example.org", Some("Alice"), 0),
            acc("@zoe:example.org", Some("Alice"), 0),
        ]);
        assert_eq!(first[0].key, "@amy:example.org");
        assert_eq!(first, second, "input order irrelevant");
    }

    #[test]
    fn collapsing_names_each_person_once() {
        let ids: Vec<String> = [
            "@alice:example.org",
            "@bob:example.org",
            "@carol:example.org",
            "@dave:example.org",
        ]
        .iter()
        .map(|id| (*id).to_owned())
        .collect();
        let people = group_by_identity(&ids, |id| match id {
            "@alice:example.org" | "@carol:example.org" => "@alice:example.org".to_owned(),
            other => other.to_owned(),
        });
        assert_eq!(
            people,
            [
                vec![
                    "@alice:example.org".to_owned(),
                    "@carol:example.org".to_owned()
                ],
                vec!["@bob:example.org".to_owned()],
                vec!["@dave:example.org".to_owned()],
            ]
        );
    }

    #[test]
    fn collapsing_nobody_gives_nobody() {
        assert!(group_by_identity(&[], std::borrow::ToOwned::to_owned).is_empty());
    }

    #[test]
    fn run_continues_single_account() {
        let person = "@alice:example.org";
        assert!(continues_run(
            Some((person, "@alice:example.org")),
            person,
            "@alice:example.org"
        ));
        assert!(!continues_run(
            Some((person, "@alice:example.org")),
            person,
            "@alice:matrix.org"
        ));
        assert!(!continues_run(
            Some((person, "@alice:example.org")),
            "@bob:example.org",
            "@bob:example.org"
        ));
        assert!(
            !continues_run(None, person, person),
            "first message leads run"
        );
    }

    #[test]
    fn single_account_has_no_mark() {
        assert_eq!(
            distinguisher(&["@alice:example.org".to_owned()], "@alice:example.org"),
            ""
        );
    }

    #[test]
    fn matching_localparts_mark_server() {
        let accounts = [
            "@alice:matrix.org".to_owned(),
            "@alice:example.org".to_owned(),
        ];
        assert_eq!(
            distinguisher(&accounts, "@alice:example.org"),
            "example.org"
        );
    }

    #[test]
    fn differing_localparts_mark_localpart() {
        let accounts = [
            "@alice:example.org".to_owned(),
            "@alice.work:example.org".to_owned(),
        ];
        assert_eq!(
            distinguisher(&accounts, "@alice.work:example.org"),
            "alice.work"
        );
    }

    #[test]
    fn repeated_mark_uses_user_id() {
        let accounts = [
            "@alice:a.org".to_owned(),
            "@alice:b.org".to_owned(),
            "@carol:c.org".to_owned(),
        ];
        assert_eq!(distinguisher(&accounts, "@alice:a.org"), "@alice:a.org");
        assert_eq!(distinguisher(&accounts, "@alice:b.org"), "@alice:b.org");
        assert_eq!(distinguisher(&accounts, "@carol:c.org"), "carol");
    }

    #[test]
    fn shared_mark_uses_user_id() {
        let groups = vec![
            vec!["@alice:c.org".to_owned(), "@bob:example.org".to_owned()],
            vec!["@alice:d.org".to_owned(), "@dave:y".to_owned()],
            vec!["@solo:z".to_owned()],
        ];
        let marks = room_marks(&groups);
        assert_eq!(marks["@alice:c.org"], "@alice:c.org");
        assert_eq!(marks["@alice:d.org"], "@alice:d.org");
        assert_eq!(marks["@bob:example.org"], "bob");
        assert_eq!(marks["@dave:y"], "dave");
        assert!(!marks.contains_key("@solo:z"), "lone account unmarked");
    }

    #[test]
    fn large_person_marks_linear() {
        let raid: Vec<String> = (0..4000)
            .map(|n| format!("@spam{n}:raid.example"))
            .collect();
        let started = std::time::Instant::now();
        let marks = room_marks(std::slice::from_ref(&raid));
        let line = account_line(
            &raid
                .iter()
                .map(|id| ("Spam".to_owned(), id.clone()))
                .collect::<Vec<_>>(),
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "took {:?}",
            started.elapsed()
        );
        assert_eq!(marks["@spam7:raid.example"], "spam7");
        assert!(line.contains("Spam (spam7)"));
    }

    #[test]
    fn user_id_splits_localpart_server() {
        assert_eq!(localpart("@alice:example.org"), "alice");
        assert_eq!(server_name("@alice:example.org"), "example.org");
        assert_eq!(server_name("@alice:example.org:8448"), "example.org:8448");
        // Nothing to split is answered by the whole string, never a panic.
        assert_eq!(localpart("alice"), "alice");
        assert_eq!(server_name("alice"), "");
    }

    #[test]
    fn mark_beside_name_replaces_id() {
        let id = "@valuemovedhere:matrix.org";
        let marked = "SyntaxError (@valuemovedhere:matrix.org)";
        assert_eq!(header_name(marked, id, true), "SyntaxError");
        assert_eq!(header_name(marked, id, false), marked);
        assert_eq!(header_name("SyntaxError", id, true), "SyntaxError");
        let other = "SyntaxError (@other:matrix.org)";
        assert_eq!(header_name(other, id, true), other);
        assert_eq!(header_name(id, id, true), id);
    }
}
