//! Stores the user's answers, manual links and kept-apart accounts, device-local in gsettings.
//! Each list edit is a function over the stored form. Only the read/write pair touches gsettings.

/// With the rule off and no link, nothing is loaded, indexed or rebuilt.
pub(crate) fn is_inert() -> bool {
    #[cfg(test)]
    if LIVE.with(std::cell::Cell::get) {
        return false;
    }
    !crate::settings::GROUP_ACCOUNTS_BY_NAME.get() && crate::settings::account_groups().is_empty()
}

#[cfg(test)]
thread_local! {
    // Lets tests turn grouping on where gsettings has no schema.
    static LIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(crate) fn go_live() {
    LIVE.with(|live| live.set(true));
}

pub(crate) fn manual_groups() -> Vec<Vec<String>> {
    parse_groups(&crate::settings::account_groups())
}

pub(crate) fn kept_apart() -> Vec<String> {
    crate::settings::accounts_kept_apart()
}

/// Every account linked to `user_id`, anchor first. An unlinked account returns only itself.
pub(crate) fn linked_accounts(user_id: &str) -> Vec<String> {
    accounts_linked_to(&manual_groups(), user_id)
}

pub(crate) fn is_kept_apart(user_id: &str) -> bool {
    kept_apart().iter().any(|kept| kept == user_id)
}

/// The anchor keeps the lead, and the identity keeps the name the user opened it under.
pub(crate) fn link(anchor: &str, other: &str) {
    let groups = linked(manual_groups(), anchor, other);
    // The settings change clears the index (`application`).
    crate::settings::set_account_groups(&format_groups(&groups));
}

pub(crate) fn unlink(user_id: &str) {
    let groups = unlinked(manual_groups(), user_id);
    crate::settings::set_account_groups(&format_groups(&groups));
}

pub(crate) fn set_kept_apart(user_id: &str, apart: bool) {
    let kept = toggled_apart(kept_apart(), user_id, apart);
    crate::settings::set_accounts_kept_apart(&kept);
}

// One entry per identity, user IDs separated by a space. Short or unreadable entries are dropped.
fn parse_groups(stored: &[String]) -> Vec<Vec<String>> {
    stored
        .iter()
        .map(|entry| {
            let mut ids: Vec<String> = Vec::new();
            for id in entry.split_whitespace() {
                if id.starts_with('@') && !ids.iter().any(|held| held == id) {
                    ids.push(id.to_owned());
                }
            }
            ids
        })
        .filter(|ids| ids.len() > 1)
        .collect()
}

fn accounts_linked_to(groups: &[Vec<String>], user_id: &str) -> Vec<String> {
    groups
        .iter()
        .find(|ids| ids.iter().any(|id| id == user_id))
        .cloned()
        .unwrap_or_else(|| vec![user_id.to_owned()])
}

fn format_groups(groups: &[Vec<String>]) -> Vec<String> {
    groups
        .iter()
        .filter(|ids| ids.len() > 1)
        .map(|ids| ids.join(" "))
        .collect()
}

// `other` leaves its previous group. If both already name a group, the two merge under the anchor.
fn linked(mut groups: Vec<Vec<String>>, anchor: &str, other: &str) -> Vec<Vec<String>> {
    if anchor == other {
        return groups;
    }
    let held = groups
        .iter()
        .position(|ids| ids.iter().any(|id| id == other))
        .map(|at| groups.remove(at))
        .unwrap_or_default();
    let mut joining: Vec<String> = held.into_iter().filter(|id| id != anchor).collect();
    if !joining.iter().any(|id| id == other) {
        joining.insert(0, other.to_owned());
    }

    if let Some(person) = groups
        .iter_mut()
        .find(|ids| ids.iter().any(|id| id == anchor))
    {
        person.extend(joining);
    } else {
        let mut person = vec![anchor.to_owned()];
        person.extend(joining);
        groups.push(person);
    }
    groups
}

// Takes `user_id` out of every group and drops a group left with one account.
fn unlinked(groups: Vec<Vec<String>>, user_id: &str) -> Vec<Vec<String>> {
    groups
        .into_iter()
        .map(|ids| ids.into_iter().filter(|id| id != user_id).collect())
        .filter(|ids: &Vec<String>| ids.len() > 1)
        .collect()
}

fn toggled_apart(mut kept: Vec<String>, user_id: &str, apart: bool) -> Vec<String> {
    let at = kept.iter().position(|held| held == user_id);
    match (apart, at) {
        (true, None) => kept.push(user_id.to_owned()),
        (false, Some(at)) => {
            kept.remove(at);
        }
        _ => {}
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored(entries: &[&str]) -> Vec<String> {
        entries.iter().map(|entry| (*entry).to_owned()).collect()
    }

    fn ids(entry: &str) -> Vec<String> {
        entry.split(' ').map(ToOwned::to_owned).collect()
    }

    #[test]
    fn stored_entry_reads_as_person() {
        let groups = parse_groups(&stored(&["@alice:example.org @bob:example.org"]));
        assert_eq!(groups, [ids("@alice:example.org @bob:example.org")]);
        assert_eq!(
            format_groups(&groups),
            stored(&["@alice:example.org @bob:example.org"])
        );
    }

    // A key edited by hand or written by a later build must not stop the application.
    #[test]
    fn entry_under_two_ids_dropped() {
        let groups = parse_groups(&stored(&[
            "",
            "   ",
            "@alone:example.org",
            "not-a-user-id @bob:example.org",
        ]));
        assert!(groups.is_empty());
    }

    #[test]
    fn repeated_id_is_kept_once() {
        let groups = parse_groups(&stored(&[
            "@alice:example.org @bob:example.org @alice:example.org",
        ]));
        assert_eq!(groups, [ids("@alice:example.org @bob:example.org")]);
    }

    #[test]
    fn linked_accounts_read_anchor_first() {
        let groups = vec![ids("@zoe:example.org @amy:example.org")];
        assert_eq!(
            accounts_linked_to(&groups, "@amy:example.org"),
            ids("@zoe:example.org @amy:example.org"),
            "anchor stays first"
        );
        assert_eq!(
            accounts_linked_to(&groups, "@erin:example.org"),
            ids("@erin:example.org")
        );
    }

    #[test]
    fn link_joins_two_accounts() {
        let groups = linked(Vec::new(), "@alice:example.org", "@bob:example.org");
        assert_eq!(groups, [ids("@alice:example.org @bob:example.org")]);
    }

    #[test]
    fn link_adds_account_to_person() {
        let groups = linked(
            vec![ids("@alice:example.org @bob:example.org")],
            "@alice:example.org",
            "@carol:example.org",
        );
        assert_eq!(
            groups,
            [ids(
                "@alice:example.org @bob:example.org @carol:example.org"
            )]
        );
    }

    #[test]
    fn linking_two_people_merges_them() {
        let groups = linked(
            vec![
                ids("@alice:example.org @bob:example.org"),
                ids("@carol:example.org @dave:example.org"),
            ],
            "@alice:example.org",
            "@carol:example.org",
        );
        assert_eq!(
            groups,
            [ids(
                "@alice:example.org @bob:example.org @carol:example.org @dave:example.org"
            )]
        );
    }

    #[test]
    fn linking_account_takes_whole_person() {
        let groups = linked(
            vec![ids("@carol:example.org @dave:example.org")],
            "@alice:example.org",
            "@dave:example.org",
        );
        assert_eq!(
            groups,
            [ids(
                "@alice:example.org @carol:example.org @dave:example.org"
            )]
        );
    }

    #[test]
    fn linking_account_to_itself_is_noop() {
        let groups = linked(
            vec![ids("@alice:example.org @bob:example.org")],
            "@alice:example.org",
            "@alice:example.org",
        );
        assert_eq!(groups, [ids("@alice:example.org @bob:example.org")]);
    }

    #[test]
    fn unlinking_second_account_ends_person() {
        let groups = unlinked(
            vec![ids("@alice:example.org @bob:example.org")],
            "@bob:example.org",
        );
        assert!(groups.is_empty());
    }

    #[test]
    fn partial_unlink_leaves_rest_linked() {
        let groups = unlinked(
            vec![ids(
                "@alice:example.org @bob:example.org @carol:example.org",
            )],
            "@bob:example.org",
        );
        assert_eq!(groups, [ids("@alice:example.org @carol:example.org")]);
    }

    #[test]
    fn apart_toggle_writes_once() {
        let kept = toggled_apart(Vec::new(), "@alice:example.org", true);
        assert_eq!(kept, ["@alice:example.org"]);
        let kept = toggled_apart(kept, "@alice:example.org", true);
        assert_eq!(kept, ["@alice:example.org"], "no double entry");
        let kept = toggled_apart(kept, "@alice:example.org", false);
        assert!(kept.is_empty());
    }

    #[test]
    fn lifting_unlisted_account_is_noop() {
        let kept = toggled_apart(stored(&["@alice:example.org"]), "@bob:example.org", false);
        assert_eq!(kept, ["@alice:example.org"]);
    }
}
