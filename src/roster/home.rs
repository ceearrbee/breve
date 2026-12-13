//! The icon strip button that shows the Home page (`crate::window::home_page`). Home fills the
//! docked pane with no conversation docked, and the button and Alt+Home open it over one.

use super::*;
use crate::support::widgets::SetClass;

impl RosterView {
    pub(super) fn connect_home_launcher(&self) {
        let imp = self.imp();

        // A plain button with a `.selected` class, not a radio toggle. A second
        // click goes back to Home over a docked room.
        imp.home_button
            .connect_clicked(weak!(self as this, move |_| {
                if let Some(window) = this.window() {
                    window.select_home();
                }
            }));

        self.apply_home_visibility(crate::settings::layout_toggles());

        crate::support::widgets::settings_listener_for(
            self,
            "roster-layout",
            crate::settings::LAYOUT_KEYS,
            weak!(self as this, move |keys| {
                // Only the keys it listens for. A preset writes twelve keys at once, and three
                // of them reach this listener.
                let updates = crate::settings::roster_updates(keys);
                if updates.home_visibility {
                    this.apply_home_visibility(crate::settings::layout_toggles());
                }
                if updates.chat_nav {
                    this.imp().refresh_chat_nav_class();
                }
                if updates.layout {
                    this.apply_layout_if_changed();
                }
            }),
        );
    }

    /// Gives Home the roster and a way to open a conversation. Called when the window builds
    /// Home.
    pub(crate) fn setup_home_view(&self, home: &crate::home::HomeView) {
        let imp = self.imp();
        if let Some(roster) = imp.roster.get() {
            home.set_roster(roster);
        }
        // The child sets resolve asynchronously. Home reads the cache on each pass.
        // A snapshot would go stale.
        home.set_space_children_source(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or_default]
            move || {
                let children = this.imp().space.children.borrow();
                children.clone()
            }
        ));

        home.set_client_source(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or_default]
            move || this.imp().client.borrow().clone()
        ));

        // The full unread list is the Unread filter of the buddy list.
        home.connect_show_all_unread(weak!(self as this, move || this
            .imp()
            .unread_button
            .set_active(true)));
        home.connect_room_activated(weak!(self as this, move |room| {
            if let Some(cb) = this.imp().on_room_activated.borrow().as_ref() {
                cb(room);
            };
        }));
    }

    /// Called when an icon strip tile asks for the room list. The strip switches for the
    /// whole window.
    pub(super) fn leave_home(&self) {
        if let Some(window) = self.window() {
            window.leave_home();
        }
    }

    /// Only for a window that has a Home. The window owns Home, and a retired Home is no
    /// longer fed.
    pub(super) fn refresh_home(&self) {
        if let Some(home) = self.built_home() {
            home.refresh();
        }
    }

    /// `None` for a window that did not build one. The Home can be out of sight.
    pub(crate) fn built_home(&self) -> Option<crate::home::HomeView> {
        self.window().and_then(|window| window.built_home())
    }

    fn apply_layout_if_changed(&self) {
        let imp = self.imp();
        let layout = crate::settings::roster_layout();
        if imp.applied_layout.get() == layout {
            return;
        }
        imp.applied_layout.set(layout);
        if let Some(roster) = imp.roster.get() {
            imp.apply_roster_layout(layout, roster);
        }
    }

    // Follows `home-surface`. With no conversation docked, Home fills the pane immediately.
    fn apply_home_visibility(&self, toggles: crate::domain::layout::Toggles) {
        self.imp().home_button.set_visible(toggles.home_surface);
        let Some(window) = self.window() else {
            return;
        };
        if !toggles.home_surface {
            window.retire_home();
        } else if !window.has_docked_tabs() {
            window.select_home();
        } else {
            window.ensure_home();
        }
    }

    /// While Home is on screen, a spaces rebuild leaves the icon strip unchanged.
    pub(super) fn showing_home(&self) -> bool {
        self.window().is_some_and(|window| window.showing_home())
    }

    pub(super) fn window(&self) -> Option<crate::window::MatrixClientWindow> {
        self.root()
            .and_downcast::<gtk::Window>()
            .and_downcast::<crate::window::MatrixClientWindow>()
    }

    /// Driven by the window's tab selection.
    pub(crate) fn set_home_selected(&self, selected: bool) {
        let button = self.imp().home_button.get();
        button.set_class("selected", selected);
    }
}
