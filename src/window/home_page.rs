//! Home is a page of the docked pane beside the tab view, not a tab. It shows when no
//! conversation is docked, and the user can open it at any time. The tabs stay underneath.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::MatrixClientWindow;
use crate::home::HomeView;

pub(super) const TABS: &str = "tabs";
pub(super) const HOME: &str = "home";

impl MatrixClientWindow {
    pub(crate) fn ensure_home(&self) -> HomeView {
        let built = self.imp().home.borrow().clone();
        if let Some(home) = built {
            return home;
        }
        self.ensure_tab_view();
        let home = HomeView::default();
        self.imp().roster_view.get().setup_home_view(&home);
        if let Some(app) = self
            .application()
            .and_downcast::<crate::application::MatrixClientApplication>()
        {
            home.set_mention_log(&app.mention_log());
        }
        self.imp().home.replace(Some(home.clone()));
        if let Some(parts) = self.active_pane() {
            self.put_home_in(&parts.stack);
        }
        home
    }

    pub(crate) fn built_home(&self) -> Option<HomeView> {
        self.imp().home.borrow().clone()
    }

    /// One Home serves every pane and is removed from the stack that held it.
    pub(super) fn put_home_in(&self, stack: &gtk::Stack) {
        let Some(home) = self.imp().home.borrow().clone() else {
            return;
        };
        if home.parent().as_ref() == Some(stack.upcast_ref()) {
            return;
        }
        if let Some(held) = home.parent().and_downcast::<gtk::Stack>() {
            self.take_home_from(&held);
        }
        stack.add_named(&home, Some(HOME));
    }

    pub(super) fn take_home_from(&self, stack: &gtk::Stack) -> bool {
        let Some(home) = self.imp().home.borrow().clone() else {
            return false;
        };
        if home.parent().as_ref() != Some(stack.upcast_ref()) {
            return false;
        }
        if stack.visible_child_name().as_deref() == Some(HOME) {
            stack.set_visible_child_name(TABS);
        }
        stack.remove(&home);
        true
    }

    pub(crate) fn select_home(&self) {
        self.ensure_home();
        if let Some(parts) = self.active_pane() {
            self.put_home_in(&parts.stack);
        }
        self.show_page(HOME);
    }

    pub(crate) fn show_tabs(&self) {
        self.show_page(TABS);
    }

    /// With no conversation docked, the buddy list fills the window.
    pub(crate) fn leave_home(&self) {
        if !self.showing_home() {
            return;
        }
        if self.has_docked_tabs() {
            self.show_tabs();
        } else {
            self.retire_home();
        }
    }

    /// With no conversation docked, the panes are hidden too.
    pub(crate) fn retire_home(&self) {
        if self.imp().home.borrow().is_none() {
            return;
        }
        for parts in self.all_panes() {
            self.take_home_from(&parts.stack);
        }
        self.imp().home.replace(None);
        self.after_page_change(false);
        if !self.has_docked_tabs() {
            self.collapse_embedded_panel();
        }
    }

    /// A docked room holds its session's client and must not outlive a logout.
    pub fn close_session_pages(&self) {
        let views = self.tab_views();
        if views.is_empty() {
            return;
        }
        self.imp().closing_session.set(true);
        for view in views {
            let pages: Vec<_> = (0..view.n_pages())
                .map(|index| view.nth_page(index))
                .collect();
            for page in pages {
                view.set_page_pinned(&page, false);
                crate::chat_window::close_page_now(&view, &page);
            }
        }
        self.imp().closing_session.set(false);
        self.drop_space_page();
        self.retire_home();
        self.collapse_embedded_panel();
    }

    pub fn showing_home(&self) -> bool {
        self.active_pane()
            .is_some_and(|parts| parts.is_showing_home())
    }

    pub(crate) fn home_view(&self) -> Option<HomeView> {
        if !self.showing_home() {
            return None;
        }
        self.imp().home.borrow().clone()
    }

    pub(super) fn show_page(&self, name: &str) {
        let Some(parts) = self.active_pane() else {
            return;
        };
        if parts.stack.visible_child_name().as_deref() == Some(name) {
            return;
        }
        if parts.stack.child_by_name(name).is_none() {
            return;
        }
        parts.stack.set_visible_child_name(name);
        self.after_page_change(name == HOME);
    }

    pub(super) fn after_page_change(&self, home: bool) {
        self.roster_view().set_home_selected(home);
        let space = self.space_page_title();
        for parts in self.all_panes() {
            if let Some(header) = &parts.header {
                let cover = if parts.is_showing_home() {
                    Some(gettextrs::gettext("Home"))
                } else if parts.covers_tabs() {
                    space.clone()
                } else {
                    None
                };
                header.set_cover(cover);
            }
        }
        self.refresh_strip();
        crate::chat_window::notify_open_rooms_changed(self);
    }
}

/// What Alt+Home says when there's no Home to show: Home belongs to the Home layout.
// The button opens Settings at Layout.
pub(super) fn home_missing_notice(home_layout: bool) -> Option<adw::Toast> {
    (!home_layout).then(|| {
        adw::Toast::builder()
            .title(gettextrs::gettext(
                "Home is part of the Home layout. Choose that layout in Settings.",
            ))
            .button_label(gettextrs::gettext("Choose Layout…"))
            .action_name("app.choose-layout")
            .build()
    })
}

#[cfg(test)]
mod notice_tests {
    use super::home_missing_notice;

    #[test]
    fn alt_home_notice_outside_layout() {
        skip_without_gtk!();
        let toast = home_missing_notice(false).expect("a notice outside the Home layout");
        assert!(toast
            .title()
            .is_some_and(|title| title.contains("Home layout")));
        assert_eq!(toast.action_name().as_deref(), Some("app.choose-layout"));
        assert!(toast.button_label().is_some());
        assert!(home_missing_notice(true).is_none());
    }
}
