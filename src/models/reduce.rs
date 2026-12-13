//! Reduces `VectorDiff`s into a `gio::ListStore`, index-aligned with the SDK's `Vector`.
//! `build` creates the `GObject` for each item, and the reducer is generic over the item type.

use gtk::gio;
use gtk::prelude::*;
use matrix_sdk_ui::eyeball_im::VectorDiff;

/// Splices only the differing range. Rows outside it keep their objects and widgets.
pub(crate) fn splice_changed<T: IsA<glib::Object>>(store: &gio::ListStore, items: &[T]) {
    let old = store.n_items();
    let same = |at: u32, item: &T| {
        store
            .item(at)
            .is_some_and(|held| &held == item.upcast_ref())
    };
    let mut head = 0;
    while head < old
        && items
            .get(head as usize)
            .is_some_and(|item| same(head, item))
    {
        head += 1;
    }
    let new = u32::try_from(items.len()).unwrap_or(u32::MAX);
    let mut tail = 0;
    while tail < old - head
        && tail < new - head
        && items
            .get((new - 1 - tail) as usize)
            .is_some_and(|item| same(old - 1 - tail, item))
    {
        tail += 1;
    }
    let added = items
        .get(head as usize..(new - tail) as usize)
        .unwrap_or_default();
    if old - head - tail > 0 || !added.is_empty() {
        store.splice(head, old - head - tail, added);
    }
}

/// `Reset` to `values` that reuses the object of each key still present. A resume from
/// a gap refetches nothing. `update` applies the new value, `build` creates the rest.
pub(crate) fn reset_keyed<T, K: std::hash::Hash + Eq>(
    store: &gio::ListStore,
    values: Vec<T>,
    key_of: impl Fn(&T) -> K,
    key_of_object: impl Fn(&glib::Object) -> Option<K>,
    mut build: impl FnMut(T) -> glib::Object,
    mut update: impl FnMut(&glib::Object, T),
) {
    let mut held: std::collections::HashMap<K, glib::Object> = (0..store.n_items())
        .filter_map(|at| store.item(at))
        .filter_map(|object| key_of_object(&object).map(|key| (key, object)))
        .collect();
    let objects: Vec<glib::Object> = values
        .into_iter()
        .map(|value| match held.remove(&key_of(&value)) {
            Some(object) => {
                update(&object, value);
                object
            }
            None => build(value),
        })
        .collect();
    splice_changed(store, &objects);
}

// True if the index of `diff` is valid for a store of `len` items. A store emptied under a live
// subscription gets diffs past the end. On those, `gio::ListStore` logs `GLib-GIO-CRITICAL` and
// breaks `GtkListItemManager`. They are dropped. The caller must not feed a store from an old
// stream.
fn addressable<T>(diff: &VectorDiff<T>, len: u32) -> bool {
    let index = match diff {
        VectorDiff::Insert { index, .. } => u32::try_from(*index).unwrap_or(u32::MAX),
        // Set and Remove address an existing item. The last valid index is len - 1.
        VectorDiff::Set { index, .. } | VectorDiff::Remove { index } => {
            return u32::try_from(*index).is_ok_and(|index| index < len)
        }
        _ => return true,
    };
    index <= len
}

fn replace_at(store: &gio::ListStore, index: u32, object: glib::Object) {
    if index < store.n_items() {
        store.splice(index, 1, &[object]);
    } else {
        tracing::warn!(
            index,
            items = store.n_items(),
            "dropping out-of-range list replacement (stale subscription?)"
        );
    }
}

pub(crate) fn reduce<T: Clone>(
    store: &gio::ListStore,
    diffs: Vec<VectorDiff<T>>,
    mut build: impl FnMut(T) -> glib::Object,
) {
    for diff in diffs {
        if !addressable(&diff, store.n_items()) {
            tracing::warn!(
                items = store.n_items(),
                "dropping out-of-range list diff (stale subscription?)"
            );
            continue;
        }
        match diff {
            VectorDiff::Append { values } => {
                let objects: Vec<glib::Object> = values.into_iter().map(&mut build).collect();
                store.splice(store.n_items(), 0, &objects);
            }
            VectorDiff::Clear => store.remove_all(),
            VectorDiff::PushFront { value } => store.insert(0, &build(value)),
            VectorDiff::PushBack { value } => store.append(&build(value)),
            VectorDiff::Insert { index, value } => {
                store.insert(u32::try_from(index).unwrap_or(u32::MAX), &build(value));
            }
            VectorDiff::Set { index, value } => {
                store.splice(u32::try_from(index).unwrap_or(u32::MAX), 1, &[build(value)]);
            }
            VectorDiff::Remove { index } => {
                store.remove(u32::try_from(index).unwrap_or(u32::MAX));
            }
            VectorDiff::Truncate { length } => {
                let length = u32::try_from(length).unwrap_or(u32::MAX);
                let count = store.n_items();
                if length < count {
                    store.splice(length, count - length, &[] as &[glib::Object]);
                }
            }
            VectorDiff::Reset { values } => {
                store.remove_all();
                let objects: Vec<glib::Object> = values.into_iter().map(&mut build).collect();
                store.splice(0, 0, &objects);
            }
            VectorDiff::PopFront => {
                if store.n_items() > 0 {
                    store.remove(0);
                }
            }
            VectorDiff::PopBack => {
                let count = store.n_items();
                if count > 0 {
                    store.remove(count - 1);
                }
            }
        }
    }
}

/// Variant of [`reduce`] where a `Set` updates the object through `update` without
/// `items-changed`. An edit under the pointer keeps the GTK pointer grab.
pub(crate) fn reduce_in_place<T: Clone>(
    store: &gio::ListStore,
    diffs: Vec<VectorDiff<T>>,
    mut build: impl FnMut(T) -> glib::Object,
    mut update: impl FnMut(&glib::Object, T),
) {
    for diff in diffs {
        match diff {
            VectorDiff::Set { index, value } => {
                let index = u32::try_from(index).unwrap_or(u32::MAX);
                match store.item(index) {
                    Some(object) => update(&object, value),
                    None => replace_at(store, index, build(value)),
                }
            }
            other => reduce(store, vec![other], &mut build),
        }
    }
}

/// Variant of [`reduce_in_place`] whose `Set` emits `items-changed(index, 1, 1)`. Sort and
/// filter models re-read the row. Only [`Updated::Changed`] emits. Each emit re-sorts.
pub(crate) fn reduce_update<T: Clone>(
    store: &gio::ListStore,
    diffs: Vec<VectorDiff<T>>,
    mut build: impl FnMut(T) -> glib::Object,
    mut update: impl FnMut(&glib::Object, T) -> Updated,
) {
    for diff in diffs {
        match diff {
            VectorDiff::Set { index, value } => {
                let index = u32::try_from(index).unwrap_or(u32::MAX);
                let outcome = store
                    .item(index)
                    .map_or(Updated::Mismatch, |object| update(&object, value.clone()));
                match outcome {
                    Updated::Changed => store.items_changed(index, 1, 1),
                    Updated::Unchanged => {}
                    Updated::Mismatch => replace_at(store, index, build(value)),
                }
            }
            other => reduce(store, vec![other], &mut build),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Updated {
    /// New value applied and a sorted or filtered field changed, so emit `items-changed`.
    Changed,
    /// New value applied, and no sorted or filtered field changed.
    Unchanged,
    /// This index holds a different object. Rebuild the row.
    Mismatch,
}

#[cfg(test)]
mod tests {
    use gtk::subclass::prelude::*;

    use super::*;

    mod imp {
        use gtk::subclass::prelude::*;
        use std::cell::RefCell;

        #[derive(Default, Debug)]
        pub(crate) struct MockItem {
            pub id: RefCell<String>,
        }

        #[glib::object_subclass]
        impl ObjectSubclass for MockItem {
            const NAME: &'static str = "MockReduceItem";
            type Type = super::MockItem;
        }

        impl ObjectImpl for MockItem {}
    }

    glib::wrapper! {
        pub(crate) struct MockItem(ObjectSubclass<imp::MockItem>);
    }

    impl MockItem {
        fn new(id: &str) -> Self {
            let obj: Self = glib::Object::new();
            obj.imp().id.replace(id.to_owned());
            obj
        }

        fn id(&self) -> String {
            self.imp().id.borrow().clone()
        }
    }

    fn ids(store: &gio::ListStore) -> Vec<String> {
        (0..store.n_items())
            .map(|i| {
                store
                    .item(i)
                    .and_downcast::<MockItem>()
                    .expect("MockItem")
                    .id()
            })
            .collect()
    }

    fn apply_mock(store: &gio::ListStore, diffs: Vec<VectorDiff<&'static str>>) {
        reduce(store, diffs, |id| MockItem::new(id).upcast());
    }

    #[test]
    fn reset_reuses_kept_objects() {
        let store = gio::ListStore::new::<MockItem>();
        apply_mock(
            &store,
            vec![VectorDiff::Append {
                values: vec!["a", "b", "c"].into(),
            }],
        );
        let held = |id: &str| {
            crate::support::list_model::items::<MockItem>(&store)
                .find(|item| item.id() == id)
                .expect("held")
        };
        let (a, b) = (held("a"), held("b"));
        let mut updated = Vec::new();
        reset_keyed(
            &store,
            vec!["b", "a", "d"],
            |id| (*id).to_owned(),
            |object| object.downcast_ref::<MockItem>().map(MockItem::id),
            |id| MockItem::new(id).upcast(),
            |_, id| updated.push(id),
        );
        assert_eq!(ids(&store), ["b", "a", "d"]);
        assert_eq!(held("a"), a, "a kept its object");
        assert_eq!(held("b"), b, "b kept its object");
        assert_eq!(updated, ["b", "a"], "new values");

        reset_keyed(
            &store,
            Vec::new(),
            |id: &&str| (*id).to_owned(),
            |object| object.downcast_ref::<MockItem>().map(MockItem::id),
            |id| MockItem::new(id).upcast(),
            |_, _| {},
        );
        assert_eq!(store.n_items(), 0);
    }

    #[test]
    fn reducer_maps_diffs_to_ops() {
        let store = gio::ListStore::new::<MockItem>();

        apply_mock(
            &store,
            vec![VectorDiff::Append {
                values: vec!["a", "b", "c"].into(),
            }],
        );
        assert_eq!(ids(&store), ["a", "b", "c"]);

        apply_mock(&store, vec![VectorDiff::PushFront { value: "z" }]);
        apply_mock(&store, vec![VectorDiff::PushBack { value: "d" }]);
        assert_eq!(ids(&store), ["z", "a", "b", "c", "d"]);

        apply_mock(
            &store,
            vec![VectorDiff::Insert {
                index: 2,
                value: "x",
            }],
        );
        assert_eq!(ids(&store), ["z", "a", "x", "b", "c", "d"]);

        apply_mock(
            &store,
            vec![VectorDiff::Set {
                index: 0,
                value: "Z",
            }],
        );
        assert_eq!(ids(&store), ["Z", "a", "x", "b", "c", "d"]);

        apply_mock(&store, vec![VectorDiff::Remove { index: 2 }]);
        assert_eq!(ids(&store), ["Z", "a", "b", "c", "d"]);

        apply_mock(&store, vec![VectorDiff::PopFront]);
        apply_mock(&store, vec![VectorDiff::PopBack]);
        assert_eq!(ids(&store), ["a", "b", "c"]);

        apply_mock(&store, vec![VectorDiff::Truncate { length: 1 }]);
        assert_eq!(ids(&store), ["a"]);

        apply_mock(
            &store,
            vec![VectorDiff::Reset {
                values: vec!["p", "q"].into(),
            }],
        );
        assert_eq!(ids(&store), ["p", "q"]);

        apply_mock(&store, vec![VectorDiff::Clear]);
        assert!(ids(&store).is_empty());
    }

    #[test]
    fn out_of_range_diffs_dropped() {
        let store = gio::ListStore::new::<MockItem>();
        apply_mock(
            &store,
            vec![VectorDiff::Append {
                values: vec!["a", "b"].into(),
            }],
        );

        apply_mock(
            &store,
            vec![
                VectorDiff::Insert {
                    index: 7,
                    value: "x",
                },
                VectorDiff::Set {
                    index: 2,
                    value: "y",
                },
                VectorDiff::Remove { index: 2 },
            ],
        );
        assert_eq!(ids(&store), ["a", "b"], "store untouched");

        // An insert at the end still appends, and the last index is still addressable.
        apply_mock(
            &store,
            vec![
                VectorDiff::Insert {
                    index: 2,
                    value: "c",
                },
                VectorDiff::Set {
                    index: 2,
                    value: "C",
                },
            ],
        );
        assert_eq!(ids(&store), ["a", "b", "C"]);
    }

    #[test]
    fn set_past_end_no_row() {
        let store = gio::ListStore::new::<MockItem>();
        let build = |id: &'static str| MockItem::new(id).upcast::<glib::Object>();

        reduce_in_place(
            &store,
            vec![VectorDiff::Set {
                index: 5,
                value: "x",
            }],
            build,
            |_: &glib::Object, _: &'static str| {},
        );
        assert!(ids(&store).is_empty(), "past the end");

        reduce_update(
            &store,
            vec![VectorDiff::Set {
                index: 5,
                value: "x",
            }],
            build,
            |_: &glib::Object, _: &'static str| Updated::Mismatch,
        );
        assert!(ids(&store).is_empty(), "past the end");
    }

    #[test]
    fn in_place_set_reuses_object() {
        let store = gio::ListStore::new::<MockItem>();
        let build = |id: &'static str| MockItem::new(id).upcast::<glib::Object>();
        let update = |obj: &glib::Object, id: &'static str| {
            obj.downcast_ref::<MockItem>()
                .expect("MockItem")
                .imp()
                .id
                .replace(id.to_owned());
        };

        reduce_in_place(
            &store,
            vec![VectorDiff::Append {
                values: vec!["a", "b"].into(),
            }],
            build,
            update,
        );
        let before = store.item(1).expect("item at 1");

        reduce_in_place(
            &store,
            vec![VectorDiff::Set {
                index: 1,
                value: "B",
            }],
            build,
            update,
        );

        assert_eq!(before, store.item(1).expect("item at 1"));
        assert_eq!(ids(&store), ["a", "B"]);
        assert_eq!(store.n_items(), 2);
    }

    #[test]
    fn update_set_signals_change() {
        use std::cell::Cell;
        use std::rc::Rc;

        let store = gio::ListStore::new::<MockItem>();
        let build = |id: &'static str| MockItem::new(id).upcast::<glib::Object>();
        let update = |obj: &glib::Object, id: &'static str| {
            obj.downcast_ref::<MockItem>()
                .expect("MockItem")
                .imp()
                .id
                .replace(id.to_owned());
            Updated::Changed
        };

        reduce_update(
            &store,
            vec![VectorDiff::Append {
                values: vec!["a", "b"].into(),
            }],
            build,
            update,
        );
        let before = store.item(1).expect("item at 1");

        // Sorters, filters and badges read `items-changed` for exactly that row.
        let signalled = Rc::new(Cell::new(None));
        store.connect_items_changed(glib::clone!(
            #[strong]
            signalled,
            move |_, position, removed, added| signalled.set(Some((position, removed, added)))
        ));

        reduce_update(
            &store,
            vec![VectorDiff::Set {
                index: 1,
                value: "B",
            }],
            build,
            update,
        );

        assert_eq!(before, store.item(1).expect("item at 1"));
        assert_eq!(ids(&store), ["a", "B"]);
        assert_eq!(signalled.get(), Some((1, 1, 1)));
    }

    #[test]
    fn update_unchanged_emits_no_signal() {
        use std::cell::Cell;
        use std::rc::Rc;

        let store = gio::ListStore::new::<MockItem>();
        let build = |id: &'static str| MockItem::new(id).upcast::<glib::Object>();
        let quiet = |_: &glib::Object, _: &'static str| Updated::Unchanged;

        reduce_update(
            &store,
            vec![VectorDiff::Append {
                values: vec!["a", "b"].into(),
            }],
            build,
            quiet,
        );
        let before = store.item(1).expect("item at 1");

        let signalled = Rc::new(Cell::new(false));
        store.connect_items_changed(glib::clone!(
            #[strong]
            signalled,
            move |_, _, _, _| signalled.set(true)
        ));

        reduce_update(
            &store,
            vec![VectorDiff::Set {
                index: 1,
                value: "B",
            }],
            build,
            quiet,
        );

        assert!(!signalled.get(), "unchanged Set re-emitted");
        assert_eq!(before, store.item(1).expect("item at 1"), "same object");
    }

    #[test]
    fn update_mismatch_rebuilds_item() {
        let store = gio::ListStore::new::<MockItem>();
        let build = |id: &'static str| MockItem::new(id).upcast::<glib::Object>();
        let update = |_: &glib::Object, _: &'static str| Updated::Mismatch;

        reduce_update(
            &store,
            vec![VectorDiff::Append {
                values: vec!["a"].into(),
            }],
            build,
            update,
        );
        let before = store.item(0).expect("item at 0");

        reduce_update(
            &store,
            vec![VectorDiff::Set {
                index: 0,
                value: "z",
            }],
            build,
            update,
        );

        assert_ne!(before, store.item(0).expect("item at 0"));
        assert_eq!(ids(&store), ["z"]);
    }

    fn spliced(before: &[MockItem], after: &[MockItem]) -> Vec<(u32, u32, u32)> {
        let store = gio::ListStore::new::<MockItem>();
        store.extend_from_slice(before);
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log = seen.clone();
        store.connect_items_changed(move |_, at, removed, added| {
            log.borrow_mut().push((at, removed, added));
        });
        splice_changed(&store, after);
        assert_eq!(
            ids(&store),
            after.iter().map(MockItem::id).collect::<Vec<_>>()
        );
        seen.take()
    }

    #[test]
    fn splice_replaces_only_differing_range() {
        let [a, b, c, d] = ["a", "b", "c", "d"].map(MockItem::new);
        let all = [a.clone(), b.clone(), c.clone()];
        assert!(spliced(&all, &all).is_empty());
        assert_eq!(
            spliced(&all, &[a.clone(), d.clone(), c.clone()]),
            [(1, 1, 1)]
        );
        assert_eq!(spliced(&all, &[a.clone(), c.clone()]), [(1, 1, 0)]);
        assert_eq!(
            spliced(&all, &[d.clone(), a.clone(), b.clone(), c.clone()]),
            [(0, 0, 1)]
        );
        assert_eq!(
            spliced(&all, &[a.clone(), b.clone(), c.clone(), d.clone()]),
            [(3, 0, 1)]
        );
        assert_eq!(spliced(&all, &[]), [(0, 3, 0)]);
        assert_eq!(spliced(&[], &all), [(0, 0, 3)]);
        assert!(spliced(&[], &[]).is_empty());
        // The store holds objects, so a new object with equal contents still counts as a change.
        assert_eq!(spliced(&all, &[a, MockItem::new("b"), c]), [(1, 1, 1)]);
    }
}
