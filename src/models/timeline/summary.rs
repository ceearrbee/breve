use crate::support::i18n::ngettext;

use super::mapping::{room_event, row_visible, RoomEventChoices};
use super::ItemKind;

const ORDER: [u8; 6] = [
    room_event::JOINED,
    room_event::LEFT,
    room_event::INVITED,
    room_event::BANNED,
    room_event::PROFILE,
    room_event::OTHER,
];

// Kinds counted by user. Someone who joined twice counts once. The invite class also
// includes join requests and the ban class includes unbans, which count events.
const COUNTED_BY_USER: [u8; 2] = [room_event::JOINED, room_event::LEFT];

// `subjects` holds the user ID each row is about, in the order of `classes`.
fn room_event_summary(classes: &[u8], subjects: &[&str]) -> String {
    ORDER
        .iter()
        .filter_map(|&class| {
            let n = class_count(class, classes, subjects);
            (n > 0).then(|| phrase(class, n))
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

// Counts users for a kind in `COUNTED_BY_USER`, otherwise events. A row with no subject
// counts as its own user.
fn class_count(class: u8, classes: &[u8], subjects: &[&str]) -> u32 {
    let rows = classes
        .iter()
        .zip(subjects)
        .filter(|(c, _)| **c == class)
        .map(|(_, subject)| *subject);
    let n = if COUNTED_BY_USER.contains(&class) {
        let mut seen = std::collections::HashSet::new();
        rows.filter(|subject| subject.is_empty() || seen.insert(*subject))
            .count()
    } else {
        rows.count()
    };
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn phrase(class: u8, n: u32) -> String {
    match class {
        room_event::JOINED => ngettext("{n} person joined", "{n} people joined", n),
        room_event::LEFT => ngettext("{n} person left", "{n} people left", n),
        room_event::INVITED => ngettext("{n} invite", "{n} invites", n),
        room_event::BANNED => ngettext("{n} ban", "{n} bans", n),
        room_event::PROFILE => ngettext(
            "{n} name or picture change",
            "{n} name or picture changes",
            n,
        ),
        _ => ngettext("{n} room change", "{n} room changes", n),
    }
}

/// Row indexes of each visible run, in order. A row the filter drops, such as a hidden kind or
/// an `ItemKind::Other` row, doesn't end a run. The timeline shows nothing there.
pub(super) fn visible_runs(
    kinds: &[ItemKind],
    classes: &[u8],
    open: bool,
    choices: RoomEventChoices,
) -> Vec<Vec<usize>> {
    let mut runs = Vec::new();
    let mut run = Vec::new();
    for (at, (&kind, &class)) in kinds.iter().zip(classes).enumerate() {
        if !row_visible(kind, class, open, choices) {
            continue;
        }
        if kind == ItemKind::Technical {
            run.push(at);
        } else if !run.is_empty() {
            runs.push(std::mem::take(&mut run));
        }
    }
    if !run.is_empty() {
        runs.push(run);
    }
    runs
}

pub(super) fn run_holding(
    kinds: &[ItemKind],
    classes: &[u8],
    open: bool,
    choices: RoomEventChoices,
    at: usize,
) -> Option<Vec<usize>> {
    visible_runs(kinds, classes, open, choices)
        .into_iter()
        .find(|run| run.contains(&at))
}

/// Leader of the visible run around the hidden row at `at`, meaning a row of the run comes
/// before it and another after it. A jump to that row stops on the leader.
pub(super) fn leader_around(
    kinds: &[ItemKind],
    classes: &[u8],
    open: bool,
    choices: RoomEventChoices,
    at: usize,
) -> Option<usize> {
    visible_runs(kinds, classes, open, choices)
        .into_iter()
        .find(|run| {
            run.first().is_some_and(|&first| first < at)
                && run.last().is_some_and(|&last| at < last)
        })
        .map(|run| run[0])
}

/// Leader of the collapsed run that hides the row at `at`, whether the run contains it or
/// surrounds a hidden kind. `None` if that run shows all its rows, per `expanded`.
pub(super) fn collapsed_leader(
    kinds: &[ItemKind],
    classes: &[u8],
    open: bool,
    choices: RoomEventChoices,
    at: usize,
    expanded: impl Fn(usize) -> bool,
) -> Option<usize> {
    let leader = run_holding(kinds, classes, open, choices, at)
        .and_then(|run| run.first().copied())
        .or_else(|| leader_around(kinds, classes, open, choices, at))?;
    (!expanded(leader)).then_some(leader)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct RunPlace {
    /// Rows in the run, on the leader of a run with an arrow. 0 on every other row.
    pub(super) count: u32,
    /// Summary of the run, on the leader of a run with an arrow.
    pub(super) summary: String,
    /// All rows show when the room is open or the user expanded the run.
    pub(super) expanded: bool,
    /// While the room is open, the arrow closes the room events instead of folding the run.
    pub(super) open: bool,
    pub(super) collapsed: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct RunMark {
    /// Anchors a run the user expanded. Every row of the run is an anchor at expansion time.
    pub(super) anchor: bool,
    /// Led a run that the last collapse left collapsed.
    pub(super) collapsed_leader: bool,
}

// A run counts as expanded if it contains an anchor and no leader of a collapsed run. Every
// row of an expanded run is an anchor, which keeps a run whose leader is hidden expanded. A run
// merged from an expanded and a collapsed part stays collapsed. When a run splits, each part
// with an anchor stays expanded and a part of only later rows collapses.
fn expanded_by_reader(marks: impl Iterator<Item = RunMark>) -> bool {
    let (mut anchor, mut collapsed) = (false, false);
    for mark in marks {
        anchor |= mark.anchor;
        collapsed |= mark.collapsed_leader;
    }
    anchor && !collapsed
}

/// The collapse state of each row. `subjects` holds the user ID each row is about. `mark` returns
/// the state the user left on the row at an index (see [`RunMark`]).
///
/// Runs, counts and summaries come from the rows the filter keeps. A hidden kind doesn't
/// count and an `ItemKind::Other` row doesn't split a run. In an open room each run has an
/// arrow, which closes the room events. In a closed room, a run of two or more rows collapses
/// under its leader and its arrow expands only that run. A run of one is a plain line.
pub(super) fn collapse_places(
    kinds: &[ItemKind],
    classes: &[u8],
    subjects: &[String],
    open: bool,
    choices: RoomEventChoices,
    mark: impl Fn(usize) -> RunMark,
) -> Vec<RunPlace> {
    let mut places = vec![
        RunPlace {
            expanded: open,
            open,
            ..RunPlace::default()
        };
        kinds.len()
    ];
    for run in visible_runs(kinds, classes, open, choices) {
        let arrow = open || run.len() > 1;
        let expanded = open || expanded_by_reader(run.iter().map(|&at| mark(at)));
        let leader = run[0];
        if arrow {
            places[leader].count = u32::try_from(run.len()).unwrap_or(u32::MAX);
            let run_classes: Vec<u8> = run.iter().map(|&at| classes[at]).collect();
            let run_subjects: Vec<&str> = run
                .iter()
                .map(|&at| subjects.get(at).map_or("", String::as_str))
                .collect();
            places[leader].summary = room_event_summary(&run_classes, &run_subjects);
        }
        for &at in &run {
            places[at].expanded = expanded;
            places[at].collapsed = at != leader && !expanded;
        }
    }
    places
}

/// True for a row of a collapsed run, or the run's leader, which shows only the summary.
pub(super) fn collapse_hides_line(collapsed: bool, count: u32, expanded: bool) -> bool {
    collapsed || (count > 0 && !expanded)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RoomEventLook {
    pub(crate) line: bool,
    pub(crate) arrow: bool,
}

/// `count` is the count from its `RunPlace`, and `expanded` says its run shows every row.
///
/// A room event is a line, but the leader of a collapsed run shows only the run's summary.
/// Only a leader with a count has the arrow.
pub(crate) fn room_event_look(kind: ItemKind, count: u32, expanded: bool) -> RoomEventLook {
    let room_event = kind == ItemKind::Technical;
    let arrow = room_event && count > 0;
    RoomEventLook {
        line: kind == ItemKind::State || (room_event && (expanded || !arrow)),
        arrow,
    }
}

#[cfg(test)]
mod tests {
    use super::room_event::{BANNED, INVITED, JOINED, LEFT, OTHER, PROFILE};
    use super::*;

    const TECH: ItemKind = ItemKind::Technical;
    const MSG: ItemKind = ItemKind::Message;
    const HIDDEN: ItemKind = ItemKind::Other;

    fn joins_only() -> RoomEventChoices {
        RoomEventChoices {
            joins: true,
            ..RoomEventChoices::default()
        }
    }

    fn people(n: usize) -> Vec<String> {
        (0..n).map(|at| format!("@p{at}:hs")).collect()
    }

    fn closed(kinds: &[ItemKind], classes: &[u8]) -> Vec<RunPlace> {
        let subjects = people(kinds.len());
        collapse_places(kinds, classes, &subjects, false, joins_only(), |_| {
            RunMark::default()
        })
    }

    fn marks(
        anchor: impl Fn(usize) -> bool,
        collapsed: impl Fn(usize) -> bool,
    ) -> impl Fn(usize) -> RunMark {
        move |at| RunMark {
            anchor: anchor(at),
            collapsed_leader: collapsed(at),
        }
    }

    #[test]
    fn run_holds_only_shown_rows() {
        let kinds = [TECH, TECH, HIDDEN, TECH, MSG, TECH];
        let classes = [JOINED, LEFT, 0, JOINED, 0, JOINED];
        assert_eq!(
            visible_runs(&kinds, &classes, false, joins_only()),
            vec![vec![0, 3], vec![5]]
        );
        assert_eq!(
            visible_runs(&kinds, &classes, true, joins_only()),
            vec![vec![0, 1, 3], vec![5]]
        );
        assert!(visible_runs(&[MSG, MSG], &[0, 0], false, joins_only()).is_empty());
        assert!(visible_runs(&[], &[], true, joins_only()).is_empty());
    }

    #[test]
    fn closed_room_collapses_shown_run() {
        let kinds = [TECH, TECH, TECH, TECH];
        let classes = [JOINED, LEFT, JOINED, JOINED];
        let places = closed(&kinds, &classes);
        assert_eq!(places[0].count, 3);
        assert_eq!(places[0].summary, "3 people joined");
        assert!(
            !places[0].expanded && !places[0].collapsed,
            "the leader shows"
        );
        assert!(places[2].collapsed && places[3].collapsed);
        assert_eq!(places[2].count, 0);
        assert!(places[2].summary.is_empty());
    }

    #[test]
    fn hidden_row_does_not_split_run() {
        let kinds = [TECH, HIDDEN, TECH];
        let classes = [JOINED, 0, JOINED];
        let places = closed(&kinds, &classes);
        assert_eq!(places[0].count, 2);
        assert_eq!(places[0].summary, "2 people joined");
        assert!(places[2].collapsed, "second join folds");
        assert_eq!(places[2].count, 0, "only one arrow");
        assert!(!places[1].collapsed && places[1].count == 0);
    }

    #[test]
    fn run_of_one_is_line() {
        let places = closed(&[MSG, TECH, TECH, MSG], &[0, JOINED, LEFT, 0]);
        assert_eq!(places[1], RunPlace::default());
        let look = room_event_look(TECH, places[1].count, places[1].expanded);
        assert!(look.line && !look.arrow);
    }

    #[test]
    fn user_expands_one_run_alone() {
        let kinds = [TECH, TECH, MSG, TECH, TECH];
        let classes = [JOINED, JOINED, 0, JOINED, JOINED];
        let subjects = people(kinds.len());
        let places = collapse_places(
            &kinds,
            &classes,
            &subjects,
            false,
            joins_only(),
            marks(|at| at == 1, |_| false),
        );
        assert!(places[0].expanded && places[1].expanded);
        assert!(!places[1].collapsed);
        assert_eq!(places[0].count, 2, "arrow kept");
        assert!(!places[3].expanded && places[4].collapsed);
    }

    #[test]
    fn open_room_expands_each_run() {
        let kinds = [TECH, TECH, MSG, TECH];
        let classes = [JOINED, LEFT, 0, BANNED];
        let subjects = people(kinds.len());
        let places = collapse_places(
            &kinds,
            &classes,
            &subjects,
            true,
            joins_only(),
            marks(|_| false, |_| false),
        );
        assert_eq!(places[0].count, 2);
        assert_eq!(places[0].summary, "1 person joined · 1 person left");
        assert_eq!(places[3].count, 1);
        assert!(places
            .iter()
            .all(|place| place.expanded && place.open && !place.collapsed));
    }

    #[test]
    fn closed_room_marks_no_open() {
        let kinds = [TECH, TECH];
        let classes = [JOINED, JOINED];
        let subjects = people(2);
        let places = collapse_places(
            &kinds,
            &classes,
            &subjects,
            false,
            joins_only(),
            marks(|_| true, |_| false),
        );
        assert!(places.iter().all(|place| place.expanded && !place.open));
    }

    #[test]
    fn merged_run_expands_if_both() {
        let kinds = [TECH, TECH, TECH, TECH];
        let classes = [JOINED; 4];
        let subjects = people(4);
        let collapse = |anchors: &'static [usize], collapsed: &'static [usize]| {
            collapse_places(
                &kinds,
                &classes,
                &subjects,
                false,
                joins_only(),
                marks(|at| anchors.contains(&at), |at| collapsed.contains(&at)),
            )
        };
        let one_expanded = collapse(&[0], &[2]);
        assert!(!one_expanded[0].expanded, "the folded part expanded");
        assert!(one_expanded[3].collapsed);
        let both_expanded = collapse(&[0, 2], &[]);
        assert!(both_expanded.iter().all(|place| place.expanded));
    }

    #[test]
    fn split_run_expands_anchored_parts() {
        let kinds = [TECH, TECH, MSG, TECH, TECH];
        let classes = [JOINED, JOINED, 0, JOINED, JOINED];
        let subjects = people(kinds.len());
        let collapse = |anchors: &'static [usize]| {
            collapse_places(
                &kinds,
                &classes,
                &subjects,
                false,
                joins_only(),
                marks(|at| anchors.contains(&at), |_| false),
            )
        };
        let split = collapse(&[0, 1, 3, 4]);
        assert!(split.iter().all(|place| !place.collapsed), "{split:?}");
        assert!(split[0].expanded && split[3].expanded);
        let later = collapse(&[0, 1]);
        assert!(later[0].expanded && later[1].expanded);
        assert!(!later[3].expanded && later[4].collapsed);
    }

    #[test]
    fn run_without_visible_leader_expands() {
        let kinds = [TECH, TECH, TECH];
        let classes = [LEFT, JOINED, JOINED];
        let subjects = people(kinds.len());
        let places = collapse_places(
            &kinds,
            &classes,
            &subjects,
            false,
            joins_only(),
            marks(|_| true, |_| false),
        );
        assert!(places[1].expanded && places[2].expanded && !places[2].collapsed);
    }

    #[test]
    fn collapsed_row_finds_its_run() {
        let kinds = [TECH, TECH, MSG, TECH, HIDDEN, TECH];
        let classes = [JOINED, JOINED, 0, JOINED, 0, JOINED];
        let run = |at| run_holding(&kinds, &classes, false, joins_only(), at);
        assert_eq!(run(1), Some(vec![0, 1]));
        assert_eq!(run(5), Some(vec![3, 5]));
        assert_eq!(run(2), None, "message, no run");
        assert_eq!(run(4), None, "hidden row");
        assert_eq!(run(9), None, "past the end");
    }

    #[test]
    fn hidden_row_finds_run_leader() {
        let kinds = [HIDDEN, TECH, HIDDEN, TECH, HIDDEN, MSG, HIDDEN, TECH];
        let classes = [0, JOINED, 0, JOINED, 0, 0, 0, JOINED];
        let leader = |at| leader_around(&kinds, &classes, false, joins_only(), at);
        assert_eq!(leader(2), Some(1));
        assert_eq!(leader(0), None, "before the run");
        assert_eq!(leader(4), None, "after the run");
        assert_eq!(leader(6), None, "run of one");
        assert_eq!(leader(1), None, "the leader itself");
    }

    #[test]
    fn collapsed_run_gives_leader() {
        let kinds = [TECH, HIDDEN, TECH, TECH, MSG, HIDDEN];
        let classes = [JOINED, 0, JOINED, JOINED, 0, 0];
        let collapsed = |at| collapsed_leader(&kinds, &classes, false, joins_only(), at, |_| false);
        assert_eq!(collapsed(1), Some(0), "hidden kind in run");
        assert_eq!(collapsed(3), Some(0), "last member");
        assert_eq!(collapsed(5), None, "hidden kind, no run");
        let expanded = |at| collapsed_leader(&kinds, &classes, false, joins_only(), at, |_| true);
        assert_eq!(expanded(1), None, "an expanded run");
        assert_eq!(expanded(3), None);
        let open = collapsed_leader(&kinds, &classes, true, joins_only(), 1, |_| true);
        assert_eq!(open, None, "open room");
    }

    #[test]
    fn look_of_room_event() {
        let look = |count, expanded| room_event_look(TECH, count, expanded);
        assert_eq!(
            look(3, false),
            RoomEventLook {
                line: false,
                arrow: true
            }
        );
        assert_eq!(
            look(3, true),
            RoomEventLook {
                line: true,
                arrow: true
            }
        );
        for expanded in [false, true] {
            assert_eq!(
                look(0, expanded),
                RoomEventLook {
                    line: true,
                    arrow: false
                }
            );
        }
    }

    #[test]
    fn collapse_hides_row_and_leader() {
        assert!(collapse_hides_line(true, 0, false), "a folded row");
        assert!(collapse_hides_line(false, 3, false), "a folded leader");
        assert!(!collapse_hides_line(false, 3, true), "an expanded leader");
        assert!(!collapse_hides_line(false, 0, false), "a line alone");
        for expanded in [false, true] {
            assert_eq!(
                collapse_hides_line(false, 3, expanded),
                !room_event_look(TECH, 3, expanded).line,
                "same rule as look"
            );
        }
    }

    #[test]
    fn state_row_shows_line() {
        for expanded in [false, true] {
            let state = room_event_look(ItemKind::State, 0, expanded);
            assert!(state.line && !state.arrow, "state, expanded {expanded}");
            for kind in [MSG, ItemKind::Poll, ItemKind::Redacted] {
                assert_eq!(room_event_look(kind, 2, expanded), RoomEventLook::default());
            }
        }
    }

    #[test]
    fn summary_names_joins_leaves() {
        assert_eq!(
            room_event_summary(&[JOINED, LEFT, JOINED, OTHER], &["@a", "@b", "@c", "@d"]),
            "2 people joined · 1 person left · 1 room change"
        );
        assert_eq!(
            room_event_summary(&[PROFILE], &["@a"]),
            "1 name or picture change"
        );
        assert_eq!(room_event_summary(&[], &[]), "");
    }

    #[test]
    fn run_counts_people_not_events() {
        let classes = [JOINED, LEFT, JOINED, INVITED, INVITED, BANNED, BANNED];
        let subjects = ["@a", "@a", "@a", "@b", "@b", "@c", "@c"];
        assert_eq!(
            room_event_summary(&classes, &subjects),
            "1 person joined · 1 person left · 2 invites · 2 bans"
        );
        assert_eq!(
            room_event_summary(&[PROFILE, PROFILE, OTHER, OTHER], &["@a"; 4]),
            "2 name or picture changes · 2 room changes"
        );
    }

    #[test]
    fn no_subject_counts_alone() {
        assert_eq!(
            room_event_summary(&[JOINED, JOINED], &["", ""]),
            "2 people joined"
        );
    }

    #[test]
    fn collapsed_run_counts_people_once() {
        let kinds = [TECH, TECH, TECH];
        let classes = [JOINED, JOINED, JOINED];
        let subjects = [
            "@alice:example.org",
            "@alice:example.org",
            "@bob:example.org",
        ]
        .map(String::from);
        let places = collapse_places(
            &kinds,
            &classes,
            &subjects,
            false,
            joins_only(),
            marks(|_| false, |_| false),
        );
        assert_eq!(places[0].count, 3, "arrow counts rows");
        assert_eq!(places[0].summary, "2 people joined");
    }
}
