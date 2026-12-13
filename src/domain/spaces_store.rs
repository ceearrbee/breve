//! Spaces icon strip arrangement (tile order, pinned and muted sets), kept in global account
//! data. `crate::roster::spaces` supplies the hierarchy and shows the result.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use matrix_sdk::ruma::events::macros::EventContent;
use matrix_sdk::Client;
use serde::{Deserialize, Serialize};

use crate::support::account_data::{self, Synced};

/// A read ignores an ID that no longer exists.
#[derive(Clone, Debug, Default, Serialize, Deserialize, EventContent)]
#[ruma_event(type = "io.github.ceearrbee.space_order", kind = GlobalAccountData)]
pub(crate) struct SpaceOrderEventContent {
    /// Root spaces in the user's order. Other spaces follow in hierarchy order.
    #[serde(default)]
    order: Vec<String>,
    #[serde(default)]
    pinned: Vec<String>,
    #[serde(default)]
    muted: Vec<String>,
}

thread_local! {
    static STORE: RefCell<Synced<SpaceOrderEventContent>> = RefCell::default();
    // Mutes still being applied to their rooms. The icon strip shows them, but the store
    // does not hold them yet.
    static PENDING_MUTE: RefCell<HashMap<String, bool>> = RefCell::default();
}

/// `changed` runs on the GTK thread after each new copy.
pub(crate) fn set_client(client: Client, changed: fn()) {
    account_data::attach(&STORE, client, changed);
}

/// Called on sign-out so the next account starts empty.
pub(crate) fn clear_client() {
    account_data::detach(&STORE);
    PENDING_MUTE.with(|p| p.borrow_mut().clear());
}

fn read<T>(f: impl FnOnce(&SpaceOrderEventContent) -> T) -> T {
    account_data::read(&STORE, f)
}

fn edit(f: impl FnOnce(&mut SpaceOrderEventContent)) -> bool {
    account_data::edit(&STORE, "the space order was not saved", f)
}

pub(crate) fn order() -> Vec<String> {
    read(|s| s.order.clone())
}

pub(crate) fn pinned() -> HashSet<String> {
    read(|s| s.pinned.iter().cloned().collect())
}

/// For the icon strip order only. See `crate::matrix::set_room_muted`.
pub(crate) fn muted() -> HashSet<String> {
    let mut muted: HashSet<String> = read(|s| s.muted.iter().cloned().collect());
    PENDING_MUTE.with(|p| {
        for (id, pending) in p.borrow().iter() {
            if *pending {
                muted.insert(id.clone());
            } else {
                muted.remove(id);
            }
        }
    });
    muted
}

pub(crate) fn is_pinned(space_id: &str) -> bool {
    read(|s| s.pinned.iter().any(|id| id == space_id))
}

pub(crate) fn is_muted(space_id: &str) -> bool {
    PENDING_MUTE
        .with(|p| p.borrow().get(space_id).copied())
        .unwrap_or_else(|| read(|s| s.muted.iter().any(|id| id == space_id)))
}

/// Saves the root order from a drag. False while the arrangement is not loaded.
#[must_use]
pub(crate) fn set_order(order: Vec<String>) -> bool {
    edit(|s| s.order = order)
}

#[must_use]
pub(crate) fn set_pinned(space_id: &str, pinned: bool) -> bool {
    edit(|s| toggle_membership(&mut s.pinned, space_id, pinned))
}

#[must_use]
pub(crate) fn set_muted(space_id: &str, muted: bool) -> bool {
    edit(|s| toggle_membership(&mut s.muted, space_id, muted))
}

/// Shows `space_id` as muted (or not) while its rooms change. Returns false and changes
/// nothing if the arrangement is not loaded or any space's change is running. A parent and
/// its sub-space share rooms, which lets two changes leave those rooms in either state.
#[must_use]
pub(crate) fn begin_mute(space_id: &str, muted: bool) -> bool {
    if !account_data::writable(&STORE) || mute_running() {
        return false;
    }
    PENDING_MUTE.with(|p| p.borrow_mut().insert(space_id.to_owned(), muted));
    true
}

pub(crate) fn mute_running() -> bool {
    PENDING_MUTE.with(|p| !p.borrow().is_empty())
}

/// Ends the mute that [`begin_mute`] showed. Stores it if every room `changed`, else the old
/// state shows again. Returns false if the store refused.
#[must_use]
pub(crate) fn end_mute(space_id: &str, muted: bool, changed: bool) -> bool {
    PENDING_MUTE.with(|p| p.borrow_mut().remove(space_id));
    !changed || set_muted(space_id, muted)
}

fn toggle_membership(set: &mut Vec<String>, id: &str, member: bool) {
    let position = set.iter().position(|existing| existing == id);
    match (member, position) {
        (true, None) => set.push(id.to_owned()),
        (false, Some(position)) => {
            set.remove(position);
        }
        _ => {}
    }
}

const RANK_PINNED: usize = 0;
const RANK_NORMAL: usize = 1;
const RANK_MUTED: usize = 2;

/// Applies the arrangement to `hierarchy`, the SDK's `(space_id, depth)` list.
///
/// Only a root moves, with its whole subtree. In each rank bucket, roots listed in `order`
/// come first, then the others in hierarchy order.
pub(crate) fn ordered_spaces(
    hierarchy: &[(String, usize)],
    order: &[String],
    pinned: &HashSet<String>,
    muted: &HashSet<String>,
) -> Vec<(String, usize)> {
    let mut runs = split_roots(hierarchy);
    // A stable sort keeps the hierarchy order of each unlisted root.
    runs.sort_by_key(|run| {
        let id = &run[0].0;
        let rank = rank_of(id, pinned, muted);
        let position = order
            .iter()
            .position(|listed| listed == id)
            .unwrap_or(usize::MAX);
        (rank, position)
    });
    runs.into_iter().flatten().collect()
}

// One run per root: the depth-0 entry and the deeper entries after it. Entries before the
// first root form one more run.
fn split_roots(hierarchy: &[(String, usize)]) -> Vec<Vec<(String, usize)>> {
    let mut runs: Vec<Vec<(String, usize)>> = Vec::new();
    for entry in hierarchy {
        if entry.1 == 0 || runs.is_empty() {
            runs.push(vec![entry.clone()]);
        } else {
            let last = runs.len() - 1;
            runs[last].push(entry.clone());
        }
    }
    runs
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Nudge {
    Front,
    Back,
}

fn rank_of(id: &str, pinned: &HashSet<String>, muted: &HashSet<String>) -> usize {
    if pinned.contains(id) {
        RANK_PINNED
    } else if muted.contains(id) {
        RANK_MUTED
    } else {
        RANK_NORMAL
    }
}

// Index of the root `id` swaps with, if any. The neighbor must have the same rank. Rank
// decides the bucket.
fn nudge_neighbour(
    order: &[String],
    id: &str,
    direction: Nudge,
    pinned: &HashSet<String>,
    muted: &HashSet<String>,
) -> Option<usize> {
    let at = order.iter().position(|listed| listed == id)?;
    let own = rank_of(id, pinned, muted);
    let same_rank = |other: &String| rank_of(other, pinned, muted) == own;
    match direction {
        Nudge::Front => order[..at].iter().rposition(same_rank),
        Nudge::Back => order[at + 1..]
            .iter()
            .position(same_rank)
            .map(|offset| at + 1 + offset),
    }
}

pub(crate) fn can_nudge_space(
    current: &[String],
    id: &str,
    direction: Nudge,
    pinned: &HashSet<String>,
    muted: &HashSet<String>,
) -> bool {
    nudge_neighbour(current, id, direction, pinned, muted).is_some()
}

/// `current` is the order on screen. With no neighbor of the same rank, nothing moves.
pub(crate) fn nudge_space(
    current: &[String],
    id: &str,
    direction: Nudge,
    pinned: &HashSet<String>,
    muted: &HashSet<String>,
) -> Vec<String> {
    let mut order = current.to_vec();
    let Some(neighbour) = nudge_neighbour(&order, id, direction, pinned, muted) else {
        return order;
    };
    let Some(at) = order.iter().position(|listed| listed == id) else {
        return order;
    };
    order.swap(at, neighbour);
    order
}

/// `from` goes to the position of `to`. A missing ID or the same tile moves nothing.
pub(crate) fn move_space(current: &[String], from: &str, to: &str) -> Vec<String> {
    let mut order = current.to_vec();
    if from == to {
        return order;
    }
    let Some(from_index) = order.iter().position(|id| id == from) else {
        return order;
    };
    let Some(target) = order.iter().position(|id| id == to) else {
        return order;
    };
    // Insert at the target's original index. A drag down then drops after it and a drag up before
    // it.
    let moved = order.remove(from_index);
    order.insert(target.min(order.len()), moved);
    order
}

#[cfg(test)]
mod tests {
    use super::{
        can_nudge_space, move_space, nudge_space, ordered_spaces, toggle_membership, Nudge,
    };
    use std::collections::HashSet;

    fn ids(entries: &[(String, usize)]) -> Vec<String> {
        entries.iter().map(|(id, _)| id.clone()).collect()
    }

    fn hierarchy(entries: &[(&str, usize)]) -> Vec<(String, usize)> {
        entries
            .iter()
            .map(|(id, depth)| ((*id).to_owned(), *depth))
            .collect()
    }

    fn set(ids: &[&str]) -> HashSet<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn empty_arrangement_uses_server_order() {
        let h = hierarchy(&[("a", 0), ("b", 0), ("c", 0)]);
        let out = ordered_spaces(&h, &[], &set(&[]), &set(&[]));
        assert_eq!(ids(&out), ["a", "b", "c"]);
    }

    #[test]
    fn empty_hierarchy_yields_nothing() {
        let out = ordered_spaces(&[], &["a".to_owned()], &set(&["a"]), &set(&[]));
        assert!(out.is_empty());
    }

    #[test]
    fn custom_order_reorders_roots() {
        let h = hierarchy(&[("a", 0), ("b", 0), ("c", 0)]);
        let order = ["c".to_owned(), "a".to_owned(), "b".to_owned()];
        let out = ordered_spaces(&h, &order, &set(&[]), &set(&[]));
        assert_eq!(ids(&out), ["c", "a", "b"]);
    }

    #[test]
    fn sub_spaces_travel_with_parent() {
        let h = hierarchy(&[("a", 0), ("a1", 1), ("a2", 2), ("b", 0), ("b1", 1)]);
        let order = ["b".to_owned(), "a".to_owned()];
        let out = ordered_spaces(&h, &order, &set(&[]), &set(&[]));
        assert_eq!(ids(&out), ["b", "b1", "a", "a1", "a2"]);
        // The depths don't change. The icon strip's indentation holds.
        assert_eq!(out[1].1, 1);
        assert_eq!(out[3].1, 1);
        assert_eq!(out[4].1, 2);
    }

    #[test]
    fn left_space_in_order_ignored() {
        let h = hierarchy(&[("a", 0), ("b", 0)]);
        let order = ["gone".to_owned(), "b".to_owned(), "a".to_owned()];
        let out = ordered_spaces(&h, &order, &set(&[]), &set(&[]));
        assert_eq!(ids(&out), ["b", "a"]);
    }

    #[test]
    fn new_space_follows_ordered_spaces() {
        let h = hierarchy(&[("new", 0), ("a", 0), ("b", 0), ("newer", 0)]);
        let order = ["b".to_owned(), "a".to_owned()];
        let out = ordered_spaces(&h, &order, &set(&[]), &set(&[]));
        assert_eq!(ids(&out), ["b", "a", "new", "newer"]);
    }

    #[test]
    fn pinned_float_and_muted_sink() {
        let h = hierarchy(&[("a", 0), ("b", 0), ("c", 0), ("d", 0)]);
        let out = ordered_spaces(&h, &[], &set(&["c"]), &set(&["a"]));
        assert_eq!(ids(&out), ["c", "b", "d", "a"]);
    }

    #[test]
    fn pinning_wins_over_muting() {
        let h = hierarchy(&[("a", 0), ("b", 0)]);
        let out = ordered_spaces(&h, &[], &set(&["a"]), &set(&["a"]));
        assert_eq!(ids(&out), ["a", "b"]);
    }

    #[test]
    fn pinned_spaces_order_among_themselves() {
        let h = hierarchy(&[("a", 0), ("b", 0), ("c", 0)]);
        let order = ["c".to_owned(), "b".to_owned(), "a".to_owned()];
        let out = ordered_spaces(&h, &order, &set(&["a", "b"]), &set(&[]));
        assert_eq!(ids(&out), ["b", "a", "c"]);
    }

    #[test]
    fn unjoined_pin_ignored() {
        let h = hierarchy(&[("a", 0), ("b", 0)]);
        let out = ordered_spaces(&h, &[], &set(&["gone"]), &set(&[]));
        assert_eq!(ids(&out), ["a", "b"]);
    }

    #[test]
    fn hierarchy_below_root_lists_all() {
        let h = hierarchy(&[("orphan", 1), ("a", 0)]);
        let out = ordered_spaces(&h, &[], &set(&[]), &set(&[]));
        assert_eq!(ids(&out), ["orphan", "a"]);
    }

    #[test]
    fn move_space_inserts_at_target() {
        let order = ["a".to_owned(), "b".to_owned(), "c".to_owned()];
        assert_eq!(move_space(&order, "c", "a"), ["c", "a", "b"]);
        assert_eq!(move_space(&order, "a", "c"), ["b", "c", "a"]);
    }

    #[test]
    fn move_onto_itself_keeps_order() {
        let order = ["a".to_owned(), "b".to_owned()];
        assert_eq!(move_space(&order, "a", "a"), ["a", "b"]);
    }

    #[test]
    fn move_unknown_id_ignored() {
        let order = ["a".to_owned(), "b".to_owned()];
        assert_eq!(move_space(&order, "gone", "a"), ["a", "b"]);
        assert_eq!(move_space(&order, "a", "gone"), ["a", "b"]);
    }

    #[test]
    fn move_in_empty_order_stays_empty() {
        assert!(move_space(&[], "a", "b").is_empty());
    }

    #[test]
    fn nudge_front_swaps_tile_above() {
        let order = ["a".to_owned(), "b".to_owned(), "c".to_owned()];
        let out = nudge_space(&order, "c", Nudge::Front, &set(&[]), &set(&[]));
        assert_eq!(out, ["a", "c", "b"]);
    }

    #[test]
    fn nudge_back_swaps_tile_below() {
        let order = ["a".to_owned(), "b".to_owned(), "c".to_owned()];
        let out = nudge_space(&order, "a", Nudge::Back, &set(&[]), &set(&[]));
        assert_eq!(out, ["b", "a", "c"]);
    }

    #[test]
    fn nudge_past_edge_stays_put() {
        let order = ["a".to_owned(), "b".to_owned()];
        assert_eq!(
            nudge_space(&order, "a", Nudge::Front, &set(&[]), &set(&[])),
            ["a", "b"]
        );
        assert_eq!(
            nudge_space(&order, "b", Nudge::Back, &set(&[]), &set(&[])),
            ["a", "b"]
        );
    }

    #[test]
    fn nudge_unknown_id_leaves_order() {
        let order = ["a".to_owned(), "b".to_owned()];
        assert_eq!(
            nudge_space(&order, "gone", Nudge::Front, &set(&[]), &set(&[])),
            ["a", "b"]
        );
    }

    #[test]
    fn nudge_never_crosses_rank_boundary() {
        let order = ["pin".to_owned(), "a".to_owned(), "mute".to_owned()];
        let pinned = set(&["pin"]);
        let muted = set(&["mute"]);
        assert_eq!(
            nudge_space(&order, "a", Nudge::Front, &pinned, &muted),
            ["pin", "a", "mute"]
        );
        assert_eq!(
            nudge_space(&order, "a", Nudge::Back, &pinned, &muted),
            ["pin", "a", "mute"]
        );
    }

    #[test]
    fn nudge_moves_within_bucket() {
        let order = ["p1".to_owned(), "p2".to_owned(), "a".to_owned()];
        let pinned = set(&["p1", "p2"]);
        let out = nudge_space(&order, "p2", Nudge::Front, &pinned, &set(&[]));
        assert_eq!(out, ["p2", "p1", "a"]);
    }

    #[test]
    fn can_nudge_matches_nudge_move() {
        let order = ["a".to_owned(), "b".to_owned()];
        let none = set(&[]);
        assert!(!can_nudge_space(&order, "a", Nudge::Front, &none, &none));
        assert!(can_nudge_space(&order, "a", Nudge::Back, &none, &none));
        assert!(can_nudge_space(&order, "b", Nudge::Front, &none, &none));
        assert!(!can_nudge_space(&order, "b", Nudge::Back, &none, &none));
    }

    #[test]
    fn toggle_membership_no_duplicates() {
        let mut set = vec!["a".to_owned()];
        toggle_membership(&mut set, "a", true);
        assert_eq!(set, ["a"]);
        toggle_membership(&mut set, "b", false);
        assert_eq!(set, ["a"]);
        toggle_membership(&mut set, "a", false);
        assert!(set.is_empty());
    }

    #[test]
    fn mute_shown_now_stored_after() {
        assert!(super::begin_mute("!a:example.org", true));
        assert!(super::is_muted("!a:example.org"));
        assert!(super::muted().contains("!a:example.org"));
        assert!(!super::read(|s| s
            .muted
            .contains(&"!a:example.org".to_owned())));
        assert!(super::end_mute("!a:example.org", true, true));
        assert!(super::read(|s| s
            .muted
            .contains(&"!a:example.org".to_owned())));
        assert!(super::is_muted("!a:example.org"));
    }

    #[test]
    fn mute_pending_start_to_end() {
        assert!(!super::mute_running());
        assert!(super::begin_mute("!p:example.org", true));
        assert!(super::mute_running());
        assert!(
            !super::begin_mute("!p:example.org", false),
            "second change waits"
        );
        assert!(super::is_muted("!p:example.org"));
        assert!(super::end_mute("!p:example.org", true, false));
        assert!(!super::mute_running());
    }

    #[test]
    fn mute_of_other_space_waits() {
        assert!(super::begin_mute("!parent:example.org", true));
        assert!(super::mute_running());
        assert!(!super::begin_mute("!child:example.org", false));
        assert!(super::end_mute("!parent:example.org", true, false));
        assert!(super::begin_mute("!child:example.org", false));
        assert!(super::end_mute("!child:example.org", false, false));
    }

    #[test]
    fn failed_mute_restores_state() {
        assert!(super::begin_mute("!a:example.org", true));
        assert!(super::end_mute("!a:example.org", true, false));
        assert!(!super::is_muted("!a:example.org"));
        assert!(super::muted().is_empty());
        assert!(super::set_muted("!b:example.org", true));
        assert!(super::begin_mute("!b:example.org", false));
        assert!(!super::is_muted("!b:example.org"));
        assert!(super::end_mute("!b:example.org", false, false));
        assert!(super::is_muted("!b:example.org"));
    }

    #[matrix_sdk_test::async_test]
    async fn test_mute_refused_while_store_unloaded() {
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        crate::support::account_data::hold_unloaded(
            &super::STORE,
            server.client_builder().build().await,
        );
        assert!(!super::begin_mute("!a:example.org", true));
        assert!(!super::is_muted("!a:example.org"));
    }
}
