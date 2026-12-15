//! The split panes of the main window. The pure tree in `panes` holds the structure and the focus.
//! This module builds nested `Gtk.Paned` widgets from it, with one tab view per pane.

mod actions;
mod drop;
mod pane;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;

pub(crate) use pane::PaneParts;

use super::panes::{Direction, Layout, Node, PaneId, Side};
use super::MatrixClientWindow;
use crate::support::widgets::SetClass;

#[derive(Debug)]
pub(crate) struct Panes {
    holder: adw::Bin,
    layout: RefCell<Layout>,
    parts: RefCell<HashMap<PaneId, Rc<PaneParts>>>,
    dividers: RefCell<Vec<gtk::Paned>>,
}

impl MatrixClientWindow {
    fn panes(&self) -> Option<Rc<Panes>> {
        self.imp().panes.borrow().clone()
    }

    pub(crate) fn pane_parts(&self, id: PaneId) -> Option<Rc<PaneParts>> {
        self.panes()?.parts.borrow().get(&id).cloned()
    }

    pub(crate) fn active_pane(&self) -> Option<Rc<PaneParts>> {
        let panes = self.panes()?;
        let active = panes.layout.borrow().active();
        let parts = panes.parts.borrow().get(&active).cloned();
        parts
    }

    pub(crate) fn all_panes(&self) -> Vec<Rc<PaneParts>> {
        let Some(panes) = self.panes() else {
            return Vec::new();
        };
        let order: Vec<PaneId> = panes
            .layout
            .borrow()
            .panes()
            .iter()
            .map(|pane| pane.id)
            .collect();
        let parts = panes.parts.borrow();
        order
            .iter()
            .filter_map(|id| parts.get(id).cloned())
            .collect()
    }

    pub(crate) fn tab_views(&self) -> Vec<adw::TabView> {
        self.all_panes()
            .iter()
            .map(|parts| parts.view.clone())
            .collect()
    }

    /// The pane in the window's corner, which has the title buttons.
    pub(super) fn corner_pane(&self, at_start: bool) -> Option<PaneId> {
        let panes = self.panes()?;
        let layout = panes.layout.borrow();
        Some(if at_start {
            layout.top_left()
        } else {
            layout.top_right()
        })
    }

    pub(crate) fn pane_count(&self) -> usize {
        self.panes()
            .map_or(0, |panes| panes.layout.borrow().panes().len())
    }

    pub(crate) fn pane_layout(&self) -> Option<Layout> {
        let panes = self.panes()?;
        Self::read_ratios(&panes);
        let mut layout = panes.layout.borrow().clone();
        for parts in self.all_panes() {
            layout.set_tabs(
                parts.id,
                crate::chat_window::open_record_entries_in(&parts.view),
            );
        }
        Some(layout)
    }

    pub(super) fn ensure_panes(&self) -> Rc<Panes> {
        if let Some(panes) = self.panes() {
            return panes;
        }
        let layout = self
            .imp()
            .pane_plan
            .borrow()
            .as_ref()
            .map_or_else(|| Layout::single(Vec::new()), Layout::without_tabs);
        let ids: Vec<PaneId> = layout.panes().iter().map(|pane| pane.id).collect();
        let holder = adw::Bin::new();
        holder.set_vexpand(true);
        // A minimum chat width gives the docked chat more than a sliver.
        holder.set_size_request(480, -1);
        let panes = Rc::new(Panes {
            holder,
            layout: RefCell::new(layout),
            parts: RefCell::new(HashMap::new()),
            dividers: RefCell::new(Vec::new()),
        });
        self.imp().panes.replace(Some(panes.clone()));
        for id in ids {
            let parts = self.build_pane(id);
            panes.parts.borrow_mut().insert(id, parts);
        }
        self.place_panes();
        self.install_close_keys();
        self.dock_pane(&panes.holder);
        // With a conversation beside it, the buddy list can collapse to the icon strip and then
        // disappear. The divider, the icon strip toggle and Ctrl+Shift+B set the same state.
        self.setup_split_collapse();
        self.mark_active_pane();
        panes
    }

    fn place_panes(&self) {
        let Some(panes) = self.panes() else {
            return;
        };
        let old: Vec<gtk::Paned> = panes.dividers.take();
        for paned in &old {
            paned.set_start_child(None::<&gtk::Widget>);
            paned.set_end_child(None::<&gtk::Widget>);
        }
        panes.holder.set_child(None::<&gtk::Widget>);
        let layout = panes.layout.borrow().clone();
        let parts = panes.parts.borrow().clone();
        let mut dividers = Vec::new();
        let root = build_node(layout.root(), &parts, &mut dividers);
        panes.holder.set_child(root.as_ref());
        panes.dividers.replace(dividers);
        self.refresh_chrome();
        self.refresh_strip();
        self.refresh_pane_actions();
    }

    fn read_ratios(panes: &Panes) {
        let dividers = panes.dividers.borrow().clone();
        let mut ratios = panes.layout.borrow().ratios();
        if ratios.len() != dividers.len() {
            return;
        }
        for (ratio, paned) in ratios.iter_mut().zip(&dividers) {
            let size = match paned.orientation() {
                gtk::Orientation::Horizontal => paned.width(),
                _ => paned.height(),
            };
            // A divider with no position yet keeps the tree's ratio.
            if size > 0 && paned.is_position_set() {
                *ratio = f64::from(paned.position()) / f64::from(size);
            }
        }
        panes.layout.borrow_mut().set_ratios(&ratios);
    }

    pub(crate) fn focus_pane(&self, id: PaneId) {
        let Some(panes) = self.panes() else {
            return;
        };
        let changed = {
            let mut layout = panes.layout.borrow_mut();
            let before = layout.active();
            layout.focus(id) && before != id
        };
        if changed {
            self.mark_active_pane();
            self.roster_view().set_home_selected(self.showing_home());
            crate::chat_window::notify_open_rooms_changed(self);
        }
    }

    pub(crate) fn cycle_pane(&self, back: bool) {
        let Some(panes) = self.panes() else {
            return;
        };
        let target = {
            let layout = panes.layout.borrow();
            if back {
                layout.previous_pane(layout.active())
            } else {
                layout.next_pane(layout.active())
            }
        };
        self.focus_pane(target);
        self.enter_active_pane();
    }

    fn enter_active_pane(&self) {
        let Some(parts) = self.active_pane() else {
            return;
        };
        match crate::chat_window::chat_view_in(&parts.view).filter(|_| !parts.covers_tabs()) {
            Some(chat) => chat.focus_composer(),
            None => {
                parts.overview.child_focus(gtk::DirectionType::TabForward);
            }
        }
    }

    pub(super) fn mark_active_pane(&self) {
        let Some(active) = self.active_pane() else {
            return;
        };
        let split = self.pane_count() > 1;
        let strip = super::strip_names_rooms(crate::settings::chat_navigation());
        for parts in self.all_panes() {
            let is_active = parts.id == active.id;
            parts
                .view
                .set_shortcuts(super::pane_shortcuts(is_active, strip));
            parts.overview.set_class(pane::ACTIVE, is_active && split);
            if split {
                parts
                    .overview
                    .add_css_class(crate::support::regions::REGION);
            } else {
                parts
                    .overview
                    .remove_css_class(crate::support::regions::REGION);
            }
        }
        self.refresh_pane_actions();
    }

    pub(crate) fn split_with_page(&self, from: PaneId, page: &adw::TabPage, side: Side) {
        let Some(source) = self.pane_parts(from) else {
            return;
        };
        let Some(target) = self.add_pane(from, side) else {
            return;
        };
        // Moving a tab to a pane doesn't count as selecting another tab.
        crate::support::generation::select_for_open(|| {
            source.view.transfer_page(page, &target.view, 0);
            target.view.set_selected_page(page);
        });
        self.focus_pane(target.id);
        self.enter_active_pane();
    }

    fn add_pane(&self, from: PaneId, side: Side) -> Option<Rc<PaneParts>> {
        let panes = self.panes()?;
        // The tree changes shape, so read the divider positions first.
        Self::read_ratios(&panes);
        let id = panes.layout.borrow_mut().split_to(from, side)?;
        let parts = self.build_pane(id);
        panes.parts.borrow_mut().insert(id, parts.clone());
        self.place_panes();
        self.mark_active_pane();
        Some(parts)
    }

    /// Closes pane `id` and moves its tabs to the pane that gets the focus, so no conversation
    /// closes. The last pane doesn't close.
    pub(crate) fn close_pane(&self, id: PaneId) {
        let Some(panes) = self.panes() else {
            return;
        };
        Self::read_ratios(&panes);
        if panes.layout.borrow_mut().close(id).is_none() {
            return;
        }
        let Some(gone) = panes.parts.borrow_mut().remove(&id) else {
            return;
        };
        let Some(target) = self.active_pane() else {
            return;
        };
        let moving: Vec<adw::TabPage> = (0..gone.view.n_pages())
            .map(|index| gone.view.nth_page(index))
            .collect();
        for page in &moving {
            let at = if page.is_pinned() {
                target.view.n_pinned_pages()
            } else {
                target.view.n_pages()
            };
            crate::support::generation::select_for_open(|| {
                gone.view.transfer_page(page, &target.view, at);
            });
        }
        let home_was_here = self.take_home_from(&gone.stack);
        self.place_panes();
        if home_was_here {
            self.put_home_in(&target.stack);
        }
        self.mark_active_pane();
        self.roster_view().set_home_selected(self.showing_home());
        crate::chat_window::notify_open_rooms_changed(self);
    }

    pub(crate) fn move_page_to(&self, from: PaneId, page: &adw::TabPage, side: Side) -> bool {
        let neighbor = self
            .panes()
            .and_then(|panes| panes.layout.borrow().neighbor(from, side));
        let (Some(source), Some(target)) = (
            self.pane_parts(from),
            neighbor.and_then(|id| self.pane_parts(id)),
        ) else {
            return false;
        };
        crate::support::generation::select_for_open(|| {
            source
                .view
                .transfer_page(page, &target.view, target.view.n_pages());
            target.view.set_selected_page(page);
        });
        self.focus_pane(target.id);
        // The pane can show Home over its tabs, so the moved tab must show.
        self.show_tabs();
        true
    }

    /// A pane whose tab is in a drag waits for the drop.
    pub(super) fn settle_panes_later(&self) {
        glib::idle_add_local_once(weak!(self as window, move || window.settle_panes()));
    }

    fn settle_panes(&self) {
        for parts in self.all_panes() {
            if self.pane_count() < 2 {
                break;
            }
            if parts.view.n_pages() > 0 {
                continue;
            }
            if let Some(page) = parts.page_in_drag() {
                self.settle_after_drop(&page);
                continue;
            }
            self.close_pane(parts.id);
        }
        // Two panes emptied in one turn leave an empty survivor, which acts as the last pane.
        if let [last] = &self.all_panes()[..] {
            if last.view.n_pages() == 0 {
                self.pane_pages_changed(last.id, &last.view);
            }
        }
    }

    pub(super) fn settle_after_drop(&self, page: &adw::TabPage) {
        let Some(frame) = page.child().parent() else {
            return;
        };
        let handler: Rc<RefCell<Option<glib::SignalHandlerId>>> = Rc::default();
        let held = handler.clone();
        let id = frame.connect_notify_local(
            Some("parent"),
            weak!(self as window, move |frame, _| {
                if let Some(id) = held.take() {
                    frame.disconnect(id);
                }
                window.settle_panes_later();
            }),
        );
        handler.replace(Some(id));
    }

    pub(super) fn drop_panes(&self) {
        self.imp().pane_plan.replace(None);
        let Some(panes) = self.imp().panes.take() else {
            return;
        };
        for paned in panes.dividers.take() {
            paned.set_start_child(None::<&gtk::Widget>);
            paned.set_end_child(None::<&gtk::Widget>);
        }
        panes.holder.set_child(None::<&gtk::Widget>);
        panes.parts.borrow_mut().clear();
    }

    pub(crate) fn plan_panes(&self, plan: Layout) {
        if self.panes().is_none() && plan.panes().len() > 1 {
            self.imp().pane_plan.replace(Some(plan));
        }
    }

    pub(crate) fn finish_pane_plan(&self) {
        let Some(plan) = self.imp().pane_plan.take() else {
            return;
        };
        self.focus_pane(plan.active());
        self.settle_panes_later();
    }

    pub(crate) fn planned_pane(&self, entry: &str) -> Option<Rc<PaneParts>> {
        let id = self.imp().pane_plan.borrow().as_ref()?.pane_of(entry)?;
        self.pane_parts(id)
    }

    pub(crate) fn pane_for_entry(&self, entry: &str) -> Option<Rc<PaneParts>> {
        self.ensure_panes();
        let holding = self.all_panes().into_iter().find(|parts| {
            crate::chat_window::open_record_entries_in(&parts.view)
                .iter()
                .any(|held| held == entry)
        });
        holding
            .or_else(|| self.planned_pane(entry))
            .or_else(|| self.active_pane())
    }
}

fn build_node(
    node: &Node,
    parts: &HashMap<PaneId, Rc<PaneParts>>,
    dividers: &mut Vec<gtk::Paned>,
) -> Option<gtk::Widget> {
    match node {
        Node::Leaf(pane) => parts
            .get(&pane.id)
            .map(|parts| parts.overview.clone().upcast()),
        Node::Split {
            direction,
            ratio,
            first,
            second,
        } => {
            let orientation = match direction {
                Direction::Row => gtk::Orientation::Horizontal,
                Direction::Column => gtk::Orientation::Vertical,
            };
            let paned = gtk::Paned::new(orientation);
            paned.set_shrink_start_child(false);
            paned.set_shrink_end_child(false);
            dividers.push(paned.clone());
            paned.set_start_child(build_node(first, parts, dividers).as_ref());
            paned.set_end_child(build_node(second, parts, dividers).as_ref());
            place_divider_when_sized(&paned, *ratio);
            Some(paned.upcast())
        }
    }
}

fn place_divider_when_sized(paned: &gtk::Paned, ratio: f64) {
    paned.add_tick_callback(move |paned, _| {
        let size = match paned.orientation() {
            gtk::Orientation::Horizontal => paned.width(),
            _ => paned.height(),
        };
        if size <= 0 {
            return glib::ControlFlow::Continue;
        }
        paned.set_position(divider_position(size, ratio));
        glib::ControlFlow::Break
    });
}

pub(super) fn divider_position(size: i32, ratio: f64) -> i32 {
    let ratio = super::panes::clamp_ratio(ratio);
    // A window size fits an f64 exactly, and the product is in range.
    #[expect(clippy::cast_possible_truncation, reason = "bounded by size")]
    let position = (f64::from(size) * ratio).round() as i32;
    position.clamp(0, size.max(0))
}
