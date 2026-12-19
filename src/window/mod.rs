use adw::subclass::prelude::*;
use gtk::gio;
use gtk::prelude::*;

use crate::roster::RosterView;
use crate::shell::login::LoginView;

/// Window width, in sp, below which "adapt to window size" collapses the buddy list to the icon
/// strip. It is the buddy list (340) plus the chat minimum (480).
pub(crate) const NARROW_WIDTH: i32 = 820;

mod imp {
    use std::cell::RefCell;

    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/ceearrbee/Breve/window.ui")]
    pub struct MatrixClientWindow {
        #[template_child]
        pub onboarding_overlay: TemplateChild<gtk::Overlay>,
        #[template_child]
        pub stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub main_menu_button: TemplateChild<gtk::MenuButton>,
        /// Menus of the pages before a session. The visible page's menu owns F10.
        #[template_child]
        pub loading_menu_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub restore_menu_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub login_menu_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub login_view: TemplateChild<LoginView>,
        #[template_child]
        pub restore_failed_page: TemplateChild<adw::StatusPage>,
        #[template_child]
        pub restore_keyring_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub loading_page: TemplateChild<adw::StatusPage>,
        #[template_child]
        pub loading_slow: TemplateChild<gtk::Box>,
        /// The text of that notice, which a screen reader announces when the notice appears.
        #[template_child]
        pub loading_slow_label: TemplateChild<gtk::Label>,
        pub(super) slow_watch: std::cell::Cell<u32>,
        #[template_child]
        pub roster_view: TemplateChild<RosterView>,
        #[template_child]
        pub session_split: TemplateChild<gtk::Paned>,
        #[template_child]
        pub session_toasts: TemplateChild<adw::ToastOverlay>,
        #[template_child]
        pub session_toolbar: TemplateChild<adw::ToolbarView>,
        #[template_child]
        pub session_header: TemplateChild<adw::HeaderBar>,
        pub(crate) connection_chip: std::cell::RefCell<Option<gtk::Box>>,
        /// The way back to a buddy list that is off screen. A `Gtk.Paned` draws no divider for a
        /// zero-size child. This button and Ctrl+Shift+B are the only ways.
        #[template_child]
        pub show_roster_button: TemplateChild<gtk::Button>,
        /// Built on first use. Home is a page of a pane (`home_page.rs`).
        pub(crate) panes: RefCell<Option<std::rc::Rc<super::split::Panes>>>,
        pub(crate) pane_plan: RefCell<Option<super::panes::Layout>>,
        pub(crate) drop_intent:
            std::cell::Cell<Option<(super::panes::PaneId, Option<super::panes::Side>)>>,
        pub(crate) home: RefCell<Option<crate::home::HomeView>>,
        pub(crate) space_page: RefCell<Option<crate::roster::space_view::SpaceView>>,
        /// True while a logout empties the pane. Home stays out of the pane then.
        pub(crate) closing_session: std::cell::Cell<bool>,
        /// True while the snap moves the divider, which keeps it from reading as a drag.
        pub(crate) snapping: std::cell::Cell<bool>,
        pub close_keys: RefCell<Option<gtk::EventControllerKey>>,
        pub narrow: std::cell::Cell<bool>,
        /// Read by the debounced write to `roster-width`, not captured on each frame.
        pub(crate) pending_roster_width: std::cell::Cell<i32>,
        /// True while the stage stops under the pointer, with no glide.
        pub(crate) drag_landing: std::cell::Cell<Option<i32>>,
        /// A pointer is down in the session split. Only then can the avatars go below their minimum
        /// width, which lets a drag take them past the icon strip.
        pub(crate) pointer_down: std::cell::Cell<bool>,
        pub(crate) split_collapse_wired: std::cell::Cell<bool>,
        pub(crate) collapse_animation: std::cell::RefCell<Option<adw::TimedAnimation>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MatrixClientWindow {
        const NAME: &'static str = "MatrixClientWindow";
        type Type = super::MatrixClientWindow;
        type ParentType = adw::ApplicationWindow;

        fn class_init(klass: &mut Self::Class) {
            LoginView::ensure_type();
            RosterView::ensure_type();
            klass.bind_template();
            klass.install_action("win.toggle-sidebar", None, |window, _, _| {
                window.roster_view().toggle_list_collapse();
            });
            // Home isn't a tab, so no tab accelerator reaches it. This action is the keyboard way
            // to it.
            klass.install_action("win.show-home", None, |window, _, _| {
                let home_layout = crate::settings::layout_toggles().home_surface;
                match super::home_page::home_missing_notice(home_layout) {
                    Some(notice) => window.imp().session_toasts.add_toast(notice),
                    None => window.select_home(),
                }
            });
            klass.install_action("win.focus-composer", None, |window, _, _| {
                if let Some(tab) = window.selected_tab() {
                    tab.focus_composer_when_ready();
                }
            });
            klass.install_action("win.next-region", None, |window, _, _| {
                if !crate::onboarding::card::enter_on(window.upcast_ref()) {
                    crate::support::regions::cycle(window.upcast_ref(), false);
                }
            });
            klass.install_action("win.previous-region", None, |window, _, _| {
                crate::support::regions::cycle(window.upcast_ref(), true);
            });
            klass.install_action("win.split-right", None, |window, _, _| {
                window.split_active(super::panes::Side::Right);
            });
            klass.install_action("win.split-below", None, |window, _, _| {
                window.split_active(super::panes::Side::Down);
            });
            klass.install_action("win.close-pane", None, |window, _, _| {
                if let Some(parts) = window.active_pane() {
                    window.close_pane(parts.id);
                }
            });
            klass.install_action("win.next-pane", None, |window, _, _| {
                window.cycle_pane(false);
            });
            klass.install_action("win.previous-pane", None, |window, _, _| {
                window.cycle_pane(true);
            });
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for MatrixClientWindow {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_title(Some(&crate::profile::shown_name()));
            crate::appearance::install_app_zoom(&*self.obj());
            self.obj().install_narrow_breakpoint();
            self.obj().sync_primary_menu();
            self.obj().route_switch_keys();
            self.obj().offer_the_icon_dock();
            self.obj().follow_sides();
            update_menu::follow_updates(&self.main_menu_button);
            // The chip sits in the bar over the whole session and shows with a collapsed buddy list
            // too.
            let chip = crate::shell::connection::chip();
            self.session_header.pack_end(&chip);
            self.connection_chip.replace(Some(chip));
        }

        fn dispose(&self) {
            if let Some(animation) = self.collapse_animation.take() {
                adw::prelude::AnimationExt::pause(&animation);
            }
            self.pane_plan.replace(None);
            drop(self.panes.take());
            drop(self.home.take());
            drop(self.space_page.take());
        }
    }
    impl WidgetImpl for MatrixClientWindow {}
    impl WindowImpl for MatrixClientWindow {}
    impl ApplicationWindowImpl for MatrixClientWindow {}
    impl AdwApplicationWindowImpl for MatrixClientWindow {}
}

mod chrome;
mod collapse;
mod dock;
mod home_page;
pub(crate) mod panes;
mod sides;
mod slow_start;
mod space_page;
mod split;
mod update_menu;
#[cfg(test)]
pub(crate) use update_menu::show_update_on;
pub(crate) use update_menu::{follow_updates, main_menu_seen, main_menu_toured};

glib::wrapper! {
    pub struct MatrixClientWindow(ObjectSubclass<imp::MatrixClientWindow>)
        @extends gtk::Widget, gtk::Window, gtk::ApplicationWindow, adw::ApplicationWindow,
        @implements gio::ActionGroup, gio::ActionMap, gtk::Accessible, gtk::Buildable,
            gtk::ConstraintTarget, gtk::Native, gtk::Root, gtk::ShortcutManager;
}

impl MatrixClientWindow {
    pub fn new(app: &impl IsA<gtk::Application>) -> Self {
        let window: Self = glib::Object::builder().property("application", app).build();
        crate::settings::bind_window_state(&window);
        window
    }

    /// Returns `None` before the panes exist. Onboarding must not build them.
    pub(crate) fn existing_tab_view(&self) -> Option<adw::TabView> {
        self.active_pane().map(|parts| parts.view.clone())
    }

    fn refresh_strip(&self) {
        let navigation = crate::settings::chat_navigation();
        for parts in self.all_panes() {
            let rooms = crate::chat_window::tab_count_in(&parts.view);
            parts
                .bar
                .set_visible(bar_visible(navigation, rooms, parts.covers_tabs()));
        }
    }

    // When no tab strip with two or more tabs is visible, Ctrl+Tab steps through the buddy list.
    // Otherwise the key goes on to libadwaita's tab handling.
    fn route_switch_keys(&self) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, keyval, _, state| {
                let Some(forward) = switch_key(keyval, state) else {
                    return glib::Propagation::Proceed;
                };
                if adw::prelude::AdwApplicationWindowExt::visible_dialog(&window).is_some() {
                    return glib::Propagation::Proceed;
                }
                let strip = strip_names_rooms(crate::settings::chat_navigation());
                let tabs = window.active_pane().map_or(0, |parts| {
                    u32::try_from(crate::chat_window::tab_count_in(&parts.view)).unwrap_or(u32::MAX)
                });
                if tab_key_target(strip, tabs, window.covering_tabs()) == TabKeys::Tabs {
                    return glib::Propagation::Proceed;
                }
                window.roster_view().cycle_conversation(forward);
                glib::Propagation::Stop
            }
        ));
        self.add_controller(keys);
    }

    pub(crate) fn embedded_chat(&self) -> Option<crate::chat::ChatView> {
        if self.covering_tabs() {
            return None;
        }
        self.existing_tab_view()
            .as_ref()
            .and_then(crate::chat_window::chat_view_in)
    }

    pub(crate) fn onboarding_overlay(&self) -> gtk::Overlay {
        self.imp().onboarding_overlay.get()
    }

    pub(crate) fn main_menu_button(&self) -> gtk::MenuButton {
        self.imp().main_menu_button.get()
    }

    pub fn login_view(&self) -> LoginView {
        self.imp().login_view.get()
    }

    pub fn roster_view(&self) -> RosterView {
        self.imp().roster_view.get()
    }

    /// Shows a toast for a failure with no view of its own, such as a join from a URL, an incoming
    /// verification or an application request.
    pub(crate) fn toast(&self, message: &str) {
        self.imp()
            .session_toasts
            .add_toast(crate::support::widgets::plain_toast(message));
    }

    pub fn show_loading(&self) {
        let imp = self.imp();
        imp.loading_page.set_title(&gettextrs::gettext("Breve"));
        imp.loading_page
            .set_description(Some(&gettextrs::gettext("Starting…")));
        imp.stack.set_visible_child_name("loading");
        self.watch_slow_start();
    }

    pub(crate) fn show_opening_session(&self) {
        let imp = self.imp();
        imp.loading_page
            .set_title(&gettextrs::gettext("Opening Your Session"));
        imp.loading_page.set_description(Some(&gettextrs::gettext(
            "Loading messages stored on this device.",
        )));
        imp.stack.set_visible_child_name("loading");
    }

    pub fn show_login(&self) {
        // Open with an empty password field, also after a sign-out or an expired session.
        self.imp().login_view.clear_password();
        self.imp().stack.set_visible_child_name("login");
    }

    /// Reports that the saved session didn't open, and why. A new sign-in can delete the session,
    /// so the login form is one step away rather than the first thing shown.
    /// `keyring` offers the steps to set up a keyring.
    pub(crate) fn show_restore_failed(&self, reason: &str, keyring: bool) {
        let imp = self.imp();
        imp.restore_failed_page.set_description(Some(reason));
        imp.restore_keyring_button.set_visible(keyring);
        imp.stack.set_visible_child_name("restore-failed");
    }

    /// `reopening` is the count of conversations the replay will open. The replay opens one per
    /// main-loop turn, which means none is open yet.
    pub fn show_session(&self, reopening: usize) {
        self.imp().stack.set_visible_child_name("session");
        if !crate::settings::layout_toggles().home_surface {
            return;
        }
        // The pane is built first. Home is added only for a session that opens on Home.
        let view = self.ensure_tab_view();
        let rooms = reopening.max(self.open_room_ids().len());
        match initial_page(crate::settings::layout_toggles().land_on_home, rooms) {
            InitialPage::Home => self.select_home(),
            InitialPage::LastRoom => {
                if view.n_pages() > 0 {
                    crate::support::generation::select_for_open(|| {
                        view.set_selected_page(&view.nth_page(view.n_pages() - 1));
                    });
                }
            }
        }
    }

    /// The first call builds the panes. A tab for the room in any window is brought to the front,
    /// and no second tab opens.
    pub(crate) fn open_room_embedded(
        &self,
        room: &crate::models::RoomObject,
        raise: crate::chat_window::Raise,
    ) {
        if crate::chat_window::raise_held(&self.app_windows(), &room.room_id(), None, raise) {
            return;
        }
        let Some(parts) = self.pane_for_entry(&room.room_id()) else {
            return;
        };
        crate::chat_window::add_or_focus_in(&parts.view, room, raise);
        self.after_docked_open(parts.id, raise);
    }

    pub(crate) fn open_thread_embedded(
        &self,
        room: &crate::models::RoomObject,
        root_id: matrix_sdk::ruma::OwnedEventId,
        raise: crate::chat_window::Raise,
    ) {
        let held_room = room.room_id();
        if crate::chat_window::raise_held(
            &self.app_windows(),
            &held_room,
            Some(root_id.as_str()),
            raise,
        ) {
            return;
        }
        let entry = crate::application::encode_tab(&held_room, Some(root_id.as_str()), 0);
        let Some(parts) = self.pane_for_entry(&entry) else {
            return;
        };
        crate::chat_window::open_thread_in(&parts.view, room, root_id, raise);
        self.after_docked_open(parts.id, raise);
    }

    /// Doesn't look for an existing tab of the room. A second view is requested on purpose.
    pub(crate) fn add_view_embedded(
        &self,
        room: &crate::models::RoomObject,
        thread: Option<matrix_sdk::ruma::OwnedEventId>,
        number: u32,
        raise: crate::chat_window::Raise,
    ) {
        let entry = crate::application::encode_tab(
            &room.room_id(),
            thread.as_deref().map(matrix_sdk::ruma::EventId::as_str),
            number,
        );
        let Some(parts) = self.pane_for_entry(&entry) else {
            return;
        };
        crate::chat_window::add_view_in(&parts.view, room, thread, number, raise);
        self.after_docked_open(parts.id, raise);
    }

    pub(crate) fn raise_docked(&self, tab: &crate::room_tab::RoomTab) {
        let Some(parts) = self
            .all_panes()
            .into_iter()
            .find(|parts| crate::chat_window::select_tab_in(&parts.view, tab))
        else {
            return;
        };
        self.after_docked_open(parts.id, crate::chat_window::Raise::Now);
    }

    fn after_docked_open(&self, id: panes::PaneId, raise: crate::chat_window::Raise) {
        if raise == crate::chat_window::Raise::Now {
            self.focus_pane(id);
            self.show_tabs();
        }
    }

    fn app_windows(&self) -> Vec<gtk::Window> {
        self.application()
            .map(|app| app.windows())
            .unwrap_or_default()
    }

    pub(crate) fn has_docked_tabs(&self) -> bool {
        self.tab_views()
            .iter()
            .any(|view| crate::chat_window::tab_count_in(view) > 0)
    }

    pub fn open_room_ids(&self) -> Vec<String> {
        self.tab_views()
            .iter()
            .flat_map(crate::chat_window::open_room_ids_in)
            .collect()
    }

    pub fn open_record_entries(&self) -> Vec<String> {
        self.tab_views()
            .iter()
            .flat_map(crate::chat_window::open_record_entries_in)
            .collect()
    }

    pub fn retry_decryption(&self) {
        for view in self.tab_views() {
            crate::chat_window::retry_decryption_in(&view);
        }
    }

    pub fn retry_media(&self) {
        for view in self.tab_views() {
            crate::chat_window::retry_media_in(&view);
        }
    }

    pub fn selected_room_id(&self) -> Option<String> {
        self.selected_tab()
            .map(|tab| tab.room_id())
            .filter(|id| !id.is_empty())
    }

    pub(crate) fn selected_tab(&self) -> Option<crate::room_tab::RoomTab> {
        if self.covering_tabs() {
            return None;
        }
        self.existing_tab_view()
            .as_ref()
            .and_then(adw::TabView::selected_page)
            .and_then(|page| page.child().downcast::<crate::room_tab::RoomTab>().ok())
    }

    /// Does nothing while Home is in a pane.
    pub fn collapse_embedded_panel(&self) {
        let imp = self.imp();
        if imp.panes.borrow().is_none() || imp.home.borrow().is_some() {
            return;
        }
        self.undock_pane();
        // The collapse stays available with no pane. The icon strip has the actions and an
        // avatar for each conversation. A window with no buddy list and no conversation would
        // be empty, so the stage past the icon strip is removed.
        imp.roster_view.set_list_collapse_available(true);
        if imp.roster_view.collapse() == crate::domain::layout::Collapse::Away {
            imp.roster_view
                .set_collapse_transient(crate::domain::layout::collapse_of_settings(
                    crate::settings::SIDEBAR_COLLAPSED.get(),
                    false,
                ));
        }
        self.drop_panes();
        if let Some(controller) = imp.close_keys.take() {
            self.remove_controller(&controller);
        }
        self.refresh_pane_actions();
    }

    pub(crate) fn ensure_tab_view(&self) -> adw::TabView {
        self.ensure_panes();
        match self.active_pane() {
            Some(parts) => parts.view.clone(),
            None => adw::TabView::new(),
        }
    }
}

// Whether the right pane shows its `Adw.TabBar`. The `"roster"` value of `chat-navigation`, no
// room page and Home on screen each hide it, and any other value shows it.
fn bar_visible(
    chat_navigation: crate::settings::ChatNavigation,
    room_pages: usize,
    home_showing: bool,
) -> bool {
    strip_names_rooms(chat_navigation) && room_pages > 0 && !home_showing
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PaneAction {
    Stay,
    ShowHome,
    Collapse,
}

/// Home fills the pane while `home_page` is true, meaning the Home surface is on and no logout
/// is emptying the pane.
pub(crate) fn pane_action(home_page: bool, room_pages: usize) -> PaneAction {
    if room_pages > 0 {
        PaneAction::Stay
    } else if home_page {
        PaneAction::ShowHome
    } else {
        PaneAction::Collapse
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TabKeys {
    Tabs,
    BuddyList,
}

/// The tabs if a strip shows two or more, else the buddy list. Ctrl+Tab follows what shows.
pub(crate) fn tab_key_target(strip: bool, tabs: u32, home: bool) -> TabKeys {
    if strip && tabs >= 2 && !home {
        TabKeys::Tabs
    } else {
        TabKeys::BuddyList
    }
}

/// Ctrl+Tab and Ctrl+Page Down go forward. Ctrl+Shift+Tab and Ctrl+Page Up go back. `None` for
/// any other key, including Ctrl+Shift+Page Up and Down, which move a tab.
pub(crate) fn switch_key(keyval: gtk::gdk::Key, state: gtk::gdk::ModifierType) -> Option<bool> {
    use gtk::gdk::{Key, ModifierType as M};
    let mods =
        state & (M::CONTROL_MASK | M::SHIFT_MASK | M::ALT_MASK | M::SUPER_MASK | M::META_MASK);
    let shift = mods == M::CONTROL_MASK | M::SHIFT_MASK;
    if mods != M::CONTROL_MASK && !shift {
        return None;
    }
    match keyval {
        Key::Tab | Key::ISO_Left_Tab | Key::KP_Tab => Some(!shift),
        Key::Page_Down | Key::KP_Page_Down if !shift => Some(true),
        Key::Page_Up | Key::KP_Page_Up if !shift => Some(false),
        _ => None,
    }
}

/// The libadwaita keys that a pane keeps: all of them in the active pane when it has a strip,
/// otherwise none. No key then acts on tabs the user can't see.
pub(crate) fn pane_shortcuts(active: bool, strip: bool) -> adw::TabViewShortcuts {
    if active && strip {
        adw::TabViewShortcuts::ALL_SHORTCUTS
    } else {
        adw::TabViewShortcuts::NONE
    }
}

/// With roster navigation the buddy list is the switcher and the pane has no strip.
pub(crate) fn strip_names_rooms(chat_navigation: crate::settings::ChatNavigation) -> bool {
    chat_navigation != crate::settings::ChatNavigation::Roster
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InitialPage {
    Home,
    LastRoom,
}

/// The page to select after a restored session reopened `reopened_rooms` rooms. With
/// `land_on_home` off, the last room wins. With no room, Home.
pub(crate) fn initial_page(land_on_home: bool, reopened_rooms: usize) -> InitialPage {
    if land_on_home || reopened_rooms == 0 {
        InitialPage::Home
    } else {
        InitialPage::LastRoom
    }
}

#[cfg(test)]
mod badge_probe;
#[cfg(test)]
mod hover_bar_probe;
#[cfg(test)]
mod layout_pictures;
#[cfg(test)]
mod redesign_pictures;
#[cfg(test)]
mod right_click_probe;
#[cfg(test)]
pub(crate) mod screenshots;
#[cfg(test)]
mod site_pictures;
#[cfg(test)]
mod tab_grid_probe;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tour_picture;
#[cfg(test)]
mod video;

#[cfg(test)]
mod tab_key_tests {
    use super::{pane_shortcuts, switch_key, tab_key_target, TabKeys};
    use adw::TabViewShortcuts as S;
    use gtk::gdk::{Key, ModifierType as M};

    #[test]
    fn switch_keys_name_their_direction() {
        let ctrl = M::CONTROL_MASK;
        assert_eq!(switch_key(Key::Tab, ctrl), Some(true));
        assert_eq!(
            switch_key(Key::ISO_Left_Tab, ctrl | M::SHIFT_MASK),
            Some(false)
        );
        assert_eq!(switch_key(Key::Tab, ctrl | M::SHIFT_MASK), Some(false));
        assert_eq!(switch_key(Key::Page_Down, ctrl), Some(true));
        assert_eq!(switch_key(Key::Page_Up, ctrl), Some(false));
        assert_eq!(switch_key(Key::Tab, M::empty()), None);
        assert_eq!(switch_key(Key::Page_Down, ctrl | M::ALT_MASK), None);
        assert_eq!(switch_key(Key::Page_Down, ctrl | M::SHIFT_MASK), None);
    }

    #[test]
    fn stripless_pane_no_tab_keys() {
        assert_eq!(pane_shortcuts(false, true), S::NONE);
        assert_eq!(pane_shortcuts(true, true), S::ALL_SHORTCUTS);
        assert_eq!(pane_shortcuts(true, false), S::NONE);
    }

    #[test]
    fn ctrl_tab_follows_what_shows() {
        // (strip shows, tabs, Home shows)
        assert_eq!(tab_key_target(true, 2, false), TabKeys::Tabs);
        assert_eq!(tab_key_target(true, 5, false), TabKeys::Tabs);
        for (strip, tabs, home) in [
            (true, 1, false),
            (true, 0, false),
            (true, 3, true),
            (false, 3, false),
            (false, 0, true),
        ] {
            assert_eq!(
                tab_key_target(strip, tabs, home),
                TabKeys::BuddyList,
                "{strip} {tabs} {home}"
            );
        }
    }
}
