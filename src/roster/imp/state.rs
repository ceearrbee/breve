//! Non-widget state of the buddy list.

use std::cell::RefCell;

/// Counts on the requests button and in the window title.
#[derive(Default)]
pub(crate) struct Counts {
    pub(crate) requests_waiting: std::cell::Cell<u32>,
    pub(crate) unread_rooms: std::cell::Cell<u32>,
    pub(crate) requests_recount: std::cell::OnceCell<Box<dyn Fn()>>,
    /// Answerable knocks from the last store read, so an invite change reads no room.
    pub(crate) knocks_counted: std::cell::Cell<Option<usize>>,
    pub(crate) knocks_changed: std::cell::Cell<bool>,
    /// Invite count before the last change, to tell an arrival from an answer. `None` until the
    /// first change of a session. An invite at sign-in isn't new.
    pub(crate) invite_baseline: std::rc::Rc<std::cell::Cell<Option<u32>>>,
}

#[derive(Default)]
pub(crate) struct SpaceState {
    /// Space ID on screen. An icon strip rebuild during sync keeps the selection.
    pub(crate) selected: RefCell<Option<String>>,
    /// Space to open that the icon strip lacks yet, such as one just joined.
    pub(crate) pending: RefCell<Option<String>>,
    /// Space whose page this list opened last, in the pane or a window.
    pub(crate) opened_home: RefCell<Option<String>>,
    pub(crate) badges: RefCell<std::collections::HashMap<String, gtk::Label>>,
    /// Current accessible text per tile, so an unread change that alters no text skips the set.
    pub(crate) tile_labels: RefCell<std::collections::HashMap<String, String>>,
    pub(crate) children:
        RefCell<std::collections::HashMap<String, std::collections::HashSet<String>>>,
    pub(crate) icon_strip_shown: RefCell<Vec<crate::roster::spaces::IconStripTile>>,
    /// Generation of the newest hierarchy read, so a stale answer doesn't draw the icon strip.
    pub(crate) icon_strip_load: crate::support::generation::Generation,
    /// Stamp of the newest children read per space ID, so an older answer, or one from before a
    /// reset, stores nothing.
    pub(crate) children_asked: RefCell<std::collections::HashMap<String, u64>>,
    pub(crate) children_round: std::cell::Cell<u64>,
}

#[derive(Default)]
pub(crate) struct TreeState {
    /// The last `(space_id, depth)` hierarchy, for tree rebuilds. Only
    /// [`crate::roster::RosterView::rebuild_spaces`] resolves it.
    pub(crate) hierarchy: RefCell<Vec<(String, usize)>>,
    /// Tree shape, root nodes and model. A rebuild that changes only counts keeps the model.
    pub(crate) shape: RefCell<Option<crate::roster::tree::TreeShape>>,
    pub(crate) nodes: RefCell<Vec<crate::roster::tree::SpaceNodeObject>>,
    pub(crate) installed: RefCell<Option<gtk::TreeListModel>>,
    pub(crate) children: RefCell<std::collections::HashMap<String, gtk::gio::ListStore>>,
    /// Space IDs the user collapsed, shared with the tree rows so a rebuild keeps them collapsed.
    pub(crate) collapsed: std::rc::Rc<RefCell<std::collections::HashSet<String>>>,
    /// Built once, as a new factory makes GTK rebuild every row.
    pub(crate) factory: std::cell::OnceCell<gtk::SignalListItemFactory>,
}

/// Narrowest measured width per stage. A hidden widget measures nothing. The values stay.
#[derive(Default)]
pub(crate) struct MinWidths {
    /// Narrowest width of the full list beside the icon strip. Zero until first measured.
    pub(crate) list: std::cell::Cell<i32>,
    /// Icon strip width alone. Away hides the strip. Without this value Away can't return.
    pub(crate) icon_strip: std::cell::Cell<i32>,
    /// Narrowest width of the names stage, which is zero when not measured.
    pub(crate) names: std::cell::Cell<i32>,
    /// Narrowest width of the avatars stage, which is zero when not measured.
    pub(crate) icons: std::cell::Cell<i32>,
}

impl Counts {
    /// Returns the last knock count unless a knock changed since, and clears the change mark.
    pub(crate) fn knocks_still_counted(&self) -> Option<usize> {
        let changed = self.knocks_changed.replace(false);
        self.knocks_counted.get().filter(|_| !changed)
    }

    pub(crate) fn forget_knocks(&self) {
        self.knocks_counted.set(None);
        self.knocks_changed.set(false);
    }
}

impl SpaceState {
    pub(crate) fn selected_id(&self) -> Option<String> {
        self.selected.borrow().clone()
    }

    pub(crate) fn is_selected(&self, space_id: &str) -> bool {
        self.selected.borrow().as_deref() == Some(space_id)
    }

    pub(crate) fn has_selection(&self) -> bool {
        self.selected.borrow().is_some()
    }

    pub(crate) fn select(&self, space_id: String) {
        self.selected.replace(Some(space_id));
    }

    /// Holds `space_id` until its tile arrives. See [`Self::take_pending_if`].
    pub(crate) fn wait_for(&self, space_id: &str) {
        self.pending.replace(Some(space_id.to_owned()));
    }

    pub(crate) fn forget_pending(&self) {
        self.pending.replace(None);
    }

    pub(crate) fn take_selected(&self) -> Option<String> {
        self.selected.replace(None)
    }

    pub(crate) fn take_pending_if(&self, ready: impl Fn(&str) -> bool) -> Option<String> {
        let pending = self.pending.borrow().clone().filter(|id| ready(id));
        if pending.is_some() {
            self.pending.replace(None);
        }
        pending
    }

    pub(crate) fn forget_home(&self, space_id: &str) {
        if self.opened_home.borrow().as_deref() == Some(space_id) {
            self.opened_home.replace(None);
        }
    }

    pub(crate) fn clear_tiles(&self) {
        self.badges.borrow_mut().clear();
        self.tile_labels.borrow_mut().clear();
    }

    /// Returns the stamp of the new read, for [`Self::apply_children_response`].
    pub(crate) fn ask_children(&self, space_id: &str) -> u64 {
        let round = self.children_round.get().wrapping_add(1);
        self.children_round.set(round);
        self.children_asked
            .borrow_mut()
            .insert(space_id.to_owned(), round);
        round
    }

    /// `None` if a newer read or a reset replaced `stamp`, else whether the children changed.
    pub(crate) fn apply_children_response(
        &self,
        space_id: String,
        stamp: u64,
        ids: std::collections::HashSet<String>,
    ) -> Option<bool> {
        if self.children_asked.borrow().get(&space_id) != Some(&stamp) {
            return None;
        }
        Some(self.store_children(space_id, ids))
    }

    pub(crate) fn forget_reads(&self) {
        self.icon_strip_load.bump();
        self.children_asked.borrow_mut().clear();
    }

    /// True when the rooms differ from the stored ones.
    pub(crate) fn store_children(
        &self,
        space_id: String,
        ids: std::collections::HashSet<String>,
    ) -> bool {
        let mut children = self.children.borrow_mut();
        let changed = children.get(&space_id) != Some(&ids);
        children.insert(space_id, ids);
        changed
    }
}

impl TreeState {
    /// Top parent first.
    pub(crate) fn parents(&self, space_id: &str) -> Vec<String> {
        crate::domain::space_path::parents(&self.hierarchy.borrow(), space_id)
    }

    pub(crate) fn expand(&self, space_id: &str) {
        self.collapsed.borrow_mut().remove(space_id);
    }

    pub(crate) fn matches_stored(
        &self,
        installed: Option<&gtk::TreeListModel>,
        shape: &crate::roster::tree::TreeShape,
    ) -> bool {
        installed.is_some()
            && self.installed.borrow().as_ref() == installed
            && self.shape.borrow().as_ref() == Some(shape)
    }
}

impl MinWidths {
    pub(crate) fn of(&self, collapse: crate::domain::layout::Collapse) -> &std::cell::Cell<i32> {
        use crate::domain::layout::Collapse;
        match collapse {
            Collapse::Names => &self.names,
            Collapse::IconStrip => &self.icons,
            Collapse::List | Collapse::Away => &self.list,
        }
    }

    /// Widths for dragging the divider, where an unmeasured stage gets a guess.
    pub(crate) fn collapse_widths(&self) -> crate::domain::layout::CollapseWidths {
        let icon_strip = self.icon_strip.get();
        let list_min_width = self.list.get();
        let (icons_min_width, names_min_width) = crate::roster::collapse::narrow_min_widths(
            icon_strip,
            list_min_width,
            self.names.get(),
            self.icons.get(),
        );
        crate::domain::layout::CollapseWidths {
            icon_strip,
            icons_min_width,
            names_min_width,
            list_min_width,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::layout::Collapse;

    #[test]
    fn knock_change_drops_count_once() {
        let counts = Counts::default();
        assert_eq!(counts.knocks_still_counted(), None);
        counts.knocks_counted.set(Some(2));
        assert_eq!(counts.knocks_still_counted(), Some(2));
        counts.knocks_changed.set(true);
        assert_eq!(counts.knocks_still_counted(), None);
        assert!(!counts.knocks_changed.get());
        assert_eq!(counts.knocks_still_counted(), Some(2));
    }

    #[test]
    fn forget_knocks_clears_count_mark() {
        let counts = Counts::default();
        counts.knocks_counted.set(Some(4));
        counts.knocks_changed.set(true);
        counts.forget_knocks();
        assert_eq!(counts.knocks_counted.get(), None);
        assert!(!counts.knocks_changed.get());
    }

    #[test]
    fn selected_space_read_and_taken() {
        let space = SpaceState::default();
        assert!(!space.is_selected("!a"));
        assert!(!space.has_selection());
        assert_eq!(space.take_selected(), None);
        space.select("!a".into());
        assert!(space.has_selection());
        assert!(space.is_selected("!a"));
        assert!(!space.is_selected("!b"));
        assert_eq!(space.selected_id().as_deref(), Some("!a"));
        assert_eq!(space.take_selected().as_deref(), Some("!a"));
        assert_eq!(space.selected_id(), None);
    }

    #[test]
    fn pending_space_waits_until_ready() {
        let space = SpaceState::default();
        assert_eq!(space.take_pending_if(|_| true), None);
        space.wait_for("!a");
        assert_eq!(space.take_pending_if(|_| false), None);
        assert_eq!(space.pending.borrow().as_deref(), Some("!a"));
        assert_eq!(
            space.take_pending_if(|id| id == "!a").as_deref(),
            Some("!a")
        );
        assert!(space.pending.borrow().is_none());
        space.wait_for("!b");
        space.forget_pending();
        assert_eq!(space.take_pending_if(|_| true), None);
    }

    #[test]
    fn forget_home_spares_other_page() {
        let space = SpaceState::default();
        space.opened_home.replace(Some("!a".into()));
        space.forget_home("!b");
        assert_eq!(space.opened_home.borrow().as_deref(), Some("!a"));
        space.forget_home("!a");
        assert!(space.opened_home.borrow().is_none());
    }

    #[test]
    fn newest_space_read_wins() {
        let space = SpaceState::default();
        let ids: std::collections::HashSet<String> = ["!r".to_owned()].into();
        let older = space.ask_children("!a");
        let newer = space.ask_children("!a");
        let other = space.ask_children("!b");
        assert_eq!(
            space.apply_children_response("!a".into(), older, ids.clone()),
            None
        );
        assert_eq!(
            space.apply_children_response("!a".into(), newer, ids.clone()),
            Some(true)
        );
        assert_eq!(
            space.apply_children_response("!b".into(), other, ids),
            Some(true)
        );
    }

    #[test]
    fn reset_drops_pending_reads() {
        let space = SpaceState::default();
        let strip = space.icon_strip_load.bump();
        let children = space.ask_children("!a");
        space.forget_reads();
        assert!(!space.icon_strip_load.is_current(strip));
        assert_eq!(
            space.apply_children_response(
                "!a".into(),
                children,
                std::collections::HashSet::default()
            ),
            None
        );
    }

    #[test]
    fn store_children_reports_change() {
        let space = SpaceState::default();
        let ids: std::collections::HashSet<String> = ["!r".to_owned()].into();
        assert!(space.store_children("!a".into(), ids.clone()));
        assert!(!space.store_children("!a".into(), ids));
        assert!(space.store_children("!a".into(), std::collections::HashSet::default()));
        assert!(space.children.borrow()["!a"].is_empty());
    }

    #[test]
    fn tree_expand_and_parents() {
        let tree = TreeState::default();
        tree.collapsed.borrow_mut().insert("!a".into());
        tree.expand("!a");
        tree.expand("!missing");
        assert!(tree.collapsed.borrow().is_empty());
        tree.hierarchy.replace(vec![
            ("!top".into(), 0),
            ("!mid".into(), 1),
            ("!leaf".into(), 2),
        ]);
        assert_eq!(tree.parents("!leaf"), ["!top", "!mid"]);
        assert!(tree.parents("!top").is_empty());
        assert!(tree.parents("!gone").is_empty());
    }

    #[test]
    fn each_stage_own_width() {
        let widths = MinWidths::default();
        widths.of(Collapse::Names).set(1);
        widths.of(Collapse::IconStrip).set(2);
        widths.of(Collapse::List).set(3);
        assert_eq!((widths.names.get(), widths.icons.get()), (1, 2));
        assert_eq!(widths.list.get(), 3);
        widths.of(Collapse::Away).set(4);
        assert_eq!(widths.list.get(), 4);
    }

    #[test]
    fn collapse_widths_keep_order() {
        let widths = MinWidths::default();
        widths.icon_strip.set(60);
        widths.list.set(300);
        let guessed = widths.collapse_widths();
        assert_eq!(guessed.icon_strip, 60);
        assert_eq!(guessed.list_min_width, 300);
        assert!(60 < guessed.icons_min_width);
        assert!(guessed.icons_min_width < guessed.names_min_width);
        assert!(guessed.names_min_width < 300);
        widths.names.set(200);
        widths.icons.set(100);
        let measured = widths.collapse_widths();
        assert_eq!(
            (measured.icons_min_width, measured.names_min_width),
            (100, 200)
        );
    }
}
