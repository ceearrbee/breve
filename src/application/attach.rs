//! Attaches a new window to a client that is still running after the last window closed. The
//! window reuses the client, sync and listeners instead of starting new ones.

use super::*;

impl MatrixClientApplication {
    pub(super) fn start_session(&self, window: &MatrixClientWindow, client: Client) {
        self.imp().session.replace(Some(client.clone()));
        // Runs on sign-in and restore. Installs that predate the record get one.
        super::link_profile::note_account(&client);
        crate::chat::begin_drafts(&client);
        crate::matrix::set_session_active(true);
        crate::gif::saved::set_client(client.clone());
        crate::domain::spaces_store::set_client(client.clone(), || {
            emit(Signal::SpaceOrder);
        });
        crate::contacts::set_client(client.clone());
        crate::saved::set_client(client.clone());
        crate::shell::settings_sync::set_client(client.clone());
        // Most-used emoji, in Element's format.
        crate::domain::recent_emoji::set_client(client.clone());
        // Media and invite avatar settings, shared with Element.
        crate::matrix::media_preview::set_client(client.clone(), || {
            emit(Signal::MediaPreview);
        });
        crate::matrix::set_names_client(client.clone());
        // Element's per-room link preview setting.
        crate::matrix::watch_preview_settings(&client);
        self.watch_session_expiry(&client);
        self.listen_for_verification(&client);
        self.attach_window(window, &client);
        self.begin_sync(client);
    }

    pub(super) fn reattach(&self, window: &MatrixClientWindow, client: &Client) {
        self.attach_window(window, client);
        let imp = self.imp();
        if imp.room_feed.borrow().is_none() && !imp.sync_starting.get() {
            // The start failed before the last window closed, so this offers a retry.
            window.roster_view().show_sync_failed();
        }
    }

    fn attach_window(&self, window: &MatrixClientWindow, client: &Client) {
        // Before `show_session`, which picks Home or the last room by the number of conversations
        // to reopen. The replay opens them later.
        let reopened = self.reopen_saved_rooms();
        if reopened > 0 {
            tracing::info!(reopened, "reopening saved conversations");
        }
        window.show_session(reopened);
        let roster = window.roster_view();
        roster.set_account(client);
        self.hold_for_window(window, roster.watch_first_steps(client));
        self.hold_for_window(window, roster.watch_requests(client));
        self.drain_pending_uris();
        self.connect_roster_opens(&roster);
        if let Some(connection) = self.imp().shown_connection.get() {
            roster.show_connection(connection);
        }
        // Mentions that arrived while no window was open, or in the last one that closed.
        roster.mark_mentions(self.imp().mentions.unseen());
        self.offer_waiting_verifications(window);
        self.bind_room_feed(window);
    }

    pub(super) fn bind_room_feed(&self, window: &MatrixClientWindow) {
        let receiver = self
            .imp()
            .room_feed
            .borrow()
            .as_ref()
            .map(crate::matrix::RoomFeed::attach);
        let Some(receiver) = receiver else {
            return;
        };
        window.roster_view().bind(receiver);
        let service = self.imp().sync_service.borrow().clone();
        if let Some(service) = service {
            self.drive_list_loaded(window, &service);
        }
    }

    pub(super) fn hold_for_window(
        &self,
        window: &MatrixClientWindow,
        future: glib::JoinHandle<()>,
    ) {
        let source = future.source().clone();
        self.imp().session_futures.borrow_mut().push(future);
        self.imp()
            .window_sources
            .borrow_mut()
            .push((window.downgrade(), source));
    }

    /// Stops this window's tasks. The session continues for the next window.
    pub(super) fn release_window(&self, window: &MatrixClientWindow) {
        window.roster_view().stop_session_tasks();
        let imp = self.imp();
        let mut gone = Vec::new();
        imp.window_sources.borrow_mut().retain(|(held, source)| {
            let keep = held.upgrade().is_some_and(|held| &held != window);
            if !keep {
                gone.push(source.clone());
            }
            keep
        });
        // The handle owns the future, so destroying the source alone doesn't end it.
        let ended: Vec<_> = {
            let mut futures = imp.session_futures.borrow_mut();
            let (ended, kept) = futures
                .drain(..)
                .partition(|held| gone.contains(held.source()));
            *futures = kept;
            ended
        };
        for future in ended {
            future.abort();
        }
    }

    // A request that arrives with no window open waits for the next one.
    fn listen_for_verification(&self, client: &Client) {
        let mut incoming = crate::matrix::listen_incoming(client);
        self.imp().waiting_verifications.borrow_mut().clear();
        self.spawn_session_future(weak!(self as app, async move {
            while let Some(request) = incoming.recv().await {
                if let Some(window) = app.roster_window() {
                    app.offer_verification(&window, request);
                } else {
                    tracing::info!("verification request queued until window opens");
                    wait_for_window(&mut app.imp().waiting_verifications.borrow_mut(), request);
                }
            }
        }));
    }

    fn offer_waiting_verifications(&self, window: &MatrixClientWindow) {
        let waiting = self.imp().waiting_verifications.take();
        for request in still_open(waiting, std::time::Instant::now()) {
            self.offer_verification(window, request);
        }
    }

    // One dialog per sender, rate-limited: any room member can send requests.
    fn offer_verification(
        &self,
        window: &MatrixClientWindow,
        request: crate::matrix::IncomingVerification,
    ) {
        let Some(client) = self.imp().session.borrow().clone() else {
            return;
        };
        let gate = self.imp().verification_gate.clone();
        let sender = request.user_id.to_string();
        if !gate
            .borrow_mut()
            .admit(&sender, request.own, std::time::Instant::now())
        {
            tracing::info!("verification request ignored, too soon after another");
            return;
        }
        let closed = move || gate.borrow_mut().closed(&sender);
        present_incoming_verification(window, client, request, closed);
    }
}

// Cap on requests kept while no window is open. Any room member can send many.
const WAITING_VERIFICATIONS: usize = 4;

// How long a request waits for a window. The SDK ends a request after ten minutes.
const WAITING_FOR: std::time::Duration = std::time::Duration::from_mins(9);

pub(crate) type Waiting = (crate::matrix::IncomingVerification, std::time::Instant);

fn wait_for_window(waiting: &mut Vec<Waiting>, request: crate::matrix::IncomingVerification) {
    waiting.retain(|(held, _)| held.user_id != request.user_id);
    waiting.push((request, std::time::Instant::now()));
    if waiting.len() > WAITING_VERIFICATIONS {
        // Drop other users' requests first, so a flood can't push out our own device.
        let oldest = waiting.iter().position(|(held, _)| !held.own).unwrap_or(0);
        waiting.remove(oldest);
    }
}

fn still_open(
    waiting: Vec<Waiting>,
    now: std::time::Instant,
) -> Vec<crate::matrix::IncomingVerification> {
    waiting
        .into_iter()
        .filter(|(_, came)| now.saturating_duration_since(*came) < WAITING_FOR)
        .map(|(request, _)| request)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reattach_starts_no_second_sync() {
        skip_without_gtk!();
        let app = MatrixClientApplication::new(
            "io.github.ceearrbee.Breve.Test",
            gio::ApplicationFlags::NON_UNIQUE,
        );
        let client = crate::test_support::offline_client();
        let (feed, mut requests) = crate::matrix::RoomFeed::for_test();
        app.imp().session.replace(Some(client.clone()));
        app.imp().room_feed.replace(Some(feed));
        super::super::teardown::steps::take();

        let window = MatrixClientWindow::new(&app);
        app.reattach(&window, &client);

        assert!(
            !super::super::teardown::steps::take().contains(&"sync started"),
            "reattaching started sync again"
        );
        let sender = requests
            .try_recv()
            .expect("the window should take the held list");
        crate::test_support::pump();
        assert!(!sender.is_closed(), "held list read");
    }

    #[test]
    fn closing_window_ends_its_futures() {
        skip_without_gtk!();
        let app = MatrixClientApplication::new(
            "io.github.ceearrbee.Breve.Test",
            gio::ApplicationFlags::NON_UNIQUE,
        );
        let window = MatrixClientWindow::new(&app);
        let held = std::rc::Rc::new(());
        let inside = held.clone();
        app.hold_for_window(
            &window,
            glib::spawn_future_local(async move {
                std::future::pending::<()>().await;
                drop(inside);
            }),
        );
        crate::test_support::pump();
        assert_eq!(std::rc::Rc::strong_count(&held), 2, "the future is alive");
        app.release_window(&window);
        crate::test_support::pump();
        assert_eq!(std::rc::Rc::strong_count(&held), 1, "the future is dropped");
    }

    #[test]
    fn session_ends_without_window() {
        // Ending a session deletes decrypted files in the user cache. Isolate the directories
        // before GTK starts: GLib reads them once.
        let _dirs = crate::test_support::isolate_user_dirs();
        skip_without_gtk!();
        let app = MatrixClientApplication::new(
            "io.github.ceearrbee.Breve.Test",
            gio::ApplicationFlags::NON_UNIQUE,
        );
        let (feed, _requests) = crate::matrix::RoomFeed::for_test();
        app.imp().room_feed.replace(Some(feed));
        app.imp().sync_starting.set(true);
        app.end_session(None, super::super::teardown::Ending::Expired);
        assert!(app.imp().room_feed.borrow().is_none());
        assert!(!app.imp().sync_starting.get());
    }

    #[test]
    fn next_window_explains_unseen_expiry() {
        skip_without_gtk!();
        let app = MatrixClientApplication::new(
            "io.github.ceearrbee.Breve.Test",
            gio::ApplicationFlags::NON_UNIQUE,
        );
        let window = MatrixClientWindow::new(&app);
        assert!(!app.explain_unseen_expiry(&window), "nothing waits");
        app.imp().expired_unseen.replace(Some((
            Some("@alice:example.org".to_owned()),
            Some("https://localhost/".to_owned()),
        )));
        assert!(app.explain_unseen_expiry(&window));
        assert!(!app.explain_unseen_expiry(&window), "explained only once");
    }

    fn request(user: &str, flow: &str) -> crate::matrix::IncomingVerification {
        crate::matrix::IncomingVerification {
            user_id: matrix_sdk::ruma::OwnedUserId::try_from(user).expect("a user ID"),
            flow_id: flow.to_owned(),
            own: false,
            name: None,
        }
    }

    #[test]
    fn waiting_requests_are_limited() {
        let mut waiting = Vec::new();
        wait_for_window(&mut waiting, request("@alice:example.org", "1"));
        wait_for_window(&mut waiting, request("@alice:example.org", "2"));
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].0.flow_id, "2", "newest per sender");
        for n in 0..10 {
            wait_for_window(&mut waiting, request(&format!("@u{n}:example.org"), "x"));
        }
        assert_eq!(waiting.len(), WAITING_VERIFICATIONS);
        assert_eq!(
            waiting.last().map(|r| r.0.user_id.as_str()),
            Some("@u9:example.org")
        );
    }

    #[test]
    fn flood_keeps_own_request() {
        let mut waiting = Vec::new();
        let mut own = request("@me:example.org", "mine");
        own.own = true;
        wait_for_window(&mut waiting, own);
        for n in 0..10 {
            wait_for_window(&mut waiting, request(&format!("@u{n}:example.org"), "x"));
        }
        assert_eq!(waiting.len(), WAITING_VERIFICATIONS);
        assert!(waiting.iter().any(|(held, _)| held.flow_id == "mine"));
    }

    #[test]
    fn expired_request_not_offered() {
        let mut waiting = Vec::new();
        wait_for_window(&mut waiting, request("@alice:example.org", "1"));
        let now = std::time::Instant::now();
        assert_eq!(still_open(waiting.clone(), now).len(), 1);
        assert!(still_open(waiting, now + WAITING_FOR).is_empty());
    }

    #[test]
    fn closed_window_releases_room_list() {
        skip_without_gtk!();
        let app = MatrixClientApplication::new(
            "io.github.ceearrbee.Breve.Test",
            gio::ApplicationFlags::NON_UNIQUE,
        );
        let window = MatrixClientWindow::new(&app);
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        window.roster_view().bind(rx);
        crate::test_support::pump();
        assert!(!tx.is_closed(), "list reader open");
        app.release_window(&window);
        crate::test_support::pump();
        assert!(tx.is_closed(), "list reader closed");
    }
}
