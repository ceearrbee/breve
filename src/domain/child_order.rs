//! Computes `order` keys of `m.space.child` events that move a room one place. A key is up to 50
//! ASCII characters (0x20 to 0x7E), compared by code point. A child without one sorts last.

const ZERO: u8 = 0x20;
const TOP: u8 = 0x7E;
// Key alphabet size: the characters from `ZERO` to `TOP`.
const BASE: usize = 95;
const MAX_LEN: usize = 50;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Slot {
    pub(crate) id: String,
    pub(crate) order: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Edit {
    pub(crate) id: String,
    pub(crate) order: String,
}

fn valid(key: &str) -> bool {
    key.len() <= MAX_LEN && key.bytes().all(|byte| (ZERO..=TOP).contains(&byte))
}

/// A key after `lo` and before `hi`. A `lo` of `None` means before every key, and a `hi` of
/// `None` means after every key. Also returns `None` if no key fits, a bound isn't a valid
/// key, or the key would be too long.
///
/// A key ending in the lowest character equals the key without it as a fraction but sorts
/// after it as a string. Such a bound is refused.
pub(crate) fn between(lo: Option<&str>, hi: Option<&str>) -> Option<String> {
    let lo = lo.unwrap_or_default();
    if !valid(lo) || hi.is_some_and(|hi| !valid(hi) || hi.ends_with(' ')) || lo.ends_with(' ') {
        return None;
    }
    if hi.is_some_and(|hi| lo >= hi) {
        return None;
    }
    let key = String::from_utf8(midpoint(lo.as_bytes(), hi.map(str::as_bytes))).ok()?;
    (key.len() <= MAX_LEN).then_some(key)
}

// Digits of a key after `a` and before `b`, where `a` sorts before `b`. Keys are fractions with
// each digit one place after the point.
fn midpoint(a: &[u8], b: Option<&[u8]>) -> Vec<u8> {
    if let Some(b) = b {
        // Keep the shared prefix and count a missing digit of `a` as zero.
        let shared = b
            .iter()
            .enumerate()
            .take_while(|(place, digit)| a.get(*place).copied().unwrap_or(ZERO) == **digit)
            .count();
        if shared > 0 {
            let mut key = b[..shared].to_vec();
            key.extend(midpoint(
                a.get(shared..).unwrap_or_default(),
                Some(&b[shared..]),
            ));
            return key;
        }
    }
    let low = a.first().map_or(0, |digit| usize::from(digit - ZERO));
    let high = b.map_or(BASE, |b| usize::from(b[0] - ZERO));
    if high - low > 1 {
        let middle = u8::try_from((low + high).div_ceil(2)).unwrap_or(TOP - ZERO);
        return vec![ZERO + middle];
    }
    // The first digits are adjacent.
    if let Some(b) = b.filter(|b| b.len() > 1) {
        return vec![b[0]];
    }
    let mut key = vec![ZERO + u8::try_from(low).unwrap_or(0)];
    key.extend(midpoint(a.get(1..).unwrap_or_default(), None));
    key
}

/// `count` keys in rising order, leaving room between them for later keys.
pub(crate) fn spread(count: usize) -> Vec<String> {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    // Use enough digits that each key gets a step of at least four.
    let mut width = 1;
    let mut space = 36_usize;
    while space < 4 * (count + 1) && width < MAX_LEN {
        width += 1;
        space = space.saturating_mul(36);
    }
    let step = space / (count + 1);
    (1..=count)
        .map(|place| {
            let mut value = place * step;
            let mut key = vec![b'0'; width];
            for digit in key.iter_mut().rev() {
                *digit = DIGITS[value % 36];
                value /= 36;
            }
            String::from_utf8_lossy(&key).into_owned()
        })
        .collect()
}

/// Returns `(group, position)` of child `id`.
pub(crate) fn locate(groups: &[Vec<Slot>], id: &str) -> Option<(usize, usize)> {
    groups.iter().enumerate().find_map(|(group, slots)| {
        let place = slots.iter().position(|slot| slot.id == id)?;
        Some((group, place))
    })
}

/// The key changes that move the child at `index` one place down or up in `children`, the
/// page's list. `None` if the child is already at that end. Keys already in place stay.
/// A move writes one key if every child has one. If some child has no key, it also writes
/// keys for the children before the new place.
pub(crate) fn plan_move(children: &[Slot], index: usize, down: bool) -> Option<Vec<Edit>> {
    let target = if down {
        index.checked_add(1)?
    } else {
        index.checked_sub(1)?
    };
    if index >= children.len() || target >= children.len() {
        return None;
    }
    let mut moved: Vec<&Slot> = children.iter().collect();
    let slot = moved.remove(index);
    moved.insert(target, slot);
    Some(keys_up_to(&moved, target).unwrap_or_else(|| renumber(&moved)))
}

// The keys that put `moved[target]` in place, plus a key for each child before it. A child
// without a key sorts after every child with one. The children before the moved one need
// keys. `None` if no key fits.
fn keys_up_to(moved: &[&Slot], target: usize) -> Option<Vec<Edit>> {
    let ceiling = moved.get(target + 1).and_then(|slot| slot.order.as_deref());
    let mut floor: Option<String> = None;
    let mut edits = Vec::new();
    for (place, slot) in moved[..=target].iter().enumerate() {
        let fits = slot
            .order
            .as_deref()
            .filter(|key| floor.as_deref().is_none_or(|floor| *key > floor))
            .filter(|key| ceiling.is_none_or(|ceiling| *key < ceiling));
        match fits {
            Some(key) if place != target => floor = Some(key.to_owned()),
            _ => {
                let key = between(floor.as_deref(), ceiling)?;
                edits.push(Edit {
                    id: slot.id.clone(),
                    order: key.clone(),
                });
                floor = Some(key);
            }
        }
    }
    Some(edits)
}

// New keys for the whole list, for when [`keys_up_to`] finds no room.
fn renumber(moved: &[&Slot]) -> Vec<Edit> {
    moved
        .iter()
        .zip(spread(moved.len()))
        .filter(|(slot, key)| slot.order.as_deref() != Some(key.as_str()))
        .map(|(slot, order)| Edit {
            id: slot.id.clone(),
            order,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(id: &str, order: Option<&str>) -> Slot {
        Slot {
            id: id.to_owned(),
            order: order.map(str::to_owned),
        }
    }

    // The IDs in page order after `edits`: keyed children first by code point, then
    // unkeyed ones in list order.
    fn shown(children: &[Slot], edits: &[Edit]) -> Vec<String> {
        let mut list: Vec<(usize, Slot)> = children.iter().cloned().enumerate().collect();
        for edit in edits {
            for (_, slot) in &mut list {
                if slot.id == edit.id {
                    slot.order = Some(edit.order.clone());
                }
            }
        }
        list.sort_by(|(a_place, a), (b_place, b)| {
            (a.order.is_none(), &a.order, a_place).cmp(&(b.order.is_none(), &b.order, b_place))
        });
        list.into_iter().map(|(_, slot)| slot.id).collect()
    }

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|id| (*id).to_owned()).collect()
    }

    fn assert_between(lo: Option<&str>, hi: Option<&str>) {
        let key = between(lo, hi).unwrap_or_else(|| panic!("no key between {lo:?} and {hi:?}"));
        assert!(valid(&key), "{key:?} invalid");
        assert!(!key.ends_with(' '), "{key:?} ends in space");
        if let Some(lo) = lo {
            assert!(lo < key.as_str(), "{key:?} not after {lo:?}");
        }
        if let Some(hi) = hi {
            assert!(key.as_str() < hi, "{key:?} not before {hi:?}");
        }
    }

    #[test]
    fn key_fits_fixed_pairs_bounds() {
        assert_between(Some("a"), Some("c"));
        assert_between(Some("a"), Some("b"));
        assert_between(Some("a"), Some("aa"));
        assert_between(Some("az"), Some("b"));
        assert_between(Some("a"), Some("a!"));
        assert_between(Some("~"), None);
        assert_between(None, Some("!"));
        assert_between(None, Some("0"));
        assert_between(None, None);
        assert_between(Some("abc"), Some("acc"));
        assert_between(Some("a~~"), Some("b"));
    }

    #[test]
    fn key_before_first_after_last() {
        let first = between(None, Some("m")).expect("a key before m");
        assert!(first.as_str() < "m");
        let last = between(Some("m"), None).expect("a key after m");
        assert!(last.as_str() > "m");
    }

    #[test]
    fn keys_fit_between_same_pair() {
        // Each step halves the gap. The key grows by a character now and then.
        let (lo, mut hi) = ("a".to_owned(), "b".to_owned());
        for _ in 0..40 {
            let key = between(Some(&lo), Some(&hi)).expect("a key");
            assert!(lo < key && key < hi, "{lo:?} < {key:?} < {hi:?}");
            hi = key;
        }
    }

    #[test]
    fn no_key_fits_without_room() {
        assert_eq!(between(Some("b"), Some("a")), None, "reversed");
        assert_eq!(between(Some("a"), Some("a")), None, "equal");
        assert_eq!(between(None, Some("")), None, "nothing before empty key");
    }

    #[test]
    fn invalid_bound_gives_no_key() {
        assert_eq!(between(Some("a "), Some("b")), None, "lowest character");
        assert_eq!(between(Some("a"), Some("b ")), None);
        assert_eq!(between(Some("\u{7f}"), None), None, "outside the range");
        assert_eq!(between(Some("é"), None), None, "not ASCII");
        assert_eq!(between(None, Some(&"z".repeat(51))), None, "too long");
    }

    #[test]
    fn overlong_key_refused() {
        // The only gap is one digit beyond the length limit.
        let lo = "a".repeat(MAX_LEN - 1);
        let hi = format!("{lo}!");
        assert_eq!(between(Some(&lo), Some(&hi)), None);
    }

    #[test]
    fn base_matches_character_range() {
        assert_eq!(BASE, usize::from(TOP - ZERO) + 1);
    }

    // Next value of a fixed pseudo-random sequence, below `bound`. The fixed seed repeats a
    // failure.
    fn pick(seed: &mut u64, bound: usize) -> usize {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        usize::try_from(*seed % u64::try_from(bound).unwrap_or(1)).unwrap_or(0)
    }

    // A key of one to six characters that doesn't end in the lowest one.
    fn sample_key(seed: &mut u64) -> String {
        let len = 1 + pick(seed, 6);
        let key: String = (0..len)
            .map(|_| char::from(ZERO + u8::try_from(pick(seed, BASE)).unwrap_or(0)))
            .collect();
        key.trim_end_matches(' ').to_owned()
    }

    #[test]
    fn key_fits_random_pairs() {
        let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
        for _ in 0..2000 {
            let (a, b) = (sample_key(&mut seed), sample_key(&mut seed));
            if a.is_empty() || b.is_empty() || a == b {
                continue;
            }
            let (lo, hi) = if a < b { (a, b) } else { (b, a) };
            assert_between(Some(&lo), Some(&hi));
        }
    }

    #[test]
    fn spread_rising_keys_with_gaps() {
        for count in [0, 1, 2, 8, 9, 50, 323, 324, 5000] {
            let keys = spread(count);
            assert_eq!(keys.len(), count);
            assert!(keys.windows(2).all(|pair| pair[0] < pair[1]), "{count}");
            assert!(keys.iter().all(|key| valid(key)), "{count}");
            for pair in keys.windows(2) {
                assert_between(Some(&pair[0]), Some(&pair[1]));
            }
        }
    }

    #[test]
    fn locate_finds_child_group() {
        let groups = vec![
            vec![slot("a", None), slot("b", None)],
            vec![slot("c", None)],
        ];
        assert_eq!(locate(&groups, "a"), Some((0, 0)));
        assert_eq!(locate(&groups, "b"), Some((0, 1)));
        assert_eq!(locate(&groups, "c"), Some((1, 0)));
        assert_eq!(locate(&groups, "d"), None);
        assert_eq!(locate(&[], "a"), None);
    }

    #[test]
    fn move_past_end_gives_none() {
        let list = [slot("a", Some("1")), slot("b", Some("2"))];
        assert_eq!(plan_move(&list, 0, false), None);
        assert_eq!(plan_move(&list, 1, true), None);
        assert_eq!(plan_move(&list, 5, false), None, "past the end");
        assert_eq!(plan_move(&[], 0, true), None);
    }

    #[test]
    fn move_writes_key_all_keyed() {
        let list = [
            slot("a", Some("b")),
            slot("b", Some("d")),
            slot("c", Some("f")),
        ];
        let edits = plan_move(&list, 2, false).expect("a move");
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].id, "c");
        assert_eq!(shown(&list, &edits), ids(&["a", "c", "b"]));

        let edits = plan_move(&list, 0, true).expect("a move");
        assert_eq!(edits.len(), 1);
        assert_eq!(shown(&list, &edits), ids(&["b", "a", "c"]));
    }

    #[test]
    fn move_to_edge_reorders() {
        let list = [slot("a", Some("m")), slot("b", Some("n"))];
        let edits = plan_move(&list, 1, false).expect("to the top");
        assert_eq!(shown(&list, &edits), ids(&["b", "a"]));
        let edits = plan_move(&list, 0, true).expect("to the bottom");
        assert_eq!(shown(&list, &edits), ids(&["b", "a"]));
    }

    #[test]
    fn unkeyed_move_up_one_edit() {
        // Keyed rooms sort first, so the moved room needs a key.
        let list = [slot("a", Some("b")), slot("b", None), slot("c", None)];
        let edits = plan_move(&list, 1, false).expect("a move");
        assert_eq!(edits.len(), 1);
        assert_eq!(shown(&list, &edits), ids(&["b", "a", "c"]));
    }

    #[test]
    fn unkeyed_list_gets_keys() {
        let list = [slot("a", None), slot("b", None), slot("c", None)];
        let edits = plan_move(&list, 2, false).expect("a move");
        assert_eq!(shown(&list, &edits), ids(&["a", "c", "b"]));
        assert_eq!(edits.len(), 2, "b unkeyed, sorts after");

        let edits = plan_move(&list, 0, true).expect("a move");
        assert_eq!(shown(&list, &edits), ids(&["b", "a", "c"]));
    }

    #[test]
    fn keyed_room_moves_past_unkeyed() {
        let list = [slot("a", Some("5")), slot("b", None), slot("c", None)];
        let edits = plan_move(&list, 0, true).expect("a move");
        assert_eq!(shown(&list, &edits), ids(&["b", "a", "c"]));
    }

    #[test]
    fn same_key_rooms_split_keys() {
        // The page sorts equal keys by name. The move must give the rooms different keys.
        let list = [slot("a", Some("k")), slot("b", Some("k"))];
        let edits = plan_move(&list, 1, false).expect("a move");
        assert_eq!(shown(&list, &edits), ids(&["b", "a"]));
    }

    #[test]
    fn adjacent_keys_renumber_list() {
        // The ceiling ends in the lowest character. No key fits before it.
        let list = [
            slot("a", Some("a ")),
            slot("b", Some("a !")),
            slot("c", Some("b")),
        ];
        let edits = plan_move(&list, 1, false).expect("a move");
        assert_eq!(shown(&list, &edits), ids(&["b", "a", "c"]));
        assert!(edits.iter().all(|edit| valid(&edit.order)));
    }

    #[test]
    fn move_preserves_other_room_order() {
        let list: Vec<Slot> = (0..8)
            .map(|place| slot(&format!("r{place}"), Some(&format!("k{place}"))))
            .collect();
        for index in 0..list.len() {
            for down in [false, true] {
                let Some(edits) = plan_move(&list, index, down) else {
                    assert!(if down { index == 7 } else { index == 0 });
                    continue;
                };
                let mut expected: Vec<String> = list.iter().map(|slot| slot.id.clone()).collect();
                let target = if down { index + 1 } else { index - 1 };
                expected.swap(index, target);
                assert_eq!(shown(&list, &edits), expected, "{index} {down}");
            }
        }
    }

    #[test]
    fn mixed_keys_move_new_order() {
        let keys = [None, Some("b"), Some("b"), Some("c")];
        for mask in 0..(1 << 6) {
            // Three or more rooms, some with keys. Keyed rooms sort first.
            let mut list: Vec<Slot> = (0..6)
                .map(|place| {
                    let key = (mask >> place) & 1 == 1;
                    slot(
                        &format!("r{place}"),
                        key.then_some(keys[place % 4].unwrap_or("a")),
                    )
                })
                .collect();
            list.sort_by_key(|slot| (slot.order.is_none(), slot.order.clone(), slot.id.clone()));
            for index in 0..list.len() {
                for down in [false, true] {
                    let Some(edits) = plan_move(&list, index, down) else {
                        continue;
                    };
                    let mut expected: Vec<String> =
                        list.iter().map(|slot| slot.id.clone()).collect();
                    let target = if down { index + 1 } else { index - 1 };
                    expected.swap(index, target);
                    assert_eq!(
                        shown(&list, &edits),
                        expected,
                        "mask {mask}, move {index} {down}"
                    );
                }
            }
        }
    }
}
