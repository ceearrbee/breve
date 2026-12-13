//! A thread in its room's side panel or taking over the tab's main chat, plus the look of a
//! single conversation. Either way the header, member list and tools belong to the room.

use super::*;
use crate::support::widgets::SetClass;

impl RoomTab {
    pub(crate) fn new_thread(room: &RoomObject, root_id: OwnedEventId) -> Self {
        let tab = Self::new(room);
        tab.imp().thread_tab.set(true);
        tab.show_thread_as_main(root_id);
        tab
    }

    /// Call again when the app skin changes, as a tab that follows the app carries the skin's
    /// class.
    pub(crate) fn apply_room_look(&self) {
        let room_id = self.room_id();
        for (id, _) in crate::appearance::ROOM_TINTS {
            self.remove_css_class(&format!("room-tint-{id}"));
        }
        let chosen = crate::settings::room_chat_colour(&room_id);
        if let Some(class) = chosen.as_deref().and_then(crate::appearance::tint_class) {
            self.add_css_class(&class);
        }
        for id in crate::appearance::SKIN_IDS {
            self.remove_css_class(&format!("room-skin-{id}"));
        }
        // Low performance mode removes the skin and the room's background image.
        let low = crate::support::performance::active();
        let own = crate::settings::room_skin(&room_id).filter(|_| !low);
        let app_skin = crate::appearance::app_skin();
        if let Some(class) = crate::appearance::effective_room_skin(own.as_deref(), &app_skin)
            .and_then(crate::appearance::room_skin_class)
        {
            self.add_css_class(&class);
        }
        // The CSS rule for the background image is registered on the display under a
        // class specific to this conversation. The tab only adds the class.
        let background = crate::appearance::background_class(&room_id);
        self.set_class(
            &background,
            !low && crate::settings::room_background(&room_id).is_some_and(|path| !path.is_empty()),
        );
    }

    pub(crate) fn is_thread(&self) -> bool {
        self.imp().thread_root.borrow().is_some()
    }

    /// False for a tab opened as a thread until it goes back to the room. True for a room tab that
    /// shows a thread in its main chat, and opening the room raises it.
    pub(crate) fn is_room_view(&self) -> bool {
        !self.imp().thread_tab.get()
    }

    pub(crate) fn view_number(&self) -> u32 {
        self.imp().view.get()
    }

    pub(crate) fn set_view_number(&self, view: u32) {
        self.imp().view.set(view);
    }

    /// Root event of the thread in this tab's main chat, which saved tab records store.
    pub(crate) fn thread_root(&self) -> Option<String> {
        self.imp()
            .thread_root
            .borrow()
            .as_ref()
            .map(ToString::to_string)
    }

    /// Closes the panel, as one thread on screen is enough. One question covers the panel's
    /// recording and the main chat's. Cancel keeps both.
    pub(super) fn send_thread_to_main(&self) {
        let imp = self.imp();
        let (Some(thread), Some(holder)) = (
            imp.panel_thread_root.borrow().clone(),
            imp.room.borrow().clone(),
        ) else {
            return;
        };
        if !imp
            .chat_view
            .loses_recording_on_open(&holder, Some(&thread))
        {
            self.after_leaving_panel_recording(Self::move_thread_to_main);
            return;
        }
        let body = if imp.thread_chat.has_recording() {
            gettextrs::gettext("Moving the thread deletes both unsent voice messages.")
        } else {
            gettextrs::gettext("Opening a conversation deletes the unsent voice message.")
        };
        let tab = self.downgrade();
        crate::support::widgets::confirm(
            self,
            &gettextrs::gettext("Delete the Recording?"),
            &body,
            &gettextrs::gettext("Delete"),
            move || {
                let Some(tab) = tab.upgrade() else {
                    return;
                };
                // Checked before anything is deleted, as another thread may have opened.
                if tab.imp().panel_thread_root.borrow().as_ref() != Some(&thread) {
                    return;
                }
                tab.imp().chat_view.delete_recording();
                tab.imp().thread_chat.delete_recording();
                tab.move_thread_to_main();
            },
        );
    }

    fn move_thread_to_main(&self) {
        let root = self.imp().panel_thread_root.borrow().clone();
        if let Some(root) = root {
            self.close_thread_panel();
            self.show_thread_as_main(root);
        }
    }

    pub(super) fn send_thread_to_window(&self) {
        // Checked before the question, so a move that can't happen deletes nothing.
        if self.imp().room.borrow().is_none() || self.app().is_none() {
            return;
        }
        self.after_leaving_panel_recording(Self::move_thread_to_window);
    }

    fn move_thread_to_window(&self) {
        let thread = self.imp().panel_thread_root.borrow().clone();
        let holder = self.imp().room.borrow().clone();
        let (Some(thread), Some(holder), Some(app)) = (thread, holder, self.app()) else {
            return;
        };
        crate::chat_window::open_thread_window(&app, &holder, thread);
        self.close_thread_panel();
    }

    fn app(&self) -> Option<gtk::Application> {
        self.root()
            .and_downcast::<gtk::Window>()
            .and_then(|window| window.application())
    }

    pub(super) fn open_another_view(&self) {
        crate::chat_window::open_another_view_beside(self);
    }

    pub(crate) fn show_thread_as_main(&self, root_id: OwnedEventId) {
        let Some(room) = self.imp().room.borrow().clone() else {
            return;
        };
        self.imp().thread_root.replace(Some(root_id.clone()));
        self.imp()
            .main_thread_back_content
            .set_label(&back_to_room_label(&room.display_name()));
        self.imp().main_thread_back.set_visible(true);
        self.watch_thread_counts(&room, root_id.clone());
        self.imp().chat_view.open_thread(&room, root_id);
        crate::chat_window::refresh_tab_title(self);
    }

    pub(crate) fn back_to_the_room(&self) {
        let Some(room) = self.imp().room.borrow().clone() else {
            return;
        };
        if self.imp().thread_tab.get() && self.raise_the_room_tab(&room.room_id()) {
            return;
        }
        self.imp().thread_root.replace(None);
        self.stop_thread_counts();
        self.imp().thread_tab.set(false);
        self.imp().main_thread_back.set_visible(false);
        self.imp().chat_view.open(&room);
        crate::chat_window::refresh_tab_title(self);
    }

    fn raise_the_room_tab(&self, room_id: &str) -> bool {
        let Some(app) = self
            .root()
            .and_downcast::<gtk::Window>()
            .and_then(|window| window.application())
        else {
            return false;
        };
        let held = crate::chat_window::room_tab_anywhere(&app.windows(), room_id, None)
            .filter(|(_, tab)| tab != self);
        let Some((window, tab)) = held else {
            return false;
        };
        crate::chat_window::raise_tab(&window, &tab);
        if let Some(view) = self
            .ancestor(adw::TabView::static_type())
            .and_downcast::<adw::TabView>()
        {
            view.close_page(&view.page(self));
        }
        true
    }

    /// Does nothing for a tab that opened as a thread, as it has no room timeline.
    pub(crate) fn show_room_timeline(&self) {
        if self.is_thread() && self.is_room_view() {
            self.back_to_the_room();
        }
    }

    pub(super) fn close_thread_panel(&self) {
        self.leave_panel_thread();
        self.imp().side_split.set_show_sidebar(false);
    }

    /// Runs `then` now, or once the user agrees to delete the panel thread's unsent voice message.
    pub(super) fn after_leaving_panel_recording(&self, then: impl Fn(&Self) + 'static) {
        let imp = self.imp();
        if imp.panel_thread_root.borrow().is_none() || !imp.thread_chat.has_recording() {
            then(self);
            return;
        }
        let shown = imp.panel_thread_root.borrow().clone();
        let (tab, asked) = (self.downgrade(), self.downgrade());
        imp.thread_chat.after_deleting_recording(
            &gettextrs::gettext("Leaving the thread deletes the unsent voice message."),
            move |_| {
                asked
                    .upgrade()
                    .is_some_and(|tab| *tab.imp().panel_thread_root.borrow() == shown)
            },
            move |_| {
                if let Some(tab) = tab.upgrade() {
                    then(&tab);
                }
            },
        );
    }

    pub(super) fn leave_panel_thread(&self) {
        let imp = self.imp();
        let held = imp.panel_thread_root.take();
        imp.thread_menu.set_visible(false);
        imp.thread_follow.set_visible(false);
        if held.is_some() {
            imp.thread_chat.shutdown();
        }
        imp.thread_inner.set_visible_child_name("list");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_back_forgets_thread() {
        skip_without_gtk!();
        let tab: RoomTab = glib::Object::new();
        let imp = tab.imp();
        let root = OwnedEventId::try_from("$root:example.org").expect("a valid event id");
        imp.panel_thread_root.replace(Some(root));
        imp.thread_menu.set_visible(true);
        imp.side_split.set_show_sidebar(true);
        imp.side_stack.set_visible_child_name("thread");
        imp.thread_inner.set_visible_child_name("chat");

        imp.thread_back.emit_clicked();
        assert!(imp.panel_thread_root.borrow().is_none());
        assert!(!imp.thread_menu.is_visible());
        assert_eq!(
            imp.thread_inner.visible_child_name().as_deref(),
            Some("list")
        );
    }

    #[test]
    fn main_composer_hides_under_thread() {
        use super::super::panels::is_main_composer_visible;
        assert!(!is_main_composer_visible(
            true,
            Some("thread"),
            Some("chat")
        ));
        assert!(is_main_composer_visible(true, Some("thread"), Some("list")));
        assert!(is_main_composer_visible(
            true,
            Some("participants"),
            Some("chat")
        ));
        assert!(is_main_composer_visible(
            true,
            Some("widgets"),
            Some("chat")
        ));
        assert!(is_main_composer_visible(
            false,
            Some("thread"),
            Some("chat")
        ));
    }

    type Exit = (&'static str, fn(&RoomTab));

    fn tab_holding_a_thread_recording() -> (adw::Window, RoomTab) {
        let (window, tab) = tab_with_panel_thread(true);
        tab.imp().thread_chat.hold_test_recording();
        (window, tab)
    }

    // A tab with a room and thread A in its panel, in a window of the app if `in_app`.
    fn tab_with_panel_thread(in_app: bool) -> (adw::Window, RoomTab) {
        let tab: RoomTab = glib::Object::new();
        let window = adw::Window::new();
        if in_app {
            window.set_application(Some(&crate::test_support::test_app()));
        }
        window.set_content(Some(&tab));
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        tab.imp().room.replace(Some(room));
        tab.imp()
            .panel_thread_root
            .replace(Some(thread("$a:example.org")));
        tab.imp().thread_inner.set_visible_child_name("chat");
        (window, tab)
    }

    fn thread(id: &str) -> OwnedEventId {
        OwnedEventId::try_from(id).expect("a valid event id")
    }

    fn answer(window: &adw::Window, response: &str) {
        let dialog = window
            .visible_dialog()
            .and_downcast::<adw::AlertDialog>()
            .expect("the question shows");
        dialog.emit_by_name::<()>("response", &[&response]);
        dialog.force_close();
    }

    #[test]
    fn quit_and_expiry_save_thread_recording() {
        let _cache = crate::test_support::isolate_user_dirs();
        skip_without_gtk!();
        crate::chat::test_kept::begin_session("@me:example.org");
        let dir = tempfile::tempdir().expect("a temporary directory");
        let file = dir.path().join("take.ogg");
        std::fs::write(&file, b"opus").expect("a write");
        let tab: RoomTab = glib::Object::new();
        tab.imp().thread_chat.hold_test_thread_recording_file(
            "!r:example.org",
            "$a:example.org",
            &file,
        );
        tab.keep_stopped_recordings();
        let key = crate::chat::test_kept::key("!r:example.org", Some("$a:example.org"));
        assert!(crate::chat::test_kept::has(&key));

        let again = dir.path().join("again.ogg");
        std::fs::write(&again, b"opus").expect("a write");
        let tab: RoomTab = glib::Object::new();
        tab.imp().thread_chat.hold_test_thread_recording_file(
            "!s:example.org",
            "$b:example.org",
            &again,
        );
        tab.keep_recordings_across_expiry();
        let key = crate::chat::test_kept::key("!s:example.org", Some("$b:example.org"));
        assert!(crate::chat::test_kept::has(&key));
    }

    #[test]
    fn back_with_recording_asks_first() {
        skip_without_gtk!();
        let (window, tab) = tab_holding_a_thread_recording();
        tab.imp().thread_back.emit_clicked();
        assert!(tab.imp().panel_thread_root.borrow().is_some());
        answer(&window, "cancel");
        assert!(tab.imp().thread_chat.has_recording(), "Cancel keeps it");
        assert!(tab.imp().panel_thread_root.borrow().is_some());

        tab.imp().thread_back.emit_clicked();
        answer(&window, "confirm");
        assert!(!tab.imp().thread_chat.has_recording());
        assert!(tab.imp().panel_thread_root.borrow().is_none());
    }

    #[test]
    fn thread_exit_asks_about_recording() {
        skip_without_gtk!();
        let exits: [Exit; 3] = [
            ("threads", RoomTab::open_threads_panel),
            ("thread-main", RoomTab::send_thread_to_main),
            ("thread-window", RoomTab::send_thread_to_window),
        ];
        for (name, leave) in exits {
            let (window, tab) = tab_holding_a_thread_recording();
            leave(&tab);
            assert!(tab.imp().thread_chat.has_recording(), "{name} kept it");
            assert!(tab.imp().panel_thread_root.borrow().is_some(), "{name}");
            answer(&window, "cancel");
        }
    }

    #[test]
    fn cancel_leaves_panel_on_old_thread() {
        skip_without_gtk!();
        let (window, tab) = tab_holding_a_thread_recording();
        tab.open_thread_panel(thread("$b:example.org"));
        answer(&window, "cancel");
        assert_eq!(
            tab.imp().panel_thread_root.borrow().as_ref(),
            Some(&thread("$a:example.org"))
        );
        assert!(tab.imp().thread_chat.has_recording());
    }

    #[test]
    fn unavailable_window_move_preserves_recording() {
        skip_without_gtk!();
        let (window, tab) = tab_with_panel_thread(false);
        tab.imp().thread_chat.hold_test_recording();
        tab.send_thread_to_window();
        assert!(window.visible_dialog().is_none(), "no app, no question");
        assert!(tab.imp().thread_chat.has_recording());
    }

    #[test]
    fn main_recording_asked_before_close() {
        skip_without_gtk!();
        let (window, tab) = tab_with_panel_thread(true);
        tab.imp().chat_view.hold_test_recording();
        tab.send_thread_to_main();
        answer(&window, "cancel");
        assert!(tab.imp().chat_view.has_recording());
        assert!(tab.imp().panel_thread_root.borrow().is_some());
        assert!(tab.imp().thread_root.borrow().is_none());
    }

    #[test]
    fn two_recordings_ask_once() {
        skip_without_gtk!();
        let (window, tab) = tab_holding_a_thread_recording();
        tab.imp().chat_view.hold_test_recording();
        tab.send_thread_to_main();
        answer(&window, "cancel");
        assert!(tab.imp().thread_chat.has_recording(), "Cancel keeps both");
        assert!(tab.imp().chat_view.has_recording());

        tab.send_thread_to_main();
        let body = window
            .visible_dialog()
            .and_downcast::<adw::AlertDialog>()
            .map(|dialog| dialog.body());
        assert!(body.is_some_and(|body| body.contains("both")));
        answer(&window, "confirm");
        assert!(window.visible_dialog().is_none());
        assert!(!tab.imp().thread_chat.has_recording());
        assert!(!tab.imp().chat_view.has_recording());
        let moved = tab.imp().thread_root.borrow().clone();
        assert_eq!(moved, Some(thread("$a:example.org")));
    }

    #[test]
    fn cancel_drops_other_thread_reply() {
        skip_without_gtk!();
        let (window, tab) = tab_holding_a_thread_recording();
        tab.reply_in_thread(thread("$b:example.org"), thread("$m:example.org"));
        answer(&window, "cancel");
        assert!(tab.imp().thread_chat.take_reply().is_none());
    }

    #[test]
    fn reopening_shown_thread_never_asks() {
        skip_without_gtk!();
        let (_runtime, _server, room) = crate::test_support::mock_room();
        let (window, tab) = tab_with_panel_thread(true);
        tab.imp().room.replace(Some(RoomObject::new(&room)));
        tab.imp().thread_chat.hold_test_microphone();
        tab.open_thread_panel(thread("$a:example.org"));
        assert!(window.visible_dialog().is_none());
        assert!(tab.imp().thread_chat.has_recording());
    }

    #[test]
    fn main_move_without_panel_silent() {
        skip_without_gtk!();
        let (window, tab) = tab_with_panel_thread(true);
        tab.imp().panel_thread_root.replace(None);
        tab.imp().chat_view.hold_test_recording();
        tab.send_thread_to_main();
        assert!(window.visible_dialog().is_none());
        assert!(tab.imp().chat_view.has_recording());
    }

    #[test]
    fn move_to_main_keeps_recording() {
        skip_without_gtk!();
        // A room with an SDK room lets open_thread run past its early return.
        let (_runtime, _server, room) = crate::test_support::mock_room();
        let (window, tab) = tab_with_panel_thread(true);
        tab.imp().room.replace(Some(RoomObject::new(&room)));
        let main = tab.imp().chat_view.get();
        main.imp().room.replace(tab.imp().room.borrow().clone());
        main.imp()
            .thread_root
            .replace(Some(thread("$a:example.org")));
        main.hold_test_recording();
        tab.send_thread_to_main();
        assert!(window.visible_dialog().is_none());
        assert!(main.has_recording());
        let moved = tab.imp().thread_root.borrow().clone();
        assert_eq!(moved, Some(thread("$a:example.org")));
    }

    #[test]
    fn main_move_drops_after_switch() {
        skip_without_gtk!();
        let (window, tab) = tab_with_panel_thread(true);
        tab.imp().chat_view.hold_test_recording();
        tab.send_thread_to_main();
        tab.imp()
            .panel_thread_root
            .replace(Some(thread("$b:example.org")));
        answer(&window, "confirm");
        assert!(tab.imp().thread_root.borrow().is_none());
        assert!(tab.imp().chat_view.has_recording());
    }

    #[test]
    fn leave_drops_after_panel_change() {
        skip_without_gtk!();
        let (window, tab) = tab_holding_a_thread_recording();
        tab.imp().thread_back.emit_clicked();
        tab.imp()
            .panel_thread_root
            .replace(Some(thread("$b:example.org")));
        answer(&window, "confirm");
        assert!(tab.imp().thread_chat.has_recording());
        assert!(tab.imp().panel_thread_root.borrow().is_some());
    }
}
