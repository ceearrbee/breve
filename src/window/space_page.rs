//! A space's page in the docked pane, beside Home and above the tabs, which stay open. One page
//! serves the window, and a click on another space shows that space on it.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::home_page::{HOME, TABS};
use super::MatrixClientWindow;
use crate::models::RoomObject;
use crate::roster::space_view::SpaceView;
use crate::roster::RosterView;

pub(super) const SPACE: &str = "space";

impl MatrixClientWindow {
    pub(crate) fn show_space_page(
        &self,
        roster: &RosterView,
        space: &RoomObject,
        parents: Vec<(String, String)>,
    ) {
        let page = self.ensure_space_page(roster);
        page.show_space(space, parents);
        self.ensure_tab_view();
        if let Some(parts) = self.active_pane() {
            put_in(&page, &parts.stack);
        }
        self.show_page(SPACE);
        self.after_page_change(false);
    }

    fn ensure_space_page(&self, roster: &RosterView) -> SpaceView {
        let built = self.imp().space_page.borrow().clone();
        if let Some(page) = built {
            return page;
        }
        let page = SpaceView::default();
        page.set_roster(roster);
        self.imp().space_page.replace(Some(page.clone()));
        page
    }

    pub(super) fn space_page_title(&self) -> Option<String> {
        let page = self.imp().space_page.borrow().clone()?;
        page.shown_space_name()
    }

    pub(crate) fn covering_tabs(&self) -> bool {
        self.active_pane().is_some_and(|parts| parts.covers_tabs())
    }

    pub(crate) fn showing_space_page(&self) -> bool {
        self.active_pane()
            .is_some_and(|parts| parts.stack.visible_child_name().as_deref() == Some(SPACE))
    }

    /// The page's space was removed, or the user left its filter. The tabs show again, otherwise
    /// Home, otherwise the pane folds away.
    pub(crate) fn leave_space_page(&self, space_id: &str) {
        let page = self.imp().space_page.borrow().clone();
        let Some(page) = page else {
            return;
        };
        if page.shown_space_id().as_deref() != Some(space_id) {
            return;
        }
        let was_shown = self.showing_space_page();
        if let Some(stack) = page.parent().and_downcast::<gtk::Stack>() {
            if stack.visible_child_name().as_deref() == Some(SPACE) {
                stack.set_visible_child_name(TABS);
            }
            stack.remove(&page);
        }
        self.imp().space_page.replace(None);
        if was_shown && !self.has_docked_tabs() {
            if self.built_home().is_some() {
                self.select_home();
            } else {
                self.collapse_embedded_panel();
            }
        }
        // The stack already shows the tabs and each pane's bar and strip update here.
        self.after_page_change(false);
    }
}

impl MatrixClientWindow {
    /// Runs at sign-out. The page holds that account's rooms.
    pub(super) fn drop_space_page(&self) {
        let page = self.imp().space_page.take();
        if let Some(page) = page {
            if let Some(stack) = page.parent().and_downcast::<gtk::Stack>() {
                if stack.visible_child_name().as_deref() == Some(SPACE) {
                    stack.set_visible_child_name(TABS);
                }
                stack.remove(&page);
            }
        }
    }
}

// One page serves every pane and is removed from the stack that held it.
fn put_in(page: &SpaceView, stack: &gtk::Stack) {
    if page.parent().as_ref() == Some(stack.upcast_ref()) {
        return;
    }
    if let Some(held) = page.parent().and_downcast::<gtk::Stack>() {
        if held.visible_child_name().as_deref() == Some(SPACE) {
            held.set_visible_child_name(if held.child_by_name(HOME).is_some() {
                HOME
            } else {
                TABS
            });
        }
        held.remove(page);
    }
    stack.add_named(page, Some(SPACE));
}
