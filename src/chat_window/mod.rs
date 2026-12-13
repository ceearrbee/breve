//! A tabbed window of open rooms, with one [`RoomTab`] page each.
//! [`crate::application`] owns the windows.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gio;

use crate::models::RoomObject;
use crate::room_tab::RoomTab;

mod buddy_list_keys;
pub(crate) mod header;
mod open;
mod recording_close;
mod strip;
mod tab_icon;
pub(crate) use tab_icon::release_renderer as release_tab_renderer;
pub(crate) mod tab_total;
mod title;

pub(crate) use open::{
    add_or_focus_in, add_view_in, entry_tab_anywhere, free_view, jump_in_room_tab,
    open_another_view_beside, open_room_window, open_thread_in, open_thread_window,
    quote_in_room_tab, raise_held, raise_tab, record_entry, room_tab_anywhere, select_tab_in,
    show_room_in_tab, thread_in_room_tab, Attempt,
};
#[cfg(test)]
mod close_tests;
pub(crate) use recording_close::{
    ask_before_closing_recording, ask_before_closing_window, close_page_now,
    confirm_discard_recordings, delete_held_recordings, without_asking,
};
#[cfg(test)]
pub(crate) use strip::tab_menu_model;
pub(crate) use strip::{bind_tab_search, install_tab_density, install_tab_menu, TabMenu};
pub(crate) use title::retitle;

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/ceearrbee/Breve/chat_window.ui")]
    pub struct ChatWindow {
        #[template_child]
        pub tab_view: TemplateChild<adw::TabView>,
        #[template_child]
        pub overview: TemplateChild<adw::TabOverview>,
        #[template_child]
        pub tab_bar: TemplateChild<adw::TabBar>,
        #[template_child]
        pub toolbar: TemplateChild<adw::ToolbarView>,
        #[template_child]
        pub primary_menu: TemplateChild<gtk::gio::MenuModel>,
        pub(crate) header: std::cell::RefCell<Option<std::rc::Rc<super::header::PaneHeader>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ChatWindow {
        const NAME: &'static str = "ChatWindow";
        type Type = super::ChatWindow;
        type ParentType = adw::ApplicationWindow;

        fn class_init(klass: &mut Self::Class) {
            RoomTab::ensure_type();
            klass.bind_template();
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
            super::buddy_list_keys::install(klass);
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for ChatWindow {
        fn constructed(&self) {
            self.parent_constructed();
            crate::appearance::install_app_zoom(&*self.obj());
            super::ask_before_closing_window(&*self.obj());
            super::ask_before_closing_recording(&self.tab_view);
            super::stop_detached_tabs(&self.tab_view);
            super::remember_closed_tabs(&self.tab_view);
            super::buddy_list_keys::route_switch_keys(&self.obj());
            super::bind_tab_search(&self.overview);
            super::install_tab_density(&self.tab_bar, &self.tab_view);
            let header = super::header::PaneHeader::follow(&self.tab_view);
            header.set_window_buttons(true, true);
            header.offer_buddy_list();
            self.toolbar.remove(&*self.tab_bar);
            self.toolbar.add_top_bar(header.widget());
            header.add_status(&crate::shell::connection::chip());
            header.offer_main_menu(&self.primary_menu);
            header.host_tabs(&self.toolbar, &self.tab_bar);
            self.header.replace(Some(header));
            // Ctrl+W closes the current tab. `Adw.TabView` already binds Ctrl+PageUp,
            // Ctrl+PageDown and Alt+1 to Alt+9.
            let close_keys = gtk::EventControllerKey::new();
            close_keys.set_propagation_phase(gtk::PropagationPhase::Capture);
            close_keys.connect_key_pressed(glib::clone!(
                #[weak(rename_to = view)]
                self.tab_view,
                #[weak(rename_to = window)]
                self.obj(),
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, key, _, mods| {
                    let dialog_open = window.visible_dialog().is_some();
                    if crate::support::keys::closes_tab(key, mods, dialog_open) {
                        if let Some(page) = view.selected_page() {
                            view.close_page(&page);
                        }
                        return glib::Propagation::Stop;
                    }
                    glib::Propagation::Proceed
                }
            ));
            self.obj().add_controller(close_keys);

            self.tab_bar
                .set_end_action_widget(Some(&super::tab_total::all_tabs_button(
                    &self.tab_view,
                    &self.overview,
                )));
            self.tab_view.connect_n_pages_notify(glib::clone!(
                #[weak(rename_to = window)]
                self.obj(),
                move |view| {
                    if view.n_pages() == 0 {
                        window.close();
                    }
                    super::notify_open_rooms_changed(&window);
                }
            ));

            // A tab that arrives by drop or tear-off is selected after the signal. That selection
            // isn't the user choosing another tab.
            self.tab_view
                .connect_page_attached(|_, _, _| super::hold_selects_to_idle());
            // A tab that was at the bottom re-pins to the newest message when it becomes visible,
            // showing messages that arrived while hidden.
            self.tab_view.connect_selected_page_notify(glib::clone!(
                #[weak(rename_to = window)]
                self.obj(),
                move |view| {
                    // A tab switch by the user counts as an open. A drag to another
                    // window doesn't, and neither does a selection made by an open.
                    let by_reader = crate::support::generation::tab_switched(
                        crate::support::generation::switch_counts(
                            view.selected_page().is_some(),
                            view.is_transferring_page(),
                        ),
                    );
                    if let Some(tab) = view
                        .selected_page()
                        .and_then(|page| page.child().downcast::<RoomTab>().ok())
                    {
                        tab.on_shown();
                        if by_reader {
                            tab.focus_composer_when_ready();
                        }
                    }
                    super::notify_open_rooms_changed(&window);
                }
            ));

            let _ = super::install_tab_menu(&self.tab_view, &*self.obj());

            self.tab_view.connect_create_window(glib::clone!(
                #[weak(rename_to = window)]
                self.obj(),
                #[upgrade_or]
                None,
                move |_| {
                    let app = window.application()?;
                    if let Some(view) = app
                        .downcast_ref::<crate::application::MatrixClientApplication>()
                        .and_then(crate::application::MatrixClientApplication::roster_window)
                        .and_then(|main| main.claim_dropped_tab())
                    {
                        return Some(view);
                    }
                    let torn = super::ChatWindow::new(&app);
                    torn.present();
                    Some(torn.imp().tab_view.get())
                }
            ));
        }
    }
    impl WidgetImpl for ChatWindow {}
    impl WindowImpl for ChatWindow {
        // Closing the window removes its tabs without `close-page`. Remember each here for
        // Ctrl+Shift+T.
        fn close_request(&self) -> glib::Propagation {
            for i in 0..self.tab_view.n_pages() {
                super::remember_closed_page(&self.tab_view.nth_page(i));
            }
            self.parent_close_request()
        }
    }
    impl ApplicationWindowImpl for ChatWindow {}
    impl AdwApplicationWindowImpl for ChatWindow {}
}

glib::wrapper! {
    pub struct ChatWindow(ObjectSubclass<imp::ChatWindow>)
        @extends gtk::Widget, gtk::Window, gtk::ApplicationWindow, adw::ApplicationWindow,
        @implements gio::ActionGroup, gio::ActionMap, gtk::Accessible, gtk::Buildable,
            gtk::ConstraintTarget, gtk::Native, gtk::Root, gtk::ShortcutManager;
}

impl ChatWindow {
    pub(crate) fn new(app: &impl IsA<gtk::Application>) -> Self {
        let window: Self = glib::Object::builder().property("application", app).build();
        // Its own settings keys, separate from the buddy list window's.
        crate::settings::bind_chat_window_state(&window);
        window
    }

    pub(crate) fn selected_room_id(&self) -> Option<String> {
        self.selected_tab()
            .map(|tab| tab.room_id())
            .filter(|id| !id.is_empty())
    }

    pub(crate) fn selected_tab(&self) -> Option<RoomTab> {
        self.imp()
            .tab_view
            .selected_page()
            .and_then(|page| page.child().downcast::<RoomTab>().ok())
    }

    pub(crate) fn add_or_focus(&self, room: &RoomObject, raise: Raise) {
        add_or_focus_in(&self.imp().tab_view, room, raise);
    }

    pub(crate) fn open_record_entries(&self) -> Vec<String> {
        open_record_entries_in(&self.imp().tab_view)
    }

    pub(crate) fn retry_decryption(&self) {
        retry_decryption_in(&self.imp().tab_view);
    }

    pub(crate) fn retry_media(&self) {
        retry_media_in(&self.imp().tab_view);
    }
}

pub(crate) fn notify_open_rooms_changed(widget: &impl IsA<gtk::Widget>) {
    let window = widget.as_ref().root().and_downcast::<gtk::Window>();
    if let Some(window) = &window {
        retitle(window);
    }
    if let Some(app) = window
        .and_then(|w| w.application())
        .and_downcast::<crate::application::MatrixClientApplication>()
    {
        app.recompute_open_rooms();
    }
}

pub(crate) fn retry_decryption_in(view: &adw::TabView) {
    room_pages(view).for_each(|(_, tab)| tab.retry_decryption());
}

pub(crate) fn retry_media_in(view: &adw::TabView) {
    room_pages(view).for_each(|(_, tab)| tab.retry_media());
}

fn room_pages(view: &adw::TabView) -> impl Iterator<Item = (adw::TabPage, RoomTab)> + '_ {
    (0..view.n_pages()).filter_map(|index| {
        let page = view.nth_page(index);
        let tab = page.child().downcast::<RoomTab>().ok()?;
        Some((page, tab))
    })
}

pub(crate) fn chat_view_in(view: &adw::TabView) -> Option<crate::chat::ChatView> {
    view.selected_page()
        .and_then(|page| page.child().downcast::<RoomTab>().ok())
        .map(|tab| tab.chat_view())
}

/// Hooks `close_page`, which every close goes through. Call once per [`adw::TabView`].
pub(crate) fn remember_closed_tabs(view: &adw::TabView) {
    view.connect_close_page(|_, page| {
        remember_closed_page(page);
        glib::Propagation::Proceed
    });
}

fn remember_closed_page(page: &adw::TabPage) {
    if let Some(tab) = page.child().downcast_ref::<RoomTab>() {
        if let Some(app) = crate::application::instance() {
            app.remember_closed_room(&tab.room_id(), tab.thread_root(), tab.view_number());
        }
    }
}

/// Ids of rooms with a room tab. A thread tab doesn't count.
pub(crate) fn open_room_ids_in(view: &adw::TabView) -> Vec<String> {
    room_pages(view)
        .filter(|(_, tab)| tab.is_room_view())
        .map(|(_, tab)| tab.room_id())
        .filter(|id| !id.is_empty())
        .collect()
}

pub(crate) fn tab_count_in(view: &adw::TabView) -> usize {
    room_pages(view)
        .filter(|(_, tab)| !tab.room_id().is_empty())
        .count()
}

/// Records a thread with its root and a second view with its view number, for the restore.
pub(crate) fn open_record_entries_in(view: &adw::TabView) -> Vec<String> {
    room_pages(view)
        .filter(|(_, tab)| !tab.room_id().is_empty())
        .map(|(_, tab)| record_entry(&tab))
        .collect()
}

/// Tabs of chat windows and of the roster window's docked panes. Empty for any other window.
pub(crate) fn room_tabs_of(window: &gtk::Window) -> Vec<RoomTab> {
    tab_views_of(window)
        .iter()
        .flat_map(|view| room_pages(view).map(|(_, tab)| tab).collect::<Vec<_>>())
        .collect()
}

pub(crate) fn close_room_tabs_everywhere(room_id: &str) {
    let Some(app) = gio::Application::default().and_downcast::<gtk::Application>() else {
        return;
    };
    for window in app.windows() {
        close_room_tabs(&window, room_id);
    }
}

// The tab that shows next isn't the user's choice, so a pending open keeps its stamp.
fn close_room_tabs(window: &gtk::Window, room_id: &str) {
    for view in tab_views_of(window) {
        let pages: Vec<adw::TabPage> = room_pages(&view)
            .filter(|(_, tab)| tab.room_id() == room_id)
            .map(|(page, _)| page)
            .collect();
        crate::support::generation::select_for_open(|| {
            for page in pages {
                close_page_now(&view, &page);
            }
        });
    }
}

/// Runs at high priority. Waiting input and sync work would otherwise extend the hold over a
/// user's click.
pub(crate) fn hold_selects_to_idle() {
    let hold = crate::support::generation::hold_selects();
    let mut hold = Some(hold);
    glib::idle_add_local_full(glib::Priority::HIGH, move || {
        drop(hold.take());
        glib::ControlFlow::Break
    });
}

/// Recomputes the page title, which changes when a thread takes over the main chat.
pub(crate) fn refresh_tab_title(tab: &RoomTab) {
    let Some(page) = tab.root().and_downcast::<gtk::Window>().and_then(|window| {
        tab_views_of(&window)
            .iter()
            .find_map(|view| page_of(view, tab))
    }) else {
        return;
    };
    match tab.room_object() {
        Some(room) => update_tab_badge(&page, &room),
        None => page.set_title(&tab.title()),
    }
}

/// The main window has no selected tab while Home covers the tabs.
pub(crate) fn selected_room_tab(window: &gtk::Window) -> Option<RoomTab> {
    if let Some(main) = window.downcast_ref::<crate::window::MatrixClientWindow>() {
        return main.selected_tab();
    }
    tab_view_of(window)?
        .selected_page()?
        .child()
        .downcast::<RoomTab>()
        .ok()
}

fn tab_view_of(window: &gtk::Window) -> Option<adw::TabView> {
    if let Some(chat) = window.downcast_ref::<ChatWindow>() {
        return Some(chat.imp().tab_view.get());
    }
    window
        .downcast_ref::<crate::window::MatrixClientWindow>()
        .and_then(crate::window::MatrixClientWindow::existing_tab_view)
}

fn tab_views_of(window: &gtk::Window) -> Vec<adw::TabView> {
    if let Some(chat) = window.downcast_ref::<ChatWindow>() {
        return vec![chat.imp().tab_view.get()];
    }
    window
        .downcast_ref::<crate::window::MatrixClientWindow>()
        .map(crate::window::MatrixClientWindow::tab_views)
        .unwrap_or_default()
}

fn page_of(view: &adw::TabView, tab: &RoomTab) -> Option<adw::TabPage> {
    room_pages(view)
        .find(|(_, held)| held == tab)
        .map(|(page, _)| page)
}

fn detach_page(view: &adw::TabView, page: &adw::TabPage) {
    let Some(app) = view
        .root()
        .and_downcast::<gtk::Window>()
        .and_then(|window| window.application())
    else {
        return;
    };
    let torn = ChatWindow::new(&app);
    torn.present();
    crate::support::generation::select_for_open(|| {
        view.transfer_page(page, &torn.imp().tab_view, 0);
    });
}

/// Call once per [`adw::TabView`]. Without it a closed room's timeline keeps applying diffs.
pub(crate) fn stop_detached_tabs(view: &adw::TabView) {
    // A drag detaches its page until the drop. Only a close or the end of the view stops a tab.
    let closed: std::rc::Rc<std::cell::RefCell<Vec<glib::WeakRef<adw::TabPage>>>> =
        std::rc::Rc::default();
    view.connect_close_page(glib::clone!(
        #[strong]
        closed,
        move |_, page| {
            closed.borrow_mut().push(page.downgrade());
            glib::Propagation::Proceed
        }
    ));
    view.connect_page_detached(move |view, page, _| {
        // `page-detached` also fires for a tab that moves to another window. Wait one turn, then a
        // moved tab has a root in its new window and a closed tab has none.
        let was_closed = take_page(&closed, page);
        let page = page.clone();
        let view = view.downgrade();
        glib::idle_add_local_once(move || {
            let view_gone = view.upgrade().is_none_or(|view| view.root().is_none());
            if let Ok(tab) = page.child().downcast::<RoomTab>() {
                if tab.root().is_none() && (was_closed || view_gone) {
                    tab.shutdown();
                }
            }
        });
    });
}

fn take_page(
    pages: &std::cell::RefCell<Vec<glib::WeakRef<adw::TabPage>>>,
    page: &adw::TabPage,
) -> bool {
    let mut pages = pages.borrow_mut();
    let held = pages
        .iter()
        .any(|held| held.upgrade().as_ref() == Some(page));
    pages.retain(|held| held.upgrade().is_some_and(|held| &held != page));
    held
}

/// A session restore raises only the last tab. A raised tab maps and loads its history.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Raise {
    Now,
    Later,
}

// In a muted room only a mention needs attention, and only while `badge_when_muted` is on.
fn tab_attention(count: u32, muted: bool, has_mention: bool, badge_when_muted: bool) -> bool {
    if muted {
        has_mention && badge_when_muted
    } else {
        count > 0
    }
}

// A tab that shows a thread counts that thread only, so room traffic outside it shows nothing.
fn update_tab_badge(page: &adw::TabPage, room: &RoomObject) {
    let child = page.child();
    let tab = child.downcast_ref::<RoomTab>();
    let (unread, mention) = match tab.and_then(RoomTab::thread_counts) {
        Some(counts) => (counts.unread, counts.mentions > 0),
        None => (room.unread_count(), room.has_mention()),
    };
    if let Some(tab) = tab {
        page.set_title(&crate::domain::window_title::counted_title(
            &tab.title(),
            unread,
        ));
        if let Some(window) = tab.root().and_downcast::<gtk::Window>() {
            retitle(&window);
        }
    }
    page.set_needs_attention(tab_attention(
        unread,
        room.is_muted(),
        mention,
        crate::settings::MENTION_BADGE_WHEN_MUTED.get(),
    ));
}

#[cfg(test)]
impl ChatWindow {
    pub(crate) fn append_test_tab(&self, tab: &RoomTab) {
        self.imp().tab_view.append(tab);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn muted_room_mention_only() {
        assert!(tab_attention(1, false, false, true));
        assert!(!tab_attention(0, false, false, true));
        assert!(!tab_attention(99, true, false, true));
        assert!(tab_attention(1, true, true, true));
        assert!(!tab_attention(1, true, true, false));
        assert!(tab_attention(1, false, true, false));
    }

    #[test]
    fn torn_off_tab_badges_until_closed() {
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        let from = ChatWindow::new(&app);
        let to = ChatWindow::new(&app);
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();

        from.add_or_focus(&room, Raise::Now);
        let page = from.imp().tab_view.nth_page(0);
        from.imp()
            .tab_view
            .transfer_page(&page, &to.imp().tab_view.get(), 0);
        crate::test_support::pump();

        let tab = page
            .child()
            .downcast::<RoomTab>()
            .expect("the page holds a RoomTab");
        assert_eq!(to.imp().tab_view.n_pages(), 1);
        assert!(!tab.imp().badge_handlers.borrow().is_empty());

        to.imp().tab_view.close_page(&page);
        crate::test_support::pump();
        assert!(tab.imp().badge_handlers.borrow().is_empty());
    }

    #[test]
    fn dragged_tab_badges_survive() {
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        let from = ChatWindow::new(&app);
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        let other = crate::test_support::room_object("!other:example.org", "Other Room");
        from.add_or_focus(&room, Raise::Now);
        from.add_or_focus(&other, Raise::Later);
        let page = from.imp().tab_view.nth_page(0);
        // A view with no window stands for a dragged tab, which has no root.
        let limbo = adw::TabView::new();
        from.imp().tab_view.transfer_page(&page, &limbo, 0);
        crate::test_support::pump();
        let tab = page.child().downcast::<RoomTab>().expect("a RoomTab");
        assert!(tab.root().is_none());
        assert!(!tab.imp().badge_handlers.borrow().is_empty());
    }

    #[test]
    fn unraised_tab_stays_current() {
        use crate::test_support::room_object as room;
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        let window = ChatWindow::new(&app);
        let view = &window.imp().tab_view;

        let first = room("!first:example.org", "First");
        add_or_focus_in(view, &first, Raise::Later);
        assert_eq!(view.n_pages(), 1);

        let second = room("!second:example.org", "Second");
        add_or_focus_in(view, &second, Raise::Later);
        assert_eq!(view.n_pages(), 2);
        assert_eq!(
            window.selected_tab().map(|tab| tab.room_id()).as_deref(),
            Some("!first:example.org")
        );

        add_or_focus_in(view, &second, Raise::Now);
        assert_eq!(view.n_pages(), 2);
        assert_eq!(
            window.selected_tab().map(|tab| tab.room_id()).as_deref(),
            Some("!second:example.org")
        );
    }

    #[test]
    fn thread_tab_not_room_tab() {
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        let window = ChatWindow::new(&app);
        let room = crate::test_support::room_object("!room:example.org", "Test Room");

        let thread = RoomTab::new_thread(
            &room,
            matrix_sdk::ruma::owned_event_id!("$root:example.org"),
        );
        window.imp().tab_view.append(&thread);
        assert!(thread.is_thread());
        assert!(
            thread.title().contains("Test Room"),
            "title: {}",
            thread.title()
        );
        assert_ne!(thread.title(), "Test Room");

        // The open-room highlight skips a thread tab, but the pane counts it and keeps its strip
        // and tabs.
        assert!(open_room_ids_in(&window.imp().tab_view).is_empty());
        assert_eq!(tab_count_in(&window.imp().tab_view), 1);
        assert_eq!(
            window.open_record_entries(),
            vec!["!room:example.org|$root:example.org".to_owned()]
        );

        window.add_or_focus(&room, Raise::Now);
        assert_eq!(window.imp().tab_view.n_pages(), 2);
        assert_eq!(
            open_room_ids_in(&window.imp().tab_view),
            vec!["!room:example.org".to_owned()]
        );
    }

    #[test]
    fn thread_entry_opens_thread_tab() {
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        let window = ChatWindow::new(&app);
        let room = crate::test_support::room_object("!room:example.org", "Test Room");

        let entry = crate::application::encode_tab(&room.room_id(), Some("$root:example.org"), 0);
        let decoded = crate::application::decode_entry(&entry);
        assert_eq!(decoded.room_id, "!room:example.org");
        let parsed = matrix_sdk::ruma::EventId::parse(
            decoded.thread_root.expect("the entry names a thread root"),
        )
        .expect("the root parses");

        open_thread_in(&window.imp().tab_view, &room, parsed.clone(), Raise::Now);
        assert_eq!(window.imp().tab_view.n_pages(), 1);
        let tab = window
            .imp()
            .tab_view
            .nth_page(0)
            .child()
            .downcast::<RoomTab>()
            .expect("the page holds a RoomTab");
        assert!(tab.is_thread());
        assert_eq!(tab.thread_root().as_deref(), Some("$root:example.org"));
        room.set_display_name("Renamed");
        let title = window.imp().tab_view.nth_page(0).title();
        assert!(title.contains("Renamed"), "rename retitles: {title}");

        open_thread_in(&window.imp().tab_view, &room, parsed, Raise::Now);
        assert_eq!(window.imp().tab_view.n_pages(), 1);
    }

    #[test]
    fn add_or_focus_reuses_tab() {
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        let window = ChatWindow::new(&app);
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();

        window.add_or_focus(&room, Raise::Now);
        assert_eq!(window.imp().tab_view.n_pages(), 1);
        window.add_or_focus(&room, Raise::Now);
        assert_eq!(window.imp().tab_view.n_pages(), 1);
    }

    #[test]
    fn tab_keyword_follows_space() {
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        let window = ChatWindow::new(&app);
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();

        window.add_or_focus(&room, Raise::Now);
        let page = window.imp().tab_view.nth_page(0);
        // The parent index resolves after the tab opens, and the keyword follows.
        room.set_parent_space_name("Work");
        assert_eq!(page.keyword().as_deref(), Some("Work"));
    }

    #[test]
    fn tab_badge_follows_unread() {
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        let window = ChatWindow::new(&app);
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();

        window.add_or_focus(&room, Raise::Now);
        let page = window.imp().tab_view.nth_page(0);
        assert!(!page.needs_attention());

        room.set_unread_count(3);
        assert_eq!(page.title(), "Test Room (3)");
        assert!(page.needs_attention());

        room.set_unread_count(0);
        assert_eq!(page.title(), "Test Room");
        assert!(!page.needs_attention());
    }

    fn two_tabs(window: &ChatWindow) {
        for (id, name) in [
            ("!left:example.org", "Left"),
            ("!other:example.org", "Other"),
        ] {
            let room = crate::test_support::room_object(id, name);
            window.add_or_focus(&room, Raise::Later);
        }
        crate::test_support::pump();
    }

    #[test]
    fn closing_left_room_leaves_pending_open() {
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        let window = ChatWindow::new(&app);
        two_tabs(&window);
        let pending = crate::support::generation::start_open();
        close_room_tabs(window.upcast_ref(), "!left:example.org");
        assert_eq!(window.imp().tab_view.n_pages(), 1);
        assert!(crate::support::generation::is_latest_open(pending));
    }

    #[test]
    fn user_close_counts_as_open() {
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        let window = ChatWindow::new(&app);
        two_tabs(&window);
        let pending = crate::support::generation::start_open();
        let view = window.imp().tab_view.get();
        view.close_page(&view.nth_page(0));
        assert!(!crate::support::generation::is_latest_open(pending));
    }

    #[test]
    fn moved_tab_retains_pending_open() {
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        let window = ChatWindow::new(&app);
        two_tabs(&window);
        let pending = crate::support::generation::start_open();
        let view = window.imp().tab_view.get();
        detach_page(&view, &view.nth_page(0));
        assert_eq!(view.n_pages(), 1);
        assert!(crate::support::generation::is_latest_open(pending));

        let to = ChatWindow::new(&app);
        let pending = crate::support::generation::start_open();
        view.transfer_page(&view.nth_page(0), &to.imp().tab_view.get(), 0);
        assert!(crate::support::generation::is_latest_open(pending));
    }

    #[test]
    fn closing_tab_drops_handlers() {
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        let window = ChatWindow::new(&app);
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();

        for _ in 0..3 {
            window.add_or_focus(&room, Raise::Now);
            let page = window.imp().tab_view.nth_page(0);
            let tab = page
                .child()
                .downcast::<RoomTab>()
                .expect("the page holds a RoomTab");
            assert!(!tab.imp().badge_handlers.borrow().is_empty());
            tab.shutdown();
            assert!(tab.imp().badge_handlers.borrow().is_empty());
            window.imp().tab_view.close_page(&page);
            crate::test_support::pump();
        }
        window.add_or_focus(&room, Raise::Now);
        let page = window.imp().tab_view.nth_page(0);
        room.set_unread_count(2);
        assert_eq!(page.title(), "Test Room (2)");
    }
}
