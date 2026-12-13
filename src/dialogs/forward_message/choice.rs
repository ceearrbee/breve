//! Forward Message logic with no widgets: rows, search, button label, results and result messages.

use std::cell::Cell;
use std::collections::HashMap;

use matrix_sdk::ruma::{OwnedTransactionId, TransactionId};

use crate::dialogs::choice_set::{ChoiceSet, Chosen};

/// Most rows the list shows. Typing a name narrows the list to find the rest.
pub(super) const ROWS: usize = 100;

// Result messages name up to this many conversations. A longer list shows a count instead.
const NAMED: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Target {
    pub room_id: String,
    pub name: String,
    /// Canonical alias, or the other user's user ID for a DM. Falls back to the room ID, which also
    /// separates two conversations that share a name and a handle.
    pub main_handle: String,
    pub shared_name: bool,
    /// What a search matches: `main_handle` (unless it is the room ID) and the alternate aliases.
    /// Stored as given, so changing the shown handle doesn't affect it.
    found_by: Vec<String>,
}

impl Target {
    #[cfg(test)]
    pub(crate) fn new(room_id: &str, name: &str) -> Self {
        Self::with_main_handle(room_id, name, room_id)
    }

    pub(crate) fn with_main_handle(room_id: &str, name: &str, main_handle: &str) -> Self {
        Self {
            room_id: room_id.to_owned(),
            name: name.to_owned(),
            main_handle: main_handle.to_owned(),
            shared_name: false,
            found_by: (main_handle != room_id)
                .then(|| main_handle.to_owned())
                .into_iter()
                .collect(),
        }
    }

    pub(crate) fn with_aliases(mut self, aliases: &[String]) -> Self {
        self.found_by.extend(aliases.iter().cloned());
        self
    }

    // `needle` must already be folded with [`crate::support::casefold::key`].
    fn matches(&self, needle: &str) -> bool {
        crate::support::casefold::contains(self.label(), needle)
            || crate::support::casefold::any_contains(
                self.found_by.iter().map(String::as_str),
                needle,
            )
    }

    /// Shown when another conversation has the same name. The name alone can't tell them apart.
    pub(crate) fn detail(&self) -> Option<&str> {
        (self.shared_name && self.main_handle != self.label()).then_some(self.main_handle.as_str())
    }

    /// The name, plus the handle in parentheses when another conversation has the same name.
    pub(crate) fn named(&self) -> String {
        match self.detail() {
            Some(address) => format!("{} ({address})", self.label()),
            None => self.label().to_owned(),
        }
    }

    /// The name, or the room ID when the conversation has no name.
    pub(crate) fn label(&self) -> &str {
        if self.name.trim().is_empty() {
            &self.room_id
        } else {
            &self.name
        }
    }
}

impl Chosen for Target {
    fn key(&self) -> &str {
        &self.room_id
    }
}

/// Marks each conversation that shares its name with another, ignoring case. If the handle matches
/// too, such as two DMs with one user, each handle becomes its room ID.
pub(super) fn mark_shared_names(targets: &mut [Target]) {
    let mut counts = HashMap::new();
    for target in targets.iter() {
        *counts
            .entry(crate::support::casefold::key(target.label()))
            .or_insert(0usize) += 1;
    }
    for target in targets.iter_mut() {
        target.shared_name = counts
            .get(&crate::support::casefold::key(target.label()))
            .is_some_and(|count| *count > 1);
    }
    separate_repeats(targets);
}

fn separate_repeats(targets: &mut [Target]) {
    let key = |target: &Target| {
        (
            crate::support::casefold::key(target.label()),
            target.main_handle.clone(),
        )
    };
    let mut counts: HashMap<(String, String), usize> = HashMap::new();
    for target in targets.iter().filter(|target| target.shared_name) {
        *counts.entry(key(target)).or_default() += 1;
    }
    for target in targets.iter_mut().filter(|target| target.shared_name) {
        if counts.get(&key(target)).is_some_and(|count| *count > 1) {
            target.main_handle = target.room_id.clone();
        }
    }
}

/// Returns at most `limit` conversations whose name or handle contains `query`, ignoring case, and
/// whether more match. A room ID that stands in for a missing handle never matches.
pub(super) fn shown<'a>(
    targets: &'a [Target],
    query: &str,
    limit: usize,
) -> (Vec<&'a Target>, bool) {
    let needle = crate::support::casefold::key(query);
    let mut matches = targets.iter().filter(|target| target.matches(&needle));
    let rows: Vec<&Target> = matches.by_ref().take(limit).collect();
    let more = matches.next().is_some();
    (rows, more)
}

/// `total` counts conversations, `shown` counts list rows, and `more` is true when more match than
/// the list shows.
pub(super) fn note(total: usize, shown: usize, more: bool) -> Option<String> {
    if total == 0 {
        Some(gettextrs::gettext("You have no conversations."))
    } else if shown == 0 {
        Some(gettextrs::gettext(
            "No conversation matches this name or address.",
        ))
    } else if more {
        Some(gettextrs::gettext(
            "Type more of the name to narrow the list",
        ))
    } else {
        None
    }
}

pub(super) fn forward_label(count: usize) -> String {
    if count == 0 {
        gettextrs::gettext("Forward")
    } else {
        gettextrs::gettext("Forward to {count}").replace("{count}", &count.to_string())
    }
}

pub(super) fn action_enabled(count: usize, sending: bool) -> bool {
    count > 0 && !sending
}

/// A start sets `sending` and a second click does nothing.
pub(super) fn may_start(count: usize, sending: &Cell<bool>) -> bool {
    count > 0 && !sending.replace(true)
}

pub(super) fn forward_description(count: usize) -> String {
    let count_words = u32::try_from(count).unwrap_or(u32::MAX);
    gettextrs::ngettext(
        "Forward to {count} conversation",
        "Forward to {count} conversations",
        count_words,
    )
    .replace("{count}", &count.to_string())
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Sent {
    pub done: Vec<Target>,
    pub failed: Vec<Target>,
}

/// `worked` has one flag per target, in order. A target without a flag didn't get the message.
pub(super) fn split(targets: &[Target], worked: &[bool]) -> Sent {
    let mut sent = Sent::default();
    for (at, target) in targets.iter().enumerate() {
        if worked.get(at).copied().unwrap_or(false) {
            sent.done.push(target.clone());
        } else {
            sent.failed.push(target.clone());
        }
    }
    sent
}

/// Transaction ID per conversation that hasn't received the message yet. Pressing Forward again
/// after a lost response reuses the ID and the homeserver stores one message. A conversation that
/// received it loses its ID. Each dialog has one set.
#[derive(Debug, Default)]
pub(super) struct SendIds(HashMap<String, OwnedTransactionId>);

impl SendIds {
    pub(super) fn of(&mut self, targets: &[Target]) -> Vec<(String, OwnedTransactionId)> {
        targets
            .iter()
            .map(|target| {
                let id = self
                    .0
                    .entry(target.room_id.clone())
                    .or_insert_with(TransactionId::new);
                (target.room_id.clone(), id.clone())
            })
            .collect()
    }

    pub(super) fn settle(&mut self, sent: &Sent) {
        for target in &sent.done {
            self.0.remove(&target.room_id);
        }
    }
}

pub(super) fn keep_failed(selection: &mut ChoiceSet<Target>, sent: &Sent) {
    let failed: Vec<String> = sent.failed.iter().map(|t| t.room_id.clone()).collect();
    selection.keep_only(&failed);
}

/// Names the conversations that got the message, or counts them when there are many, then names
/// each conversation that failed.
pub(super) fn result_statement(done: &[String], failed: &[String]) -> String {
    let mut parts = Vec::new();
    if done.len() > NAMED {
        let count_words = u32::try_from(done.len()).unwrap_or(u32::MAX);
        parts.push(
            gettextrs::ngettext(
                "You forwarded the message to {count} conversation.",
                "You forwarded the message to {count} conversations.",
                count_words,
            )
            .replace("{count}", &done.len().to_string()),
        );
    } else if !done.is_empty() {
        parts.push(
            gettextrs::gettext("You forwarded the message to {names}.")
                .replace("{names}", &done.join(", ")),
        );
    }
    if failed.len() > NAMED {
        // Failed conversations stay selected and a count is enough.
        let count_words = u32::try_from(failed.len()).unwrap_or(u32::MAX);
        parts.push(
            gettextrs::ngettext(
                "Couldn't forward the message to {count} conversation.",
                "Couldn't forward the message to {count} conversations.",
                count_words,
            )
            .replace("{count}", &failed.len().to_string()),
        );
    } else if !failed.is_empty() {
        parts.push(
            gettextrs::gettext("Couldn't forward the message to {names}.")
                .replace("{names}", &failed.join(", ")),
        );
    }
    parts.join(" ")
}

/// Names each conversation with [`Target::named`] to keep two failures that share a name distinct.
pub(super) fn statement_of(sent: &Sent) -> String {
    let named = |list: &[Target]| -> Vec<String> { list.iter().map(Target::named).collect() };
    result_statement(&named(&sent.done), &named(&sent.failed))
}

/// Which targets got the forward. `None` when the message couldn't be read and nothing went.
/// A stopped task may have sent some and each counts as failed. The kept send ids make the
/// retry safe.
pub(super) fn forward_outcome<E>(
    worked: Result<Result<Vec<bool>, E>, crate::support::runtime::Panicked>,
    targets: usize,
) -> Option<Vec<bool>> {
    match worked {
        Ok(read) => read.ok(),
        Err(_) => Some(vec![false; targets]),
    }
}

/// When the dialog is closed, there is no dialog to retry from.
pub(super) fn unreadable_statement(closed: bool) -> String {
    if closed {
        gettextrs::gettext("Couldn't read the message to forward. Nothing was sent.")
    } else {
        gettextrs::gettext("Couldn't read the message to forward. Try again.")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum LastContent {
    Nothing,
    /// The crop that was sent, or `None` for the message's own media.
    Content(Option<std::path::PathBuf>),
}

pub(super) fn content_changed(before: &LastContent, now: Option<&std::path::PathBuf>) -> bool {
    match before {
        LastContent::Nothing => false,
        LastContent::Content(sent) => sent.as_ref() != now,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopped_forward_counts_failed() {
        let stopped: Result<Result<Vec<bool>, ()>, _> = Err(crate::support::runtime::Panicked);
        assert_eq!(forward_outcome(stopped, 2), Some(vec![false, false]));
        assert_eq!(forward_outcome::<()>(Ok(Err(())), 2), None);
        assert_eq!(
            forward_outcome::<()>(Ok(Ok(vec![true])), 1),
            Some(vec![true])
        );
    }

    fn target(n: u32) -> Target {
        Target::new(&format!("!r{n}:example.org"), &format!("Room {n}"))
    }

    fn names(targets: &[Target]) -> Vec<String> {
        targets.iter().map(|t| t.label().to_owned()).collect()
    }

    #[test]
    fn blank_name_falls_back_to_id() {
        assert_eq!(
            Target::new("!a:example.org", "  ").label(),
            "!a:example.org"
        );
        assert_eq!(target(1).label(), "Room 1");
    }

    #[test]
    fn shared_name_shows_address() {
        let mut all = vec![
            Target::with_main_handle("!a:example.org", "Team", "#team:example.org"),
            Target::with_main_handle("!b:example.org", "team", "!b:example.org"),
            Target::with_main_handle("!c:example.org", "Other", "#other:example.org"),
        ];
        mark_shared_names(&mut all);
        assert_eq!(all[0].detail(), Some("#team:example.org"));
        assert_eq!(
            all[1].detail(),
            Some("!b:example.org"),
            "the case is ignored"
        );
        assert_eq!(all[2].detail(), None);
    }

    #[test]
    fn same_user_dms_show_ids() {
        let mut all = vec![
            Target::with_main_handle("!a:example.org", "Bob", "@bob:example.org"),
            Target::with_main_handle("!b:example.org", "bob", "@bob:example.org"),
            Target::with_main_handle("!c:example.org", "Bob", "#bob:example.org"),
            Target::with_main_handle("!d:example.org", "Other", "@other:example.org"),
        ];
        mark_shared_names(&mut all);
        assert_eq!(all[0].detail(), Some("!a:example.org"));
        assert_eq!(all[1].detail(), Some("!b:example.org"));
        assert_eq!(all[2].detail(), Some("#bob:example.org"), "its own address");
        assert_eq!(all[3].detail(), None);
        let sent = split(&all, &[false, false, false, true]);
        assert_eq!(
            statement_of(&sent),
            "You forwarded the message to Other. \
             Couldn't forward the message to Bob (!a:example.org), bob (!b:example.org), Bob (#bob:example.org)."
        );
    }

    #[test]
    fn address_with_two_names_kept() {
        let mut all = vec![
            Target::with_main_handle("!a:example.org", "Bob", "@bob:example.org"),
            Target::with_main_handle("!b:example.org", "Carol", "@bob:example.org"),
        ];
        mark_shared_names(&mut all);
        assert_eq!(all[0].main_handle, "@bob:example.org");
        assert_eq!(all[1].main_handle, "@bob:example.org");
        assert_eq!(all[0].detail(), None, "own name");
    }

    #[test]
    fn equal_address_not_repeated() {
        let mut all = vec![
            Target::new("!a:example.org", ""),
            Target::new("!a:example.org", ""),
        ];
        mark_shared_names(&mut all);
        assert!(all[0].shared_name);
        assert_eq!(all[0].detail(), None);
        let mut one = vec![Target::new("!a:example.org", "Solo")];
        mark_shared_names(&mut one);
        assert!(!one[0].shared_name);
        mark_shared_names(&mut []);
    }

    #[test]
    fn same_room_added_once() {
        let mut chosen = ChoiceSet::default();
        assert!(chosen.add(target(1)));
        assert!(
            !chosen.add(Target::new("!r1:example.org", "Renamed")),
            "room ID key"
        );
        assert!(chosen.add(target(2)));
        assert!(chosen.remove("!r1:example.org"));
        assert_eq!(chosen.items(), [target(2)]);
    }

    #[test]
    fn failed_forward_leaves_only_failed() {
        let all: Vec<Target> = (1..=3).map(target).collect();
        let mut chosen = ChoiceSet::default();
        for one in &all {
            chosen.add(one.clone());
        }
        let sent = split(&all, &[true, false, true]);
        keep_failed(&mut chosen, &sent);
        assert_eq!(chosen.items(), [target(2)]);
    }

    #[test]
    fn forward_to_all_clears_selection() {
        let all: Vec<Target> = (1..=2).map(target).collect();
        let sent = split(&all, &[true, true]);
        assert!(sent.failed.is_empty());
        let mut chosen = ChoiceSet::default();
        for one in &all {
            chosen.add(one.clone());
        }
        keep_failed(&mut chosen, &sent);
        assert!(chosen.items().is_empty());
    }

    #[test]
    fn split_treats_missing_flag_as_failed() {
        let all: Vec<Target> = (1..=3).map(target).collect();
        let sent = split(&all, &[true]);
        assert_eq!(sent.done, [target(1)]);
        assert_eq!(sent.failed, [target(2), target(3)]);
        assert_eq!(split(&[], &[]), Sent::default());
        let none = split(&all, &[]);
        assert!(none.done.is_empty(), "no flag, no success");
        assert_eq!(none.failed.len(), 3);
    }

    #[test]
    fn label_counts_selection() {
        assert_eq!(forward_label(0), "Forward");
        assert_eq!(forward_label(1), "Forward to 1");
        assert_eq!(forward_label(7), "Forward to 7");
        assert_eq!(forward_description(1), "Forward to 1 conversation");
        assert_eq!(forward_description(3), "Forward to 3 conversations");
    }

    #[test]
    fn button_needs_idle_selection() {
        assert!(!action_enabled(0, false), "nothing selected");
        assert!(action_enabled(1, false));
        assert!(action_enabled(5, false));
        assert!(!action_enabled(2, true), "a send is running");
        assert!(!action_enabled(0, true));
    }

    #[test]
    fn running_send_blocks_second_one() {
        let sending = Cell::new(false);
        assert!(!may_start(0, &sending));
        assert!(!sending.get(), "no send runs");
        assert!(may_start(2, &sending));
        assert!(sending.get());
        assert!(!may_start(2, &sending), "a second click");
        sending.set(false);
        assert!(may_start(1, &sending), "send end frees button");
    }

    #[test]
    fn keep_failed_drops_delivered_conversations() {
        let mut chosen = ChoiceSet::default();
        for one in (1..=3).map(target) {
            chosen.add(one);
        }
        let sent = Sent {
            done: vec![target(1)],
            failed: vec![target(3)],
        };
        keep_failed(&mut chosen, &sent);
        assert_eq!(chosen.items(), [target(3)]);
    }

    #[test]
    fn statement_names_who_got_message() {
        assert_eq!(
            result_statement(&["Alice".to_owned(), "Bob".to_owned()], &[]),
            "You forwarded the message to Alice, Bob."
        );
    }

    #[test]
    fn statement_counts_many() {
        let many = names(&(1..=4).map(target).collect::<Vec<_>>());
        assert_eq!(
            result_statement(&many, &[]),
            "You forwarded the message to 4 conversations."
        );
        let three = names(&(1..=3).map(target).collect::<Vec<_>>());
        assert_eq!(
            result_statement(&three, &[]),
            "You forwarded the message to Room 1, Room 2, Room 3."
        );
    }

    #[test]
    fn statement_names_each_failure() {
        let partial = result_statement(
            &["Alice".to_owned()],
            &["Carol".to_owned(), "Dave".to_owned()],
        );
        assert_eq!(
            partial,
            "You forwarded the message to Alice. Couldn't forward the message to Carol, Dave."
        );
        let none = result_statement(&[], &["Carol".to_owned()]);
        assert_eq!(none, "Couldn't forward the message to Carol.");
        assert!(!none.contains("You forwarded"), "{none}");
        assert_eq!(result_statement(&[], &[]), "");
        let many: Vec<String> = (0..100).map(|n| format!("Room {n}")).collect();
        assert_eq!(
            result_statement(&[], &many),
            "Couldn't forward the message to 100 conversations."
        );
    }

    #[test]
    fn unreadable_statement_names_none() {
        let text = unreadable_statement(false);
        assert_eq!(text, "Couldn't read the message to forward. Try again.");
        assert!(!text.contains("Couldn't forward"), "{text}");
    }

    #[test]
    fn unreadable_after_close_no_retry() {
        let text = unreadable_statement(true);
        assert_eq!(
            text,
            "Couldn't read the message to forward. Nothing was sent."
        );
        assert!(!text.contains("Try again"), "{text}");
    }

    #[test]
    fn statement_separates_same_names() {
        let mut all = vec![
            Target::with_main_handle("!a:example.org", "Team", "#team:example.org"),
            Target::with_main_handle("!b:example.org", "Team", "@carol:example.org"),
            Target::with_main_handle("!c:example.org", "Other", "#other:example.org"),
        ];
        mark_shared_names(&mut all);
        let sent = split(&all, &[true, false, false]);
        assert_eq!(
            statement_of(&sent),
            "You forwarded the message to Team (#team:example.org). \
             Couldn't forward the message to Team (@carol:example.org), Other."
        );
    }

    #[test]
    fn statement_uses_own_name() {
        let all: Vec<Target> = (1..=2).map(target).collect();
        assert_eq!(
            statement_of(&split(&all, &[false, true])),
            "You forwarded the message to Room 2. Couldn't forward the message to Room 1."
        );
        assert_eq!(statement_of(&Sent::default()), "");
    }

    #[test]
    fn shared_room_id_named_once() {
        let mut all = vec![
            Target::new("!a:example.org", ""),
            Target::new("!a:example.org", ""),
        ];
        mark_shared_names(&mut all);
        assert_eq!(all[0].named(), "!a:example.org");
    }

    #[test]
    fn failed_target_retains_transaction_id() {
        let all: Vec<Target> = (1..=3).map(target).collect();
        let mut ids = SendIds::default();
        let first = ids.of(&all);
        assert_eq!(first.len(), 3);
        assert_ne!(first[0].1, first[1].1, "one ID per target");
        ids.settle(&split(&all, &[true, false, false]));

        let second = ids.of(&[all[1].clone(), all[2].clone()]);
        assert_eq!(second[0], first[1], "failed target keeps ID");
        assert_eq!(second[1], first[2]);
        assert_eq!(ids.of(&all[1..2])[0], first[1], "and keeps it again");
    }

    #[test]
    fn delivered_target_gets_new_id() {
        let all: Vec<Target> = (1..=2).map(target).collect();
        let mut ids = SendIds::default();
        let first = ids.of(&all);
        ids.settle(&split(&all, &[true, true]));
        let again = ids.of(&all);
        assert_ne!(again[0].1, first[0].1);
        assert_ne!(again[1].1, first[1].1);
    }

    #[test]
    fn new_dialog_gets_new_ids() {
        let all: Vec<Target> = (1..=2).map(target).collect();
        let old = SendIds::default().of(&all);
        let new = SendIds::default().of(&all);
        assert_ne!(old[0].1, new[0].1);
    }

    #[test]
    fn settle_without_success_reuses_ids() {
        let all: Vec<Target> = (1..=2).map(target).collect();
        let mut ids = SendIds::default();
        assert!(ids.of(&[]).is_empty());
        let first = ids.of(&all);
        ids.settle(&Sent::default());
        ids.settle(&split(&all, &[false, false]));
        assert_eq!(ids.of(&all), first);
    }

    #[test]
    fn failure_named_with_many_delivered() {
        let many = names(&(1..=5).map(target).collect::<Vec<_>>());
        let text = result_statement(&many, &["Carol".to_owned()]);
        assert_eq!(
            text,
            "You forwarded the message to 5 conversations. Couldn't forward the message to Carol."
        );
    }

    #[test]
    fn search_ignores_case_reports_more() {
        let all: Vec<Target> = (1..=5).map(target).collect();
        let (rows, more) = shown(&all, "ROOM", 3);
        assert_eq!(rows.len(), 3);
        assert!(more);
        let (rows, more) = shown(&all, "room", 5);
        assert_eq!(rows.len(), 5);
        assert!(!more, "no hidden matches");
        let (rows, more) = shown(&all, " room 4 ", 5);
        assert_eq!(rows, [&target(4)], "the query is trimmed");
        assert!(!more);
    }

    #[test]
    fn search_matches_address_and_aliases() {
        let all = vec![
            Target::with_main_handle("!a:example.org", "Team", "#crew:example.org"),
            Target::with_main_handle("!b:example.org", "Bob", "@bob:example.org"),
            Target::with_main_handle("!c:example.org", "Fun", "#fun:example.org")
                .with_aliases(&["#games:example.org".to_owned()]),
            Target::new("!d:example.org", "Plain"),
        ];
        let ids = |query: &str| -> Vec<String> {
            shown(&all, query, ROWS)
                .0
                .iter()
                .map(|target| target.room_id.clone())
                .collect()
        };
        assert_eq!(ids("#CREW"), ["!a:example.org"], "main address");
        assert_eq!(ids("@bob"), ["!b:example.org"], "direct message user ID");
        assert_eq!(ids("games"), ["!c:example.org"], "another address");
        assert_eq!(ids("team"), ["!a:example.org"], "the name still matches");
    }

    // Nobody types a room ID to find a room. Part of it, such as the server name, matches no
    // room.
    #[test]
    fn room_id_fragment_matches_nothing() {
        let all = vec![
            Target::new("!a:example.org", "Team"),
            Target::new("!b:example.org", "Club"),
        ];
        assert!(shown(&all, "example.org", ROWS).0.is_empty());
        assert!(shown(&all, "!a:", ROWS).0.is_empty());
    }

    #[test]
    fn search_finds_dm_by_id() {
        let mut all = vec![
            Target::with_main_handle("!a:example.org", "Bob", "@bob:example.org"),
            Target::with_main_handle("!b:example.org", "Bob", "@bob:example.org"),
        ];
        mark_shared_names(&mut all);
        assert_eq!(all[0].main_handle, "!a:example.org", "the address to show");
        assert_eq!(shown(&all, "@bob", ROWS).0.len(), 2);
    }

    #[test]
    fn empty_search_lists_first_rows() {
        let all: Vec<Target> = (1..=4).map(target).collect();
        let (rows, more) = shown(&all, "", 2);
        assert_eq!(rows, [&target(1), &target(2)]);
        assert!(more);
    }

    #[test]
    fn search_without_match_no_row() {
        let all: Vec<Target> = (1..=2).map(target).collect();
        let (rows, more) = shown(&all, "zzz", ROWS);
        assert!(rows.is_empty());
        assert!(!more);
        assert!(shown(&[], "", ROWS).0.is_empty());
    }

    #[test]
    fn note_explains_empty_or_short_list() {
        assert_eq!(
            note(0, 0, false).as_deref(),
            Some("You have no conversations.")
        );
        assert_eq!(
            note(5, 0, false).as_deref(),
            Some("No conversation matches this name or address.")
        );
        assert_eq!(
            note(500, 100, true).as_deref(),
            Some("Type more of the name to narrow the list")
        );
        assert_eq!(note(5, 5, false), None);
    }

    #[test]
    fn different_crop_is_different_content() {
        let a = std::path::PathBuf::from("/c/a.png");
        let b = std::path::PathBuf::from("/c/b.png");
        let (plain, cropped) = (
            LastContent::Content(None),
            LastContent::Content(Some(a.clone())),
        );
        assert!(
            !content_changed(&LastContent::Nothing, Some(&a)),
            "first attempt keeps IDs"
        );
        assert!(!content_changed(&plain, None));
        assert!(content_changed(&plain, Some(&a)));
        assert!(content_changed(&cropped, Some(&b)));
        assert!(content_changed(&cropped, None));
        assert!(!content_changed(&cropped, Some(&a)));
    }
}
