//! Sync for the session, and the streams it feeds on the GTK thread. A failed start or a lost
//! connection shows on the connection chip, and its button (`app.reconnect`) starts sync again.

use super::*;

impl MatrixClientApplication {
    /// On failure the connection chip says so, and its button calls this again.
    pub(super) fn begin_sync(&self, client: Client) {
        #[cfg(test)]
        super::teardown::steps::note("sync started");
        if let Some(window) = self.roster_window() {
            window
                .roster_view()
                .show_connection(crate::matrix::connection::Connection::Online);
        }
        self.imp().shown_connection.set(None);
        crate::shell::connection::forget();
        let generation = crate::matrix::current_session_generation();
        self.imp().sync_starting.set(true);
        glib::spawn_future_local(weak!(self as app, async move {
            let notifications_enabled = app.imp().notifications_enabled.clone();
            let notification_show_content = app.imp().notification_show_content.clone();
            let call_notices = app.imp().call_notices.clone();
            let started = crate::support::runtime::spawn_tokio_try(crate::matrix::start(
                client,
                crate::settings::PRESENCE.get(),
                notifications_enabled,
                notification_show_content,
                call_notices,
                generation,
            ))
            .await;
            if crate::matrix::session_is(generation) {
                app.imp().sync_starting.set(false);
            }
            match started {
                // The user signed out during the start. This service belongs to a client that no
                // longer exists and must not sync or fill the next buddy list.
                Ok((service, ..)) if !crate::matrix::session_is(generation) => {
                    crate::support::runtime::spawn_detached(async move {
                        crate::matrix::stop(&service).await;
                    });
                }
                Ok((
                    service,
                    feed,
                    open_receiver,
                    sound_receiver,
                    mention_receiver,
                    typing_receiver,
                )) => {
                    app.drive_connection(&service);
                    app.imp().sync_service.replace(Some(service));
                    app.imp().room_feed.replace(Some(feed));
                    // Conversations reopened at startup asked for subscriptions before the
                    // service existed.
                    app.flush_room_subscriptions();
                    if let Some(window) = app.roster_window() {
                        app.bind_room_feed(&window);
                    }
                    app.drive_notification_clicks(open_receiver, generation);
                    app.drive_notification_sounds(sound_receiver);
                    app.drive_mentions(mention_receiver);
                    app.drive_typing(typing_receiver);
                    app.backfill_mentions();
                }
                // A start from an ended session must not report into the next session.
                Err(_) if !crate::matrix::session_is(generation) => {}
                Err(error) => {
                    tracing::warn!(%error, "failed to start sync");
                    if let Some(window) = app.roster_window() {
                        window.roster_view().show_sync_failed();
                    }
                }
            }
        }));
    }

    // When the connection comes back, reload the profile and the mentions, which a start without
    // a network couldn't read.
    fn drive_connection(&self, service: &SyncService) {
        use crate::matrix::connection::{reconnected, Connection, Update};
        let mut receiver = crate::matrix::connection::watch(service);
        self.spawn_session_future(weak!(self as app, async move {
            let mut before = Connection::Online;
            let mut seen = Connection::Online;
            while let Some(update) = receiver.recv().await {
                let connection = match update {
                    Update::Seen(connection) => {
                        crate::shell::connection::record(connection);
                        // An expired sliding-sync session (`M_UNKNOWN_POS`) drops the room
                        // subscriptions in the SDK.
                        if reconnected(seen, connection) {
                            app.flush_room_subscriptions();
                        }
                        seen = connection;
                        continue;
                    }
                    Update::Banner(connection) => connection,
                };
                app.imp().shown_connection.set(Some(connection));
                if let Some(window) = app.roster_window() {
                    window.roster_view().show_connection(connection);
                }
                if reconnected(before, connection) {
                    crate::application::emit(crate::application::Signal::Profile);
                    app.backfill_mentions();
                    // A send that failed while offline stopped its room's send queue.
                    let client = app.imp().session.borrow().clone();
                    if let Some(client) = client {
                        crate::support::runtime::spawn_detached(crate::matrix::resume_sending(
                            client,
                        ));
                    }
                }
                before = connection;
            }
        }));
    }

    /// Registers `app.reconnect`, the connection chip's button. Restarts the sync service, or
    /// starts sync from scratch if there is none.
    pub(super) fn setup_reconnect_action(&self) {
        let action = gio::SimpleAction::new("reconnect", None);
        action.connect_activate(weak!(self as app, move |_, _| app.reconnect()));
        self.add_action(&action);
    }

    /// Restarts a quiet sync when the network comes back, for example after a suspend. The old long
    /// poll died with the connection, and without this the watchdog would wait out its whole
    /// limit. A sync that answered within the limit is left alone.
    pub(super) fn watch_the_network(&self) {
        gio::NetworkMonitor::default().connect_network_changed(weak!(
            self as app,
            move |_, available| {
                if !available {
                    return;
                }
                let service = app.imp().sync_service.borrow().clone();
                if let Some(service) = service {
                    crate::support::runtime::spawn_detached(async move {
                        crate::matrix::heartbeat::wake(&service).await;
                    });
                }
            }
        ));
    }

    fn reconnect(&self) {
        let service = self.imp().sync_service.borrow().clone();
        if let Some(service) = service {
            crate::support::runtime::spawn_detached(async move {
                crate::matrix::heartbeat::restart(&*service).await;
            });
            return;
        }
        if self.imp().sync_starting.get() {
            return;
        }
        let Some(client) = self.imp().session.borrow().clone() else {
            return;
        };
        self.begin_sync(client);
    }

    // Silent in the focused conversation and when the sound is off.
    fn play_notification_cue(&self, ping: &crate::matrix::SoundPing) {
        use crate::matrix::NoticeKind;
        if let NoticeKind::Call { .. } = ping.kind {
            // A call sound plays even in the open conversation: Breve shows no call there.
            if crate::settings::CALL_SOUND.get() {
                crate::shell::sound::play(crate::shell::sound::Event::CallIn);
            }
            return;
        }
        let Some(mention) = ping.kind.message_cue() else {
            return;
        };
        let room_id = &ping.room_id;
        let focused = self.focused_room_id();
        let window_active = focused.is_some();
        if crate::shell::sound::muted_for_focused_room(
            room_id.as_str(),
            focused.as_deref(),
            window_active,
        ) {
            return;
        }
        if mention && crate::settings::MENTION_SOUND.get() {
            crate::shell::sound::play(crate::shell::sound::Event::Mention);
            return;
        }
        if !crate::settings::MESSAGE_SOUND.get() {
            return;
        }
        // In a DM, the other user's sound replaces the shared one. The room's sound comes next.
        let person = self.contact_cue(room_id);
        let room = crate::settings::room_sound(room_id.as_str());
        if let Some(name) = crate::shell::sound::message_cue(person.as_deref(), room.as_deref()) {
            crate::shell::sound::play_named(name);
            return;
        }
        crate::shell::sound::play(crate::shell::sound::Event::MessageIn);
    }

    // Sound set for the other user in a DM. Returns `None` for other rooms and for a user
    // without one.
    fn contact_cue(&self, room_id: &RoomId) -> Option<String> {
        let room = self.imp().session.borrow().clone()?.get_room(room_id)?;
        if !room.is_dm() {
            return None;
        }
        crate::contacts::sound(crate::matrix::dm_partner(&room)?.as_str())
    }

    pub(super) fn drive_notification_clicks(
        &self,
        mut receiver: crate::matrix::OpenRoomReceiver,
        generation: u64,
    ) {
        self.spawn_session_future(weak!(self as app, async move {
            while let Some(event) = receiver.recv().await {
                // A click on a notification from an ended session must not act on the next
                // session.
                if !super::notify::can_respond(generation) {
                    break;
                }
                app.handle_notification(event);
            }
        }));
    }

    pub(super) fn drive_notification_sounds(&self, mut receiver: crate::matrix::SoundReceiver) {
        self.spawn_session_future(weak!(self as app, async move {
            while let Some(ping) = receiver.recv().await {
                app.play_notification_cue(&ping);
            }
        }));
    }

    /// Feeds typing notices to the typing dots in the buddy list. A new session starts with no
    /// typists.
    pub(super) fn drive_typing(&self, mut receiver: crate::matrix::TypingNoteReceiver) {
        let store = crate::models::typing::store();
        store.clear();
        self.spawn_session_future(async move {
            while let Some(note) = receiver.recv().await {
                store.set(&note.room_id, note.typists);
            }
        });
    }

    /// Deleting a message or leaving a room removes its mentions.
    pub(super) fn drive_mentions(&self, mut receiver: crate::matrix::MentionReceiver) {
        self.spawn_session_future(weak!(self as app, async move {
            while let Some(note) = receiver.recv().await {
                if !app.imp().mentions.apply(&note) {
                    continue;
                }
                if let Some(window) = app.roster_window() {
                    window.roster_view().mark_mentions(true);
                }
            }
        }));
    }

    /// Fetched mentions count as already seen and don't light the bell.
    pub(super) fn backfill_mentions(&self) {
        let Some(client) = self.imp().session.borrow().clone() else {
            return;
        };
        let generation = crate::matrix::current_session_generation();
        crate::support::widgets::on_tokio_ok(
            self,
            async move {
                let limit = u32::try_from(crate::matrix::MENTION_LOG_CAP).unwrap_or(200);
                crate::matrix::history_mentions(&client, limit).await
            },
            move |app, entries| {
                // A page that arrives after a sign-out belongs to the old account, so ignore it.
                if crate::matrix::session_is(generation) {
                    app.imp().mentions.backfill(entries);
                }
            },
        );
    }

    /// Until the room list is ready, an empty buddy list shows its loading state. Onboarding starts
    /// after that and sees the invites and the encryption state of the first sync.
    pub(super) fn drive_list_loaded(&self, window: &MatrixClientWindow, service: &SyncService) {
        let loaded = crate::matrix::connection::list_loaded(service);
        self.hold_for_window(
            window,
            glib::spawn_future_local(glib::clone!(
                #[weak(rename_to = app)]
                self,
                #[weak]
                window,
                async move {
                    if loaded.await.is_ok() {
                        window.roster_view().set_list_loaded();
                        let client = app.imp().session.borrow().clone();
                        if let Some(client) = client {
                            crate::onboarding::begin(&window, &client);
                        }
                    }
                }
            )),
        );
    }
}
