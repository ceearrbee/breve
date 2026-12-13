//! A room's chat page in the tabbed `ChatWindow`, with a header and a side panel for members,
//! threads and pins.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gio;
use matrix_sdk::ruma::OwnedEventId;

use crate::chat::ChatView;
use crate::members::MembersView;
use crate::models::RoomObject;
use crate::room_settings::RoomSettingsWindow;
use crate::room_tab::thread_list::ThreadListView;

mod call_mark;
mod header;
pub(crate) use header::release;
mod panels;
mod pin_chip;
mod pins;
mod priority;
mod thread_badge;
mod thread_follow;
mod thread_list;
mod threads;
mod walk;
mod widgets;
mod zoom;

mod imp {
    use std::cell::RefCell;

    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/ceearrbee/Breve/room_tab.ui")]
    pub struct RoomTab {
        #[template_child]
        pub header_title: TemplateChild<gtk::Box>,
        #[template_child]
        pub header_space_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub header_space_dot: TemplateChild<gtk::Box>,
        #[template_child]
        pub header_space_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub header_name: TemplateChild<gtk::Label>,
        #[template_child]
        pub header_topic_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub header_topic: TemplateChild<gtk::Label>,
        #[template_child]
        pub header_topic_full: TemplateChild<gtk::Label>,
        pub header_members: std::cell::RefCell<String>,
        #[template_child]
        pub header_profile_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub header_avatar: TemplateChild<adw::Avatar>,
        #[template_child]
        pub header_lock: TemplateChild<gtk::Image>,
        #[template_child]
        pub chat_view: TemplateChild<ChatView>,
        #[template_child]
        pub thread_chat: TemplateChild<ChatView>,
        #[template_child]
        pub thread_inner: TemplateChild<gtk::Stack>,
        #[template_child]
        pub thread_list_view: TemplateChild<ThreadListView>,
        #[template_child]
        pub thread_menu: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub thread_follow: TemplateChild<gtk::ToggleButton>,
        // The `thread_follow` handler skips changes made while this is set.
        pub(crate) follow_syncing: std::cell::Cell<bool>,
        // An answer to an older follow request leaves the button alone.
        pub(crate) follow_load: crate::support::generation::Generation,
        // Thread with a follow write in flight. A refresh of it waits for the write.
        pub(crate) follow_writing: RefCell<Option<matrix_sdk::ruma::OwnedEventId>>,
        #[template_child]
        pub main_thread_back: TemplateChild<gtk::Button>,
        #[template_child]
        pub main_thread_back_content: TemplateChild<adw::ButtonContent>,
        #[template_child]
        pub thread_back: TemplateChild<gtk::Button>,
        #[template_child]
        pub tab_bin: TemplateChild<adw::BreakpointBin>,
        #[template_child]
        pub side_split: TemplateChild<adw::OverlaySplitView>,
        #[template_child]
        pub side_bin: TemplateChild<adw::BreakpointBin>,
        #[template_child]
        pub side_panel: TemplateChild<adw::ToolbarView>,
        #[template_child]
        pub side_stack: TemplateChild<adw::ViewStack>,
        #[template_child]
        pub side_switcher: TemplateChild<adw::InlineViewSwitcher>,
        #[template_child]
        pub thread_close: TemplateChild<gtk::Button>,
        #[template_child]
        pub members_view: TemplateChild<MembersView>,
        #[template_child]
        pub tab_toolbar: TemplateChild<adw::ToolbarView>,
        #[template_child]
        pub room_header: TemplateChild<adw::HeaderBar>,
        #[template_child]
        pub room_tools: TemplateChild<gtk::Box>,
        #[template_child]
        pub tools_home: TemplateChild<adw::Bin>,
        #[template_child]
        pub room_info: TemplateChild<gtk::Box>,
        #[template_child]
        pub pin_chip: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub pin_chip_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub pin_popover: TemplateChild<gtk::Popover>,
        #[template_child]
        pub pin_list: TemplateChild<gtk::Box>,
        #[template_child]
        pub panel_toggle: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub search_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub call_pill: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub call_pill_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub call_popover: TemplateChild<gtk::Popover>,
        #[template_child]
        pub call_users: TemplateChild<gtk::Box>,
        pub(crate) call_section: std::cell::OnceCell<gtk::Box>,
        // Start of the running widget read for the call mark. A reopen starts no second read
        // while one runs, and a read that never answers expires.
        pub(crate) call_widgets_loading: std::cell::Cell<Option<std::time::Instant>>,
        #[template_child]
        pub header_overflow: TemplateChild<gtk::MenuButton>,
        pub(crate) room: RefCell<Option<RoomObject>>,
        pub(crate) thread_list_loaded: std::cell::Cell<bool>,
        // Loads on first show, as a restore opens many tabs.
        pub(crate) members_loaded: std::cell::Cell<bool>,
        pub(crate) invite_action: std::cell::OnceCell<gio::SimpleAction>,
        pub(crate) panel_thread_root: RefCell<Option<OwnedEventId>>,
        pub(crate) thread_root: RefCell<Option<OwnedEventId>>,
        // True from opening as a thread until the tab goes back to the room.
        pub(crate) thread_tab: std::cell::Cell<bool>,
        // 0 for the room's own tab, n for view n added by Open Another View.
        pub(crate) view: std::cell::Cell<u32>,
        // Pending zoom, 0.0 for none. The style applies on idle, the `GSettings` write waits.
        pub(crate) pending_zoom: std::cell::Cell<f64>,
        pub(crate) zoom_timer: RefCell<Option<glib::SourceId>>,
        // Reset count when the pending step began. A reset in another view makes it stale.
        pub(crate) zoom_epoch: std::cell::Cell<u64>,
        pub(crate) zoom_persist: std::cell::OnceCell<Box<dyn Fn()>>,
        pub(crate) room_actions: std::cell::OnceCell<gio::SimpleActionGroup>,
        pub(crate) zoom_menu_label: std::cell::OnceCell<gtk::Button>,
        // Handlers on the session-long `RoomObject`. `shutdown` disconnects them.
        pub(crate) badge_handlers: RefCell<Vec<glib::SignalHandlerId>>,
        pub(crate) facts_watch: RefCell<Option<glib::JoinHandle<()>>>,
        // Counts of this tab's thread only. The badge ignores the room's other threads.
        pub(super) thread_counts: std::cell::Cell<crate::matrix::thread_counts::ThreadCounts>,
        pub(super) thread_counts_watch: RefCell<Option<tokio::task::AbortHandle>>,
        pub(super) pins: std::cell::OnceCell<std::rc::Rc<super::pins::Pins>>,
        #[template_child]
        pub widget_pane_split: TemplateChild<gtk::Paned>,
        #[template_child]
        pub widget_strip_split: TemplateChild<gtk::Paned>,
        #[template_child]
        pub widget_strip: TemplateChild<gtk::Box>,
        #[template_child]
        pub widget_pane: TemplateChild<gtk::Box>,
        #[cfg(feature = "web-embed")]
        pub(super) widget_docks: super::widgets::Docks,
        pub(super) side_labels: RefCell<Option<adw::Breakpoint>>,
    }

    impl std::fmt::Debug for RoomTab {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("RoomTab").finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RoomTab {
        const NAME: &'static str = "RoomTab";
        type Type = super::RoomTab;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            ChatView::ensure_type();
            MembersView::ensure_type();
            ThreadListView::ensure_type();
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for RoomTab {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.watch_walk();
            crate::application::route_label_links(&self.header_topic);
            crate::application::route_label_links(&self.header_topic_full);
            let size =
                || crate::appearance::avatar_sizes(crate::settings::avatar_size_choice()).header;
            self.header_avatar.set_size(size());
            crate::appearance::follow_scale(&*self.header_lock, 12, gtk::Image::set_pixel_size);
            let avatar = self.header_avatar.get();
            crate::support::widgets::settings_listener_for(
                &avatar,
                "room header picture",
                crate::settings::AVATAR_SIZE_KEYS,
                weak!(avatar, move |_| avatar.set_size(size())),
            );
            crate::application::listen(
                &avatar,
                crate::application::Signal::InterfaceScale,
                weak!(avatar, move || avatar.set_size(size())),
            );

            // `OverlaySplitView` measures a hidden sidebar, so hiding it keeps its minimum width
            // out.
            self.side_split
                .bind_property("show-sidebar", &*self.side_bin, "visible")
                .sync_create()
                .build();
            obj.add_pins_page();
            obj.setup_widget_surfaces();
            obj.update_side_labels();
            obj.setup_side_overlay();

            self.setup_search_button(&obj);
            Self::install_tab_actions(&obj);
            obj.build_zoom_row();

            self.panel_toggle
                .connect_clicked(weak!(obj, move |_| obj.toggle_side_panel()));
            self.side_split
                .connect_show_sidebar_notify(weak!(obj, move |_| obj.sync_panel_toggle()));

            self.setup_thread_panel(&obj);
        }
    }

    type TabTool = (&'static str, fn(&super::RoomTab));

    impl RoomTab {
        fn setup_thread_panel(&self, obj: &super::RoomTab) {
            self.chat_view
                .set_open_thread_handler(weak!(obj, move |root| {
                    crate::support::generation::start_open();
                    obj.open_thread_panel(root);
                }));
            self.main_thread_back
                .connect_clicked(weak!(obj, move |_| obj.back_to_the_room()));
            self.thread_close
                .connect_clicked(weak!(obj, move |_| obj.close_side_panel()));
            self.thread_follow
                .connect_toggled(weak!(obj, move |_| obj.toggle_thread_follow()));

            self.side_stack
                .connect_visible_child_name_notify(weak!(obj, move |stack| {
                    if let Some(page) = stack.visible_child_name() {
                        obj.ensure_side_page_loaded(&page);
                    }
                    obj.sync_main_composer();
                }));
            self.thread_inner
                .connect_visible_child_name_notify(weak!(obj, move |_| obj.sync_main_composer()));
            self.side_split
                .connect_show_sidebar_notify(weak!(obj, move |_| obj.sync_main_composer()));

            // An off-screen timeline releases its history. The thread list holds the room's
            // thread caches, which are released too and reload on the next show.
            self.chat_view.set_parked_handler(weak!(obj, move || {
                obj.imp().thread_list_view.close();
                obj.imp().thread_list_loaded.set(false);
            }));

            self.thread_list_view
                .set_open_thread_handler(weak!(obj, move |root| {
                    crate::support::generation::start_open();
                    obj.open_thread_panel(root);
                }));

            self.thread_back.connect_clicked(weak!(obj, move |_| obj
                .after_leaving_panel_recording(super::RoomTab::leave_panel_thread)));
        }

        fn install_tab_actions(obj: &super::RoomTab) {
            let actions = gio::SimpleActionGroup::new();
            let names: [TabTool; 20] = [
                ("side-panel", super::RoomTab::toggle_side_panel),
                ("search", super::RoomTab::present_search),
                ("members", super::RoomTab::open_members_panel),
                ("another-view", super::RoomTab::open_another_view),
                ("settings", super::RoomTab::present_room_settings),
                ("threads", super::RoomTab::open_threads_panel),
                ("files", super::RoomTab::present_files),
                ("widgets", super::RoomTab::present_widgets),
                ("pinned", super::RoomTab::open_pins_panel),
                ("jump-date", super::RoomTab::present_date_picker),
                ("archive", super::RoomTab::present_archive),
                ("invite", super::RoomTab::present_invite),
                ("copy-invite-link", super::RoomTab::copy_invite_link),
                ("thread-window", super::RoomTab::send_thread_to_window),
                ("thread-main", super::RoomTab::send_thread_to_main),
                ("appearance", super::RoomTab::present_appearance),
                ("leave", super::RoomTab::confirm_leave),
                ("zoom-in", super::RoomTab::zoom_in),
                ("zoom-out", super::RoomTab::zoom_out),
                ("zoom-reset", super::RoomTab::reset_zoom),
            ];
            for (name, run) in names {
                let action = gio::SimpleAction::new(name, None);
                action.connect_activate(weak!(obj, move |_, _| run(&obj)));
                if name == "invite" {
                    action.set_enabled(false);
                    let _ = obj.imp().invite_action.set(action.clone());
                }
                if name == "thread-window" {
                    action.set_enabled(true);
                }
                actions.add_action(&action);
            }
            super::RoomTab::add_priority_actions(&actions, obj);
            obj.insert_action_group("room", Some(&actions));
            let _ = obj.imp().room_actions.set(actions.clone());
            // The tools move to the pane's bar, which needs the action group too.
            obj.imp()
                .room_tools
                .insert_action_group("room", Some(&actions));
        }

        fn setup_search_button(&self, obj: &super::RoomTab) {
            // Local keys make each tab act on its own room.
            let keys = crate::application::accels::room_keys();
            obj.add_controller(keys.clone());
            let menu = self.header_overflow.menu_model();
            if let Some(menu) = &menu {
                crate::application::accels::show_menu_keys(menu);
            }
            crate::application::accels::follow_keys(obj, move || {
                crate::application::accels::fill_room_keys(&keys);
                if let Some(menu) = &menu {
                    crate::application::accels::show_menu_keys(menu);
                }
            });
            self.search_button.connect_clicked(weak!(obj, move |_| obj
                .present_search_history(crate::search_history::Start::Search)));
        }
    }

    impl WidgetImpl for RoomTab {}
    impl BinImpl for RoomTab {}
}

glib::wrapper! {
    pub struct RoomTab(ObjectSubclass<imp::RoomTab>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for RoomTab {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl RoomTab {
    pub(crate) fn present_room_settings(&self) {
        let room = self.imp().room.borrow().clone();
        if let Some(room) = room {
            self.open_settings(&room);
        }
    }

    fn present_files(&self) {
        self.present_files_and_widgets(false);
    }

    fn present_widgets(&self) {
        self.present_files_and_widgets(true);
    }

    fn present_files_and_widgets(&self, widgets: bool) {
        let room = self.imp().room.borrow().clone();
        let Some((room, sdk_room)) = room.as_ref().and_then(|r| Some((r, r.room()?))) else {
            return;
        };
        let name = room.display_name();
        let on_action = weak!(self as tab, move |action, target| tab
            .apply_file_action(action, &target));
        if widgets {
            crate::room_files::present_widgets(self, sdk_room, &name, on_action);
        } else {
            crate::room_files::present(self, sdk_room, &name, on_action);
        }
    }

    fn present_search(&self) {
        self.present_search_history(crate::search_history::Start::Search);
    }

    fn present_archive(&self) {
        self.present_search_history(crate::search_history::Start::History);
    }

    fn present_date_picker(&self) {
        self.present_search_history(crate::search_history::Start::Date);
    }

    pub(crate) fn present_search_history(&self, start: crate::search_history::Start) {
        let room = self.imp().room.borrow().as_ref().and_then(RoomObject::room);
        if let Some(room) = room {
            crate::search_history::present(self, &room, start);
        }
    }

    pub(crate) fn new(room: &RoomObject) -> Self {
        let tab: Self = glib::Object::new();
        tab.imp().room.replace(Some(room.clone()));
        room.bind_property("display-name", &*tab.imp().header_name, "label")
            .sync_create()
            .build();
        room.bind_property("avatar", &*tab.imp().header_avatar, "custom-image")
            .sync_create()
            .build();
        room.bind_property("display-name", &*tab.imp().header_avatar, "text")
            .sync_create()
            .build();
        tab.imp().header_profile_button.set_visible(true);
        tab.imp().chat_view.open(room);
        tab.apply_room_look();
        tab.refresh_header_topic();
        tab.watch_header_facts(room);
        tab.watch_pins(room);
        tab.watch_widgets(room);
        tab.setup_copy_menu();
        tab.setup_pin_chip();
        tab.name_leave_item(room);
        tab.setup_header_profile(room);
        tab.setup_space_crumb(room);
        tab.setup_call_mark(room);
        tab.setup_zoom();
        tab.follow_priority(room);
        tab
    }

    fn present_appearance(&self) {
        let room = self.imp().room.borrow().clone();
        let Some(room) = room else {
            return;
        };
        let Some(window) = self.root().and_downcast::<gtk::Window>() else {
            return;
        };
        let dialog = RoomSettingsWindow::default();
        dialog.set_room_events_from(&self.imp().chat_view);
        dialog.present_appearance(&window, &room);
    }

    fn confirm_leave(&self) {
        if let Some(room) = self.room_object() {
            crate::shell::leave::confirm(self, &room);
        }
    }

    fn present_invite(&self) {
        let room = self.imp().room.borrow().as_ref().and_then(RoomObject::room);
        if let Some(room) = room {
            crate::dialogs::invite_users::present(self, room);
        }
    }

    fn copy_invite_link(&self) {
        let room = self.imp().room.borrow().clone();
        let Some(link) = room
            .as_ref()
            .and_then(|room| crate::shell::room_copy::Handles::of(room).invite_link)
        else {
            return;
        };
        self.clipboard().set_text(&link);
        crate::support::widgets::toast_near(self, &gettextrs::gettext("Invite link copied"));
    }

    pub(crate) fn room_object(&self) -> Option<RoomObject> {
        self.imp().room.borrow().clone()
    }

    pub(crate) fn room_id(&self) -> String {
        self.imp()
            .room
            .borrow()
            .as_ref()
            .map(RoomObject::room_id)
            .unwrap_or_default()
    }
    pub(crate) fn panel_button(&self) -> gtk::ToggleButton {
        self.imp().panel_toggle.get()
    }

    pub(crate) fn chat_view(&self) -> ChatView {
        self.imp().chat_view.get()
    }

    /// Focuses the visible composer, which is the thread's while a thread fills the side panel.
    pub(crate) fn focus_composer_when_ready(&self) {
        let imp = self.imp();
        if self.main_composer_on() {
            imp.chat_view.focus_composer_when_ready();
        } else {
            imp.thread_chat.focus_composer_when_ready();
        }
    }

    pub(crate) fn retry_decryption(&self) {
        self.imp().chat_view.retry_all_decryption();
        self.imp().thread_chat.retry_all_decryption();
    }

    pub(crate) fn retry_media(&self) {
        self.imp().chat_view.retry_all_media();
        self.imp().thread_chat.retry_all_media();
    }

    /// Returns whether it was already on screen.
    pub(crate) fn jump_to_event(&self, event_id: &str) -> bool {
        self.imp().chat_view.open_at_message(event_id)
    }

    pub(crate) fn quote(&self, sender: &str, body: &str) {
        let chat = &self.imp().chat_view;
        chat.insert_quote(sender, body);
        chat.focus_composer();
    }

    pub(crate) fn mention(&self, name: &str, user_id: &str) {
        let chat = &self.imp().chat_view;
        chat.insert_mention(name, user_id);
        chat.focus_composer();
    }

    fn open_settings(&self, room: &RoomObject) {
        let Some(window) = self.root().and_downcast::<gtk::Window>() else {
            return;
        };
        let dialog = RoomSettingsWindow::default();
        dialog.set_room_events_from(&self.imp().chat_view);
        dialog.present(&window, room);
    }

    /// Re-pins a timeline that was at the bottom, showing messages that arrived while hidden.
    pub(crate) fn on_shown(&self) {
        // A trim may have released the thread list while the panel showed it.
        let page = self.imp().side_stack.visible_child_name();
        if let Some(page) = page.filter(|_| self.imp().side_split.shows_sidebar()) {
            self.ensure_side_page_loaded(&page);
        }
        let chat = &self.imp().chat_view;
        if chat.is_pinned() {
            chat.repin_on_idle();
        }
    }

    pub(crate) fn has_recording(&self) -> bool {
        self.imp().chat_view.has_recording() || self.imp().thread_chat.has_recording()
    }

    /// Keeps stopped voice messages of the room and its thread, for a quit that can't ask.
    pub(crate) fn keep_stopped_recordings(&self) {
        self.imp().chat_view.keep_stopped_recording();
        self.imp().thread_chat.keep_stopped_recording();
    }

    /// Runs [`ChatView::keep_recording_across_expiry`] for the room and its thread. Returns the
    /// files still being written.
    pub(crate) fn keep_recordings_across_expiry(&self) -> Vec<std::path::PathBuf> {
        [&*self.imp().chat_view, &*self.imp().thread_chat]
            .into_iter()
            .filter_map(ChatView::keep_recording_across_expiry)
            .collect()
    }

    pub(crate) fn delete_recordings(&self) {
        self.imp().chat_view.delete_recording();
        self.imp().thread_chat.delete_recording();
    }

    pub(crate) fn shutdown(&self) {
        self.imp().chat_view.shutdown();
        self.imp().thread_chat.shutdown();
        self.imp().thread_list_view.close();
        if let Some(watch) = self.imp().facts_watch.take() {
            watch.abort();
        }
        self.stop_thread_counts();
        if let Some(pins) = self.imp().pins.get() {
            pins.stop();
        }
        self.stop_widgets();
        // The `RoomObject` outlives the tab, so disconnect its handlers.
        let handlers = self.imp().badge_handlers.take();
        let room = self.imp().room.borrow().clone();
        if let Some(room) = room {
            for handler in handlers {
                room.disconnect(handler);
            }
        }
    }

    pub(crate) fn hold_badge_handler(&self, handler: glib::SignalHandlerId) {
        self.imp().badge_handlers.borrow_mut().push(handler);
    }

    fn ensure_thread_list_loaded(&self) {
        if self.imp().thread_list_loaded.replace(true) {
            return;
        }
        let room = self.imp().room.borrow().clone();
        if let Some(room) = room {
            self.imp().thread_list_view.open(&room);
        }
    }

    pub(crate) fn ensure_members_loaded(&self) {
        if self.imp().members_loaded.replace(true) {
            return;
        }
        let room = self.imp().room.borrow().clone();
        if let Some(room) = room {
            self.imp().members_view.load(&room);
        }
    }

    fn apply_file_action(
        &self,
        action: crate::room_files::FileAction,
        target: &crate::room_files::FileTarget,
    ) {
        use crate::room_files::FileAction;
        match action {
            FileAction::Jump => {
                crate::support::generation::start_open();
                self.jump_to_event(&target.event_id);
            }
            FileAction::Quote => self.quote(&target.sender, &target.body),
            FileAction::Thread => {
                if let Ok(root) = OwnedEventId::try_from(target.event_id.as_str()) {
                    crate::support::generation::start_open();
                    self.open_thread_panel(root);
                }
            }
        }
    }

    /// Reads the message from the homeserver first, as a lone edit has no thread root.
    pub(crate) fn open_hit(&self, hit: &crate::matrix::SearchHit) {
        self.open_with_lookup(
            &hit.event_id,
            hit.thread_root.as_deref(),
            hit.lone_edit,
            crate::matrix::Reach::Homeserver,
            Self::open_target,
        );
    }

    /// Reads the event cache first, as a lone edit has no thread root. Sends no request and works
    /// offline.
    pub(crate) fn open_archive_entry(&self, entry: &crate::matrix::ArchiveEntry) {
        self.open_with_lookup(
            &entry.event_id,
            entry.thread_root.as_deref(),
            entry.lone_edit,
            crate::matrix::Reach::Cache,
            Self::open_local_target,
        );
    }

    // A lone edit with no thread root first reads its message from `reach` to find the thread.
    // Each call is a new open, so an older lookup opens nothing.
    fn open_with_lookup(
        &self,
        event_id: &str,
        thread_root: Option<&str>,
        lone_edit: bool,
        reach: crate::matrix::Reach,
        open: fn(&Self, crate::matrix::HitTarget<'_>),
    ) {
        let stamp = crate::support::generation::start_open();
        let room = self.imp().room.borrow().as_ref().and_then(RoomObject::room);
        let room_id = room
            .as_ref()
            .map(|room| room.room_id().to_string())
            .unwrap_or_default();
        let lookup = crate::matrix::needs_thread_lookup(lone_edit, thread_root);
        let Some(room) = room.filter(|_| lookup) else {
            open(
                self,
                crate::matrix::HitTarget::of(&room_id, event_id, thread_root),
            );
            return;
        };
        let asked = event_id.to_owned();
        let lookup = crate::support::runtime::spawn_tokio(async move {
            crate::matrix::message_thread(&room, &asked, reach).await
        });
        let lookup = async move { lookup.await.unwrap_or_default() };
        self.open_after_lookup(stamp, &room_id, event_id, lookup, open);
    }

    fn open_after_lookup(
        &self,
        stamp: u64,
        room_id: &str,
        event_id: &str,
        lookup: impl std::future::Future<Output = Option<String>> + 'static,
        open: fn(&Self, crate::matrix::HitTarget<'_>),
    ) {
        crate::application::open_found::open_after_lookup(
            self, stamp, room_id, event_id, lookup, open,
        );
    }

    /// Opens a thread reply in the side panel, as the room timeline lacks thread replies.
    pub(crate) fn open_target(&self, target: crate::matrix::HitTarget<'_>) {
        self.open_at(target, |tab, event_id| {
            tab.jump_to_event(event_id);
        });
    }

    /// Loads an unloaded message from the homeserver. Without a network the user sees a notice.
    pub(crate) fn open_local_target(&self, target: crate::matrix::HitTarget<'_>) {
        self.open_target(target);
    }

    fn open_at(&self, target: crate::matrix::HitTarget<'_>, reach: impl FnOnce(&Self, &str)) {
        match target {
            crate::matrix::HitTarget::Thread { root, .. } => {
                if let Ok(root) = OwnedEventId::try_from(root) {
                    self.open_thread_panel(root);
                }
            }
            // A thread that holds the main chat releases it before the walk.
            crate::matrix::HitTarget::Message { event_id, .. } => {
                self.show_room_timeline();
                reach(self, event_id);
            }
        }
    }

    pub(crate) fn open_thread_panel(&self, root_id: OwnedEventId) {
        let Some(room) = self.imp().room.borrow().clone() else {
            return;
        };
        // Ask before the panel changes. Cancel then leaves the shown thread in place.
        if self.panel_switch_asks(&root_id) {
            self.after_leaving_panel_recording(move |tab| tab.open_thread_panel(root_id.clone()));
            return;
        }
        // A reopen of the shown thread would end a running microphone.
        let shown = self.imp().panel_thread_root.borrow().as_ref() == Some(&root_id);
        if shown && self.imp().thread_chat.has_recording() {
            self.imp().thread_inner.set_visible_child_name("chat");
            self.imp().side_stack.set_visible_child_name("thread");
            self.imp().side_split.set_show_sidebar(true);
            return;
        }
        self.imp().panel_thread_root.replace(Some(root_id.clone()));
        self.imp().thread_menu.set_visible(true);
        self.refresh_thread_follow(root_id.clone());
        self.imp().thread_chat.open_thread(&room, root_id);
        self.imp().thread_inner.set_visible_child_name("chat");
        self.imp().side_stack.set_visible_child_name("thread");
        self.imp().side_split.set_show_sidebar(true);
    }
}

impl RoomTab {
    // True when opening thread `root` in the panel would delete the shown thread's recording.
    pub(super) fn panel_switch_asks(&self, root: &OwnedEventId) -> bool {
        self.imp()
            .panel_thread_root
            .borrow()
            .as_ref()
            .is_some_and(|shown| shown != root)
            && self.imp().thread_chat.has_recording()
    }
}

fn back_to_room_label(room: &str) -> String {
    if room.trim().is_empty() {
        return gettextrs::gettext("Back to room");
    }
    gettextrs::gettext("Back to {room}").replace("{room}", room)
}

fn member_prefix(count: u64) -> String {
    if count == 0 {
        return String::new();
    }
    crate::domain::counts::members(count)
}

#[cfg(test)]
mod tests;
