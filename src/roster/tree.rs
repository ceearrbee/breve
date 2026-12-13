//! The tree layout: spaces, rooms, then threads in a [`gtk::TreeListModel`]. Two synthetic roots
//! (Direct Messages, Ungrouped) hold rooms with no space. Assignment logic has no GTK types.

use std::collections::{HashMap, HashSet};

use gtk::gio;

use super::*;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum RootNode {
    Space(String),
    DirectMessages,
    Ungrouped,
}

impl RootNode {
    /// Stable key for the child model and collapse state. Synthetic keys can't match a room ID.
    pub(crate) fn key(&self) -> String {
        match self {
            Self::Space(id) => id.clone(),
            Self::DirectMessages => "__dm__".to_owned(),
            Self::Ungrouped => "__ungrouped__".to_owned(),
        }
    }
}

/// Plain data about a room, which spares tests a `RoomObject`.
#[derive(Debug, Clone)]
pub(crate) struct RoomPlacement {
    pub(crate) room_id: String,
    pub(crate) parent_space_id: String,
    pub(crate) is_direct: bool,
}

// Parent space if joined, else Direct Messages for a DM, else Ungrouped. Never drops a room.
fn root_node_for(placement: &RoomPlacement, known_spaces: &HashSet<String>) -> RootNode {
    if !placement.parent_space_id.is_empty() && known_spaces.contains(&placement.parent_space_id) {
        RootNode::Space(placement.parent_space_id.clone())
    } else if placement.is_direct {
        RootNode::DirectMessages
    } else {
        RootNode::Ungrouped
    }
}

// Groups rooms into root buckets: Direct Messages, each space in `space_order`, then Ungrouped.
// Every bucket exists even when empty. The top level then doesn't move, and room order is kept.
fn assign_rooms(
    placements: &[RoomPlacement],
    space_order: &[String],
) -> Vec<(RootNode, Vec<String>)> {
    let known: HashSet<String> = space_order.iter().cloned().collect();
    let mut buckets: HashMap<RootNode, Vec<String>> = HashMap::new();
    for placement in placements {
        buckets
            .entry(root_node_for(placement, &known))
            .or_default()
            .push(placement.room_id.clone());
    }
    let mut out: Vec<(RootNode, Vec<String>)> = vec![(
        RootNode::DirectMessages,
        buckets
            .remove(&RootNode::DirectMessages)
            .unwrap_or_default(),
    )];
    out.extend(space_order.iter().map(|id| {
        let node = RootNode::Space(id.clone());
        let rooms = buckets.remove(&node).unwrap_or_default();
        (node, rooms)
    }));
    out.push((
        RootNode::Ungrouped,
        buckets.remove(&RootNode::Ungrouped).unwrap_or_default(),
    ));
    out
}

struct TreeStores {
    root: gio::ListStore,
    nodes: Vec<SpaceNodeObject>,
    children: HashMap<String, gio::ListStore>,
    open_nodes: HashSet<String>,
}

fn build_stores(
    shape: &TreeShape,
    counts: Vec<u32>,
    room_by_id: &HashMap<String, RoomObject>,
) -> TreeStores {
    let root = gio::ListStore::new::<SpaceNodeObject>();
    let mut children = HashMap::new();
    let mut open_nodes = HashSet::new();
    let mut nodes = Vec::with_capacity(shape.nodes.len());
    for ((key, title, room_ids), count) in shape.nodes.iter().zip(counts) {
        let node = SpaceNodeObject::new(key, title, count);
        root.append(&node);
        nodes.push(node);

        let store = gio::ListStore::new::<RoomObject>();
        for id in room_ids {
            if let Some(room) = room_by_id.get(id) {
                store.append(room);
                if room.is_open() {
                    open_nodes.insert(key.clone());
                }
            }
        }
        children.insert(key.clone(), store);
    }
    TreeStores {
        root,
        nodes,
        children,
        open_nodes,
    }
}

// Expands before the `ListView` has the model. A bind callback that mutates a list model
// re-enters `GtkListItemManager`. Root positions index the root store and don't shift.
fn expand_roots(
    tree_model: &gtk::TreeListModel,
    root_count: u32,
    collapsed: &HashSet<String>,
    open_nodes: &HashSet<String>,
) {
    for position in 0..root_count {
        let Some(row) = tree_model.child_row(position) else {
            continue;
        };
        let Some(node) = row.item().and_downcast::<SpaceNodeObject>() else {
            continue;
        };
        let key = node.node_id();
        row.set_expanded(node_expanded(
            collapsed.contains(&key),
            open_nodes.contains(&key),
        ));
    }
}

// A branch with an open room stays expanded. With no tab strip the tree is the only way to it.
fn node_expanded(collapsed: bool, holds_open_room: bool) -> bool {
    !collapsed || holds_open_room
}

fn aggregate_unread(room_ids: &[String], unread: &HashMap<String, u32>) -> u32 {
    room_ids
        .iter()
        .filter_map(|id| unread.get(id))
        .fold(0u32, |acc, n| acc.saturating_add(*n))
}

/// Roots, titles and rooms, without counts. A rebuild of the same shape updates counts and order
/// in place. Open rooms aren't part of it. Expanding a branch keeps the model and scroll.
#[derive(Debug)]
pub(crate) struct TreeShape {
    nodes: Vec<(String, String, Vec<String>)>,
}

impl TreeShape {
    // Rooms go in a set, so room order isn't part of the shape.
    fn unordered(&self) -> Vec<(&str, &str, std::collections::BTreeSet<&str>)> {
        self.nodes
            .iter()
            .map(|(key, title, rooms)| {
                (
                    key.as_str(),
                    title.as_str(),
                    rooms.iter().map(String::as_str).collect(),
                )
            })
            .collect()
    }
}

impl PartialEq for TreeShape {
    fn eq(&self, other: &Self) -> bool {
        self.unordered() == other.unordered()
    }
}

impl Eq for TreeShape {}

mod node_imp {
    use glib::Properties;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use std::cell::{Cell, RefCell};

    #[derive(Debug, Default, Properties)]
    #[properties(wrapper_type = super::SpaceNodeObject)]
    pub struct SpaceNodeObject {
        #[property(get, set)]
        pub node_id: RefCell<String>,
        #[property(get, set)]
        pub title: RefCell<String>,
        #[property(get, set)]
        pub unread_count: Cell<u32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SpaceNodeObject {
        const NAME: &'static str = "BreveSpaceNodeObject";
        type Type = super::SpaceNodeObject;
    }

    #[glib::derived_properties]
    impl ObjectImpl for SpaceNodeObject {}
}

glib::wrapper! {
    /// Root row with a title and an unread count. Its children are the `gio::ListStore` at
    /// [`RootNode::key`].
    pub struct SpaceNodeObject(ObjectSubclass<node_imp::SpaceNodeObject>);
}

impl SpaceNodeObject {
    fn new(node_id: &str, title: &str, unread_count: u32) -> Self {
        glib::Object::builder()
            .property("node-id", node_id)
            .property("title", title)
            .property("unread-count", unread_count)
            .build()
    }
}

/// Folds or unfolds a space heading on click. Returns false for other rows.
pub(super) fn toggle_space(list_row: &gtk::TreeListRow) -> bool {
    if list_row.item().and_downcast::<SpaceNodeObject>().is_none() {
        return false;
    }
    list_row.set_expanded(!list_row.is_expanded());
    true
}

fn node_title(node: &RootNode, spaces_by_id: &HashMap<String, RoomObject>) -> String {
    match node {
        RootNode::Space(id) => spaces_by_id
            .get(id)
            .map_or_else(|| id.clone(), RoomObject::display_name),
        RootNode::DirectMessages => gettextrs::gettext("Direct Messages"),
        RootNode::Ungrouped => gettextrs::gettext("Other Rooms"),
    }
}

impl RosterView {
    /// Rebuilds the tree model and does nothing outside the tree layout.
    pub(crate) fn rebuild_tree(&self) {
        self.rebuild_tree_for(crate::settings::roster_layout());
    }

    /// [`Self::rebuild_tree`] for `layout`, while a layout is being applied and before
    /// [`crate::settings::roster_layout`] reads it back.
    pub(crate) fn rebuild_tree_for(&self, layout: crate::settings::RosterLayout) {
        if layout != crate::settings::RosterLayout::Tree {
            return;
        }
        let imp = self.imp();
        let Some(roster) = imp.roster.get() else {
            return;
        };
        let hierarchy = imp.tree.hierarchy.borrow().clone();
        let space_order: Vec<String> = hierarchy.iter().map(|(id, _)| id.clone()).collect();

        let spaces = roster.spaces.clone();
        let mut spaces_by_id = HashMap::new();
        for i in 0..spaces.n_items() {
            if let Some(space) = spaces.item(i).and_downcast::<RoomObject>() {
                spaces_by_id.insert(space.room_id(), space);
            }
        }

        let unified = roster.unified.clone();
        let mut placements = Vec::with_capacity(unified.n_items() as usize);
        let mut unread: HashMap<String, u32> = HashMap::new();
        let mut room_by_id: HashMap<String, RoomObject> = HashMap::new();
        for i in 0..unified.n_items() {
            let Some(room) = unified.item(i).and_downcast::<RoomObject>() else {
                continue;
            };
            let id = room.room_id();
            placements.push(RoomPlacement {
                room_id: id.clone(),
                parent_space_id: room.parent_space_id(),
                is_direct: room.is_direct(),
            });
            // A muted room counts only its mentions.
            unread.insert(id.clone(), crate::models::counted_unread(&room));
            room_by_id.insert(id, room);
        }

        let buckets = assign_rooms(&placements, &space_order);
        // An empty synthetic bucket is hidden. An empty space stays, which avoids flicker.
        let shape = TreeShape {
            nodes: buckets
                .iter()
                .filter(|(node, room_ids)| {
                    !room_ids.is_empty() || matches!(node, RootNode::Space(_))
                })
                .map(|(node, room_ids)| {
                    (
                        node.key(),
                        node_title(node, &spaces_by_id),
                        room_ids.clone(),
                    )
                })
                .collect(),
        };
        let counts: Vec<u32> = shape
            .nodes
            .iter()
            .map(|(_, _, room_ids)| aggregate_unread(room_ids, &unread))
            .collect();
        if self.has_tree_shape(&shape) {
            // Only counts or objects changed. The rows follow them and the model stays.
            for (node, count) in imp.tree.nodes.borrow().iter().zip(counts) {
                node.set_unread_count(count);
            }
            self.swap_rebuilt_rooms(&shape, &room_by_id);
            self.expand_open_branches(&shape, &room_by_id);
            imp.tree.shape.replace(Some(shape));
            return;
        }
        self.install_tree(roster, shape, counts, &room_by_id);
    }

    fn install_tree(
        &self,
        roster: &crate::models::Roster,
        shape: TreeShape,
        counts: Vec<u32>,
        room_by_id: &HashMap<String, RoomObject>,
    ) {
        let imp = self.imp();
        let TreeStores {
            root: root_store,
            nodes,
            children,
            open_nodes,
        } = build_stores(&shape, counts, room_by_id);
        imp.tree.nodes.replace(nodes);
        imp.tree.shape.replace(Some(shape));
        imp.tree.children.replace(children.clone());

        let thread_stores = roster.thread_stores();
        let root_count = root_store.n_items();
        let tree_model = gtk::TreeListModel::new(root_store, false, false, move |item| {
            if let Some(node) = item.downcast_ref::<SpaceNodeObject>() {
                children
                    .get(&node.node_id())
                    .filter(|store| store.n_items() > 0)
                    .map(|store| store.clone().upcast::<gtk::gio::ListModel>())
            } else {
                item.downcast_ref::<RoomObject>().map(|room| {
                    thread_stores
                        .borrow_mut()
                        .entry(room.room_id())
                        .or_insert_with(gtk::gio::ListStore::new::<ThreadObject>)
                        .clone()
                        .upcast::<gtk::gio::ListModel>()
                })
            }
        });

        expand_roots(
            &tree_model,
            root_count,
            &imp.tree.collapsed.borrow(),
            &open_nodes,
        );
        self.bind_tree_list(&tree_model);
    }

    fn expand_open_branches(&self, shape: &TreeShape, room_by_id: &HashMap<String, RoomObject>) {
        let imp = self.imp();
        let Some(tree) = imp.tree.installed.borrow().clone() else {
            return;
        };
        for (position, (key, _, room_ids)) in (0u32..).zip(&shape.nodes) {
            let holds_open = room_ids
                .iter()
                .any(|id| room_by_id.get(id).is_some_and(RoomObject::is_open));
            if !holds_open {
                continue;
            }
            let Some(row) = tree.child_row(position) else {
                continue;
            };
            if !row.is_expanded() {
                imp.tree.expand(key);
                row.set_expanded(true);
            }
        }
    }

    // A sort change makes a new `RoomObject` for the same room and the old one stops updating.
    // Swap in the current object.
    fn swap_rebuilt_rooms(&self, shape: &TreeShape, room_by_id: &HashMap<String, RoomObject>) {
        let children = self.imp().tree.children.borrow();
        for (key, _, room_ids) in &shape.nodes {
            let Some(store) = children.get(key) else {
                continue;
            };
            for (position, id) in (0u32..).zip(room_ids) {
                let Some(room) = room_by_id.get(id) else {
                    continue;
                };
                if store.item(position).as_ref() != Some(room.upcast_ref()) {
                    store.splice(position, 1, std::slice::from_ref(room));
                }
            }
        }
    }

    // Whether the list holds the tree for `shape`, which lets a rebuild keep it. Another layout
    // may have put its own model on the shared list.
    fn has_tree_shape(&self, shape: &TreeShape) -> bool {
        let imp = self.imp();
        let installed = imp
            .unified_list
            .model()
            .and_downcast::<gtk::NoSelection>()
            .and_then(|selection| selection.model())
            .and_downcast::<gtk::TreeListModel>();
        imp.tree.matches_stored(installed.as_ref(), shape)
    }

    // Rows record each space's collapse state in `imp.tree.collapsed`, which a rebuild keeps.
    fn bind_tree_list(&self, tree_model: &gtk::TreeListModel) {
        let imp = self.imp();
        // Build the factory once and change only the model. A new factory makes GTK rebind
        // every row.
        if imp.tree.factory.get().is_none() {
            let factory = gtk::SignalListItemFactory::new();
            factory.connect_setup(|_, item| {
                list_item(item).set_child(Some(&RoomTreeRow::default()));
            });
            factory.connect_bind(weak!(self as view, move |_, item| {
                let item = list_item(item);
                if let (Some(tree_row), Some(list_row)) = (
                    item.child().and_downcast::<RoomTreeRow>(),
                    item.item().and_downcast::<gtk::TreeListRow>(),
                ) {
                    tree_row.bind_tree(item, &list_row, &view.imp().tree.collapsed);
                }
            }));
            factory.connect_unbind(|_, item| {
                if let Some(tree_row) = list_item(item).child().and_downcast::<RoomTreeRow>() {
                    tree_row.unbind();
                }
            });
            let _ = imp.tree.factory.set(factory);
        }
        imp.unified_list
            .set_model(Some(&gtk::NoSelection::new(Some(tree_model.clone()))));
        imp.tree.installed.replace(Some(tree_model.clone()));
        // Another layout can set its own factory. Always set the cached one.
        // The GTK setter does nothing for the same factory.
        imp.unified_list.set_factory(imp.tree.factory.get());
        imp.unified_list.set_single_click_activate(true);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use super::{
        aggregate_unread, assign_rooms, root_node_for, RoomPlacement, RootNode, TreeShape,
    };

    fn shape(rooms: &[&str]) -> TreeShape {
        TreeShape {
            nodes: vec![(
                "dms".to_owned(),
                "People".to_owned(),
                rooms.iter().map(|id| (*id).to_owned()).collect(),
            )],
        }
    }

    #[test]
    fn shape_ignores_room_order() {
        assert_eq!(shape(&["!a", "!b"]), shape(&["!b", "!a"]));
        assert_ne!(shape(&["!a", "!b"]), shape(&["!a"]));
        assert_ne!(shape(&["!a", "!b"]), shape(&["!a", "!c"]));
    }

    fn placement(room_id: &str, parent: &str, is_direct: bool) -> RoomPlacement {
        RoomPlacement {
            room_id: room_id.to_owned(),
            parent_space_id: parent.to_owned(),
            is_direct,
        }
    }

    #[test]
    fn room_with_parent_under_space() {
        let known: HashSet<String> = ["!space:example.org".to_owned()].into_iter().collect();
        let p = placement("!room:example.org", "!space:example.org", false);
        assert_eq!(
            root_node_for(&p, &known),
            RootNode::Space("!space:example.org".to_owned())
        );
    }

    #[test]
    fn dm_without_parent_to_dms() {
        let p = placement("!dm:example.org", "", true);
        assert_eq!(root_node_for(&p, &HashSet::new()), RootNode::DirectMessages);
    }

    #[test]
    fn room_without_parent_is_ungrouped() {
        let p = placement("!room:example.org", "", false);
        assert_eq!(root_node_for(&p, &HashSet::new()), RootNode::Ungrouped);
    }

    #[test]
    fn stale_parent_falls_to_ungrouped() {
        // The parent is a space the account left. The room must stay in the tree.
        let p = placement("!room:example.org", "!left:example.org", false);
        assert_eq!(root_node_for(&p, &HashSet::new()), RootNode::Ungrouped);
    }

    #[test]
    fn two_space_room_appears_once() {
        // `parent_space_id` is already the primary parent. A two-space room has one placement.
        let p = placement("!room:example.org", "!a:example.org", false);
        let buckets = assign_rooms(
            &[p],
            &["!a:example.org".to_owned(), "!b:example.org".to_owned()],
        );
        let a = buckets
            .iter()
            .find(|(node, _)| *node == RootNode::Space("!a:example.org".to_owned()))
            .unwrap();
        let b = buckets
            .iter()
            .find(|(node, _)| *node == RootNode::Space("!b:example.org".to_owned()))
            .unwrap();
        assert_eq!(a.1, vec!["!room:example.org".to_owned()]);
        assert!(b.1.is_empty());
    }

    #[test]
    fn empty_space_appears_in_order() {
        let buckets = assign_rooms(&[], &["!empty:example.org".to_owned()]);
        assert_eq!(
            buckets[1],
            (RootNode::Space("!empty:example.org".to_owned()), vec![])
        );
    }

    #[test]
    fn direct_messages_always_come_first() {
        // First even with no direct message. The top doesn't move later.
        let spaces = ["!a:example.org".to_owned(), "!b:example.org".to_owned()];
        assert_eq!(assign_rooms(&[], &spaces)[0].0, RootNode::DirectMessages);
        let dm = placement("!dm:example.org", "", true);
        let buckets = assign_rooms(&[dm], &spaces);
        assert_eq!(buckets[0].0, RootNode::DirectMessages);
        assert_eq!(buckets[0].1, vec!["!dm:example.org".to_owned()]);
    }

    #[test]
    fn synthetic_buckets_bracket_spaces() {
        let buckets = assign_rooms(&[], &["!s:example.org".to_owned()]);
        assert_eq!(buckets.len(), 3);
        assert_eq!(buckets[0].0, RootNode::DirectMessages);
        assert_eq!(buckets[1].0, RootNode::Space("!s:example.org".to_owned()));
        assert_eq!(buckets[2].0, RootNode::Ungrouped);
        assert!(buckets[0].1.is_empty());
        assert!(buckets[2].1.is_empty());
    }

    #[test]
    fn branch_with_open_room_expanded() {
        use super::node_expanded;
        assert!(!node_expanded(true, false));
        assert!(node_expanded(false, false));
        assert!(node_expanded(true, true));
        assert!(node_expanded(false, true));
    }

    #[test]
    fn assign_rooms_preserves_bucket_order() {
        let placements = vec![
            placement("!b:example.org", "", false),
            placement("!a:example.org", "", false),
        ];
        let buckets = assign_rooms(&placements, &[]);
        let ungrouped = &buckets
            .iter()
            .find(|(n, _)| *n == RootNode::Ungrouped)
            .unwrap()
            .1;
        assert_eq!(
            *ungrouped,
            vec!["!b:example.org".to_owned(), "!a:example.org".to_owned()]
        );
    }

    #[test]
    fn aggregate_unread_sums_known_rooms() {
        let unread: HashMap<String, u32> = [("!a".to_owned(), 3u32), ("!b".to_owned(), 5)]
            .into_iter()
            .collect();
        let ids = vec!["!a".to_owned(), "!b".to_owned(), "!missing".to_owned()];
        assert_eq!(aggregate_unread(&ids, &unread), 8);
    }

    #[test]
    fn empty_bucket_unread_is_zero() {
        assert_eq!(aggregate_unread(&[], &HashMap::new()), 0);
    }
}

#[cfg(test)]
mod open_tests {
    use adw::subclass::prelude::*;
    use gtk::prelude::*;

    use super::{RosterView, SpaceNodeObject};

    fn tree_with_one_room() -> (RosterView, crate::models::Roster) {
        let view = RosterView::default();
        let roster = view.imp().roster.get().expect("roster").clone();
        let room: crate::models::RoomObject = glib::Object::new();
        room.set_room_id("!room:example.org");
        room.set_display_name("Room");
        roster.insert_synthetic(&room);
        view.imp()
            .apply_roster_layout(crate::settings::RosterLayout::Tree, &roster);
        (view, roster)
    }

    fn open_the_room(view: &RosterView, roster: &crate::models::Roster) {
        roster.set_open_state(
            &std::collections::HashSet::from(["!room:example.org".to_owned()]),
            &std::collections::HashSet::new(),
            None,
        );
        view.rebuild_tree_for(crate::settings::RosterLayout::Tree);
    }

    #[test]
    fn open_branch_room_skips_model_swap() {
        skip_without_gtk!();
        let (view, roster) = tree_with_one_room();
        let installed = view.imp().unified_list.model();
        open_the_room(&view, &roster);
        assert_eq!(
            view.imp().unified_list.model(),
            installed,
            "open branch swaps nothing"
        );
    }

    #[test]
    fn tree_counts_muted_by_mentions() {
        skip_without_gtk!();
        let view = RosterView::default();
        let roster = view.imp().roster.get().expect("roster").clone();
        let room: crate::models::RoomObject = glib::Object::new();
        room.set_room_id("!quiet:example.org");
        room.set_display_name("Quiet");
        room.set_is_muted(true);
        room.set_unread_count(4);
        roster.insert_synthetic(&room);
        view.imp()
            .apply_roster_layout(crate::settings::RosterLayout::Tree, &roster);
        let total: u32 = view
            .imp()
            .tree
            .nodes
            .borrow()
            .iter()
            .map(SpaceNodeObject::unread_count)
            .sum();
        assert_eq!(total, 0);
    }

    #[test]
    fn open_room_expands_collapsed_branch() {
        skip_without_gtk!();
        let (view, roster) = tree_with_one_room();
        let imp = view.imp();
        let tree = imp.tree.installed.borrow().clone().expect("a tree");
        let root = tree.child_row(0).expect("a root");
        let key = root
            .item()
            .and_downcast::<SpaceNodeObject>()
            .expect("a node")
            .node_id();
        imp.tree.collapsed.borrow_mut().insert(key.clone());
        root.set_expanded(false);
        open_the_room(&view, &roster);
        let root = imp
            .tree
            .installed
            .borrow()
            .clone()
            .and_then(|tree| tree.child_row(0))
            .expect("a root");
        assert!(root.is_expanded());
        assert!(!imp.tree.collapsed.borrow().contains(&key));
    }

    #[test]
    fn heading_click_toggles_space() {
        skip_without_gtk!();
        let (view, _roster) = tree_with_one_room();
        let list = view.imp().unified_list.get();
        let root = || {
            view.imp()
                .tree
                .installed
                .borrow()
                .clone()
                .and_then(|tree| tree.child_row(0))
                .expect("a root")
        };
        assert!(root().is_expanded());
        view.row_activated(&list, 0);
        assert!(!root().is_expanded());
        view.row_activated(&list, 0);
        assert!(root().is_expanded());
    }

    #[test]
    fn room_row_not_space_heading() {
        skip_without_gtk!();
        let store = gtk::gio::ListStore::new::<crate::models::RoomObject>();
        store.append(&glib::Object::new::<crate::models::RoomObject>());
        let model = gtk::TreeListModel::new(store, false, false, |_| {
            Some(gtk::gio::ListStore::new::<crate::models::RoomObject>().upcast())
        });
        let row = model.row(0).expect("a row");
        assert!(!super::toggle_space(&row));
        assert!(!row.is_expanded());
    }
}
