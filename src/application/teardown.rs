//! Ends a session, for a sign-out and an expiry alike, in one place.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ending {
    /// The user signed out, so the record of open rooms and the drafts are deleted too.
    SignOut,
    /// The homeserver ended the session. The same account can sign in again and get both back.
    Expired,
}

impl MatrixClientApplication {
    /// Runs a future for the session's lifetime. `end_session` aborts it. Its channels end only
    /// after the client is gone.
    pub(super) fn spawn_session_future(
        &self,
        future: impl std::future::Future<Output = ()> + 'static,
    ) {
        let handle = glib::spawn_future_local(future);
        self.imp().session_futures.borrow_mut().push(handle);
    }

    /// Returns the sync service, which the caller stops.
    pub(super) fn end_session(
        &self,
        window: Option<&MatrixClientWindow>,
        ending: Ending,
    ) -> Option<Arc<SyncService>> {
        // Stop sending requests with the dead token, and stop each watcher of this client.
        crate::matrix::set_session_active(false);
        crate::matrix::retire_session_generation();
        // A lookup or retry of an open from this session opens nothing in the next one.
        crate::support::generation::start_open();
        // The setup is modal and its client is gone. Closing it writes no gate, so it opens again
        // after the next sign-in.
        crate::onboarding::abandon_setup();
        let mut spared = std::collections::BTreeSet::new();
        match ending {
            // Do this before the windows close, or the next account would open this account's
            // rooms.
            Ending::SignOut => {
                self.forget_open_rooms();
                crate::chat::clear_drafts();
                // Failed picture downloads depend on the account that asked. After an expiry the
                // same account comes back, so they are kept then.
                crate::models::forget_all_media_failures();
            }
            Ending::Expired => {
                self.stop_recording_open_rooms();
                // Before the sweep below, which empties the voice cache.
                spared = self.retain_open_room_recordings();
                crate::chat::keep_unsettled_voice_sends();
            }
        }
        crate::gif::saved::clear_client();
        crate::domain::spaces_store::clear_client();
        crate::contacts::clear_client();
        crate::saved::clear_client();
        crate::shell::settings_sync::clear_client();
        crate::domain::recent_emoji::clear_client();
        crate::matrix::media_preview::clear_client();
        crate::identity::index::forget_all();
        crate::models::typing::store().clear();
        crate::support::paths::sweep_decrypted_sparing(&spared);
        crate::matrix::forget_all_image_packs();
        crate::matrix::forget_notification_settings();
        // A click on a notification from this account must not act on the next account.
        crate::matrix::withdraw_notifications();
        // Memos that advance a generation as they clear. They aren't plain stores.
        crate::matrix::forget_session_memos();
        let imp = self.imp();
        imp.window_sources.borrow_mut().clear();
        for future in imp.session_futures.take() {
            future.abort();
        }
        let sync_service = imp.sync_service.take();
        imp.room_feed.replace(None);
        imp.sync_starting.set(false);
        imp.shown_connection.set(None);
        imp.waiting_verifications.borrow_mut().clear();
        imp.verification_gate
            .replace(crate::domain::verification_gate::VerificationGate::default());
        // Take the chat windows out of the map first. `close()` calls the close-request handler
        // immediately, and that handler borrows the map.
        for (_, chat_window) in imp.chat_windows.take() {
            crate::chat_window::without_asking(|| chat_window.close());
        }
        // A torn-off, moved or floating window isn't in the map, and it also holds this account's
        // decrypted messages.
        close_chat_windows(&self.windows());
        // A widget window has a driver for this client, which is dead now.
        #[cfg(any(test, feature = "web-embed"))]
        crate::widgets_embed::close_windows();
        if let Some(window) = window {
            window.close_session_pages();
        }
        crate::room_directory::window::close_open();
        crate::support::one_window::close_of_session();
        crate::shell::space_window::close_all();
        // Settings has account pages for this session.
        crate::preferences::close_signed_in();
        crate::chat::clear_sticker_removals();
        #[cfg(test)]
        steps::note("timelines closed");
        // Reset each `session_scope` store after the timelines close. A closing timeline saves
        // its position in one of them.
        crate::support::session_scope::end();
        #[cfg(test)]
        steps::note("session stores reset");
        if let Some(window) = window {
            window.roster_view().release_session_handlers();
            window.roster_view().reset_for_new_session();
        }
        imp.subscribed_rooms.borrow_mut().clear();
        self.forget_account_lists(ending);
        sync_service
    }

    // A stopped voice message survives an expiry. It is copied to a kept folder before the tabs
    // close, and its room opens with it after Sign In Again.
    fn retain_open_room_recordings(&self) -> std::collections::BTreeSet<std::path::PathBuf> {
        let mut writing = std::collections::BTreeSet::new();
        for window in self.windows() {
            for tab in crate::chat_window::room_tabs_of(&window) {
                writing.extend(tab.keep_recordings_across_expiry());
            }
        }
        writing
    }

    /// A quit by a signal can't ask. Each stopped voice message is kept for its room.
    pub(super) fn keep_stopped_recordings(&self) {
        for window in self.windows() {
            for tab in crate::chat_window::room_tabs_of(&window) {
                tab.keep_stopped_recordings();
            }
        }
    }

    // The mentions list holds message text and is cleared at both endings. The room rings stay
    // after an expiry. The same account can come back.
    fn forget_account_lists(&self, ending: Ending) {
        let imp = self.imp();
        imp.mentions.clear();
        if ending == Ending::SignOut {
            imp.recents.borrow_mut().clear();
            imp.closed_rooms.borrow_mut().clear();
        }
    }
}

#[cfg(test)]
pub(super) mod steps {
    thread_local! {
        static STEPS: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    pub(in crate::application) fn note(step: &'static str) {
        STEPS.with(|steps| steps.borrow_mut().push(step));
    }

    pub(in crate::application) fn take() -> Vec<&'static str> {
        STEPS.with(std::cell::RefCell::take)
    }
}

fn close_chat_windows(windows: &[gtk::Window]) {
    for window in windows {
        if let Some(chat_window) = window.downcast_ref::<ChatWindow>() {
            crate::chat_window::without_asking(|| chat_window.close());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;

    fn isolate() -> tempfile::TempDir {
        crate::test_support::isolate_user_dirs()
    }

    fn application() -> (MatrixClientApplication, MatrixClientWindow) {
        let app = MatrixClientApplication::new(
            "io.github.ceearrbee.Breve.Test",
            gio::ApplicationFlags::NON_UNIQUE,
        );
        let window = MatrixClientWindow::new(&app);
        (app, window)
    }

    #[test]
    fn sign_out_closes_unmapped_chat() {
        skip_without_gtk!();
        // Registered: `windows()` lists the window. An unregistered application lists none
        // and the check would pass without a close.
        let app = crate::test_support::registered_app();
        let torn = ChatWindow::new(&app);
        // A window that was never shown isn't realized, and `close` skips it.
        torn.present();
        crate::test_support::pump();
        let listed = |app: &adw::Application| {
            app.windows()
                .iter()
                .any(|w| w == torn.upcast_ref::<gtk::Window>())
        };
        assert!(listed(&app), "torn-off window listed");
        super::close_chat_windows(&app.windows());
        crate::test_support::pump();
        assert!(!listed(&app), "torn-off window closed");
    }

    #[test]
    fn quit_expiry_keep_thread_recordings() {
        let _cache = isolate();
        skip_without_gtk!();
        crate::chat::test_kept::begin_session("@me:example.org");
        let (app, _window) = application();
        app.register(gio::Cancellable::NONE).expect("registered");
        let chat = ChatWindow::new(&app);
        let dir = tempfile::tempdir().expect("a temporary directory");
        let hold = |room: &str, root: &str| {
            let file = dir.path().join(format!("{root}.ogg"));
            std::fs::write(&file, b"opus").expect("a write");
            let tab: crate::room_tab::RoomTab = glib::Object::new();
            chat.append_test_tab(&tab);
            tab.imp()
                .thread_chat
                .hold_test_thread_recording_file(room, root, &file);
        };
        let kept = |room: &str, root: &str| {
            crate::chat::test_kept::has(&crate::chat::test_kept::key(room, Some(root)))
        };
        hold("!r:example.org", "$a:example.org");
        app.keep_stopped_recordings();
        assert!(kept("!r:example.org", "$a:example.org"));
        assert!(
            !crate::chat::test_kept::has("!r:example.org"),
            "the room keeps nothing"
        );
        hold("!s:example.org", "$b:example.org");
        app.retain_open_room_recordings();
        assert!(kept("!s:example.org", "$b:example.org"));
    }

    #[test]
    fn sign_out_ends_session_futures() {
        let _cache = isolate();
        skip_without_gtk!();
        let (app, window) = application();
        let held = Rc::new(());
        let inside = held.clone();
        app.spawn_session_future(async move {
            std::future::pending::<()>().await;
            drop(inside);
        });
        crate::test_support::pump();
        assert_eq!(Rc::strong_count(&held), 2, "the future is alive");

        app.end_session(Some(&window), Ending::SignOut);
        crate::test_support::pump();
        assert_eq!(Rc::strong_count(&held), 1, "the future is dropped");
        assert!(app.imp().session_futures.borrow().is_empty());
    }

    #[test]
    fn stores_reset_after_timelines_close() {
        let _cache = isolate();
        skip_without_gtk!();
        let (app, window) = application();
        super::steps::take();
        app.end_session(Some(&window), Ending::SignOut);
        assert_eq!(
            super::steps::take(),
            ["timelines closed", "session stores reset"]
        );
    }

    fn mention(event: &str) -> crate::matrix::MentionEntry {
        crate::matrix::MentionEntry {
            sender_id: String::new(),
            room_id: matrix_sdk::ruma::OwnedRoomId::try_from("!r:example.org").unwrap(),
            room_name: "Room".to_owned(),
            sender: "Alice".to_owned(),
            body: "hello".to_owned(),
            event_id: matrix_sdk::ruma::OwnedEventId::try_from(event).unwrap(),
            timestamp_ms: 1,
            emote: false,
        }
    }

    fn fill(app: &MatrixClientApplication, window: &MatrixClientWindow) {
        app.imp().mentions.record(&mention("$a:example.org"));
        app.imp().recents.borrow_mut().record("!r:example.org");
        app.imp().closed_rooms.borrow_mut().push(reopen::ClosedTab {
            room_id: "!r:example.org".to_owned(),
            thread_root: None,
            view: 0,
        });
        window.roster_view().mark_mentions(true);
    }

    #[test]
    fn sign_out_clears_mentions_rings() {
        let _cache = isolate();
        skip_without_gtk!();
        let (app, window) = application();
        fill(&app, &window);

        app.end_session(Some(&window), Ending::SignOut);
        assert!(app.imp().mentions.snapshot().is_empty());
        assert_eq!(app.imp().recents.borrow().entries().count(), 0);
        assert!(app.imp().closed_rooms.borrow().is_empty());
        assert!(!window
            .roster_view()
            .imp()
            .mentions_button
            .has_css_class("has-mentions"));
    }

    #[test]
    fn expiry_clears_mentions_but_not_recents() {
        let _cache = isolate();
        skip_without_gtk!();
        let (app, window) = application();
        fill(&app, &window);

        app.end_session(Some(&window), Ending::Expired);
        assert!(app.imp().mentions.snapshot().is_empty());
        assert_eq!(app.imp().recents.borrow().entries().count(), 1);
        assert_eq!(app.imp().closed_rooms.borrow().len(), 1);
        assert!(!window
            .roster_view()
            .imp()
            .mentions_button
            .has_css_class("has-mentions"));
    }

    #[test]
    fn sign_out_clears_roster_client() {
        let _cache = isolate();
        skip_without_gtk!();
        let (app, window) = application();
        let roster = window.roster_view();
        roster
            .imp()
            .client
            .replace(Some(crate::test_support::offline_client()));

        app.end_session(Some(&window), Ending::SignOut);
        assert!(roster.imp().client.borrow().is_none());
    }

    #[test]
    fn sign_out_forgets_declined_invites() {
        let _cache = isolate();
        skip_without_gtk!();
        let (app, window) = application();
        crate::matrix::mark_invite_dropped("!declined:example.org");
        assert!(crate::matrix::invite_dropped("!declined:example.org"));

        app.end_session(Some(&window), Ending::SignOut);
        assert!(!crate::matrix::invite_dropped("!declined:example.org"));
    }

    #[test]
    fn each_ending_drops_session_names() {
        let _cache = isolate();
        skip_without_gtk!();
        let (app, window) = application();
        for ending in [Ending::SignOut, Ending::Expired] {
            let user = matrix_sdk::ruma::user_id!("@kept:example.org");
            crate::matrix::remember_user(user, "Kept Name");
            assert!(crate::matrix::user_display_name(user.as_str()).is_some());
            app.end_session(Some(&window), ending);
            assert_eq!(
                crate::matrix::user_display_name(user.as_str()),
                None,
                "{ending:?}"
            );
        }
    }

    #[test]
    fn ended_session_future_never_resumes() {
        use std::cell::Cell;

        let _cache = isolate();
        skip_without_gtk!();
        let (app, window) = application();
        let own_future_ran = Rc::new(Cell::new(false));
        let resumed = Rc::new(Cell::new(false));
        let (ran, after) = (own_future_ran.clone(), resumed.clone());
        let (ending_app, ending_window) = (app.clone(), window.clone());
        app.spawn_session_future(async move {
            ending_app.end_session(Some(&ending_window), Ending::Expired);
            glib::spawn_future_local(async move { ran.set(true) });
            glib::timeout_future(std::time::Duration::from_millis(10)).await;
            after.set(true);
        });
        assert!(crate::test_support::pump_until(|| own_future_ran.get()));
        // Wait long enough for the timeout above to finish, as it would for a future that can
        // resume.
        glib::MainContext::default().iteration(false);
        std::thread::sleep(std::time::Duration::from_millis(50));
        crate::test_support::pump();
        assert!(!resumed.get(), "no poll after abort");
    }
}
