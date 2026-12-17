//! Opens rooms and threads. An open raises a tab that a window already holds, in any layout, and
//! adds a tab only if none exists.

use super::*;
use crate::chat_window::Attempt;

pub(crate) mod found;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Placement {
    Docked,
    Windows(crate::settings::TabGrouping),
}

impl Placement {
    fn current() -> Self {
        if crate::settings::single_window_enabled() {
            Self::Docked
        } else {
            Self::Windows(crate::settings::tab_grouping())
        }
    }
}

impl MatrixClientApplication {
    pub(super) fn open_room(&self, room: &RoomObject) {
        self.open_room_raising(room, crate::chat_window::Raise::Now);
    }

    pub(super) fn connect_roster_opens(&self, roster: &crate::roster::RosterView) {
        roster.connect_room_activated(weak!(self as app, move |room| app.open_from_roster(&room)));
    }

    /// A pending hit lookup becomes stale once the open starts.
    pub(super) fn open_from_roster(&self, room: &RoomObject) {
        if !self.can_open(room) {
            return;
        }
        crate::support::generation::start_open();
        self.open_room(room);
    }

    // A refused open leaves the stamp unchanged.
    fn can_open(&self, room: &RoomObject) -> bool {
        self.imp().session.borrow().is_some() && room.room().is_some()
    }

    /// A session restore raises no tab until the replay ends.
    pub(crate) fn open_room_raising(&self, room: &RoomObject, raise: crate::chat_window::Raise) {
        // A buddy-list row can still be on screen while a sign-out finishes, and its room belongs
        // to a client that no longer exists.
        if self.imp().session.borrow().is_none() {
            return;
        }
        let Some(sdk_room) = room.room() else {
            return;
        };
        crate::support::metrics::reach(crate::support::metrics::Mark::RoomOpened);
        self.place_room(&self.windows(), room, raise, Placement::current());
        // Subscribe sliding sync so this room gets live events and back-pagination.
        self.subscribe_room(sdk_room.room_id());
        self.recompute_open_rooms();
    }

    pub(super) fn place_room(
        &self,
        windows: &[gtk::Window],
        room: &RoomObject,
        raise: crate::chat_window::Raise,
        placement: Placement,
    ) -> Option<gtk::Window> {
        if let Some((window, tab)) =
            crate::chat_window::room_tab_anywhere(windows, &room.room_id(), None)
        {
            if raise == crate::chat_window::Raise::Now {
                crate::chat_window::raise_tab(&window, &tab);
            }
            return Some(window);
        }
        match placement {
            Placement::Docked => {
                let window = docked_window(windows)?;
                window.open_room_embedded(room, raise);
                window.present();
                Some(window.upcast())
            }
            Placement::Windows(grouping) => {
                let window = self.ensure_chat_window(room, grouping);
                window.add_or_focus(room, raise);
                window.present();
                Some(window.upcast())
            }
        }
    }

    pub(crate) fn open_in_new_window(&self, room: &RoomObject) {
        if !self.can_open(room) {
            return;
        }
        let Some(sdk_room) = room.room() else {
            return;
        };
        crate::support::generation::start_open();
        crate::chat_window::open_room_window(self, room);
        self.subscribe_room(sdk_room.room_id());
        self.recompute_open_rooms();
    }

    /// Doesn't look for an existing tab: the user asked for a second one. A view that
    /// can't open leaves any pending hit lookup alone.
    pub(crate) fn open_another_view(&self, room: &RoomObject) {
        if !self.can_open(room) {
            return;
        }
        crate::support::generation::start_open();
        let view = crate::chat_window::free_view(&self.windows(), &room.room_id());
        self.open_view_raising(room, None, view, crate::chat_window::Raise::Now);
    }

    pub(super) fn open_view_raising(
        &self,
        room: &RoomObject,
        thread: Option<matrix_sdk::ruma::OwnedEventId>,
        view: u32,
        raise: crate::chat_window::Raise,
    ) {
        if self.imp().session.borrow().is_none() {
            return;
        }
        let Some(sdk_room) = room.room() else {
            return;
        };
        self.place_view(
            &self.windows(),
            room,
            thread,
            view,
            raise,
            Placement::current(),
        );
        self.subscribe_room(sdk_room.room_id());
        self.recompute_open_rooms();
    }

    pub(super) fn place_view(
        &self,
        windows: &[gtk::Window],
        room: &RoomObject,
        thread: Option<matrix_sdk::ruma::OwnedEventId>,
        view: u32,
        raise: crate::chat_window::Raise,
        placement: Placement,
    ) -> Option<gtk::Window> {
        let room_id = room.room_id();
        let entry = encode_tab(
            &room_id,
            thread.as_deref().map(matrix_sdk::ruma::EventId::as_str),
            view,
        );
        if let Some((window, tab)) = crate::chat_window::entry_tab_anywhere(windows, &entry) {
            if raise == crate::chat_window::Raise::Now {
                crate::chat_window::raise_tab(&window, &tab);
            }
            return Some(window);
        }
        match placement {
            Placement::Docked => {
                let window = docked_window(windows)?;
                window.add_view_embedded(room, thread, view, raise);
                window.present();
                Some(window.upcast())
            }
            Placement::Windows(grouping) => {
                let window = crate::chat_window::room_tab_anywhere(windows, &room_id, None)
                    .and_then(|(window, _)| window.downcast::<ChatWindow>().ok())
                    .unwrap_or_else(|| self.ensure_chat_window(room, grouping));
                crate::chat_window::add_view_in(&window.imp().tab_view, room, thread, view, raise);
                window.present();
                Some(window.upcast())
            }
        }
    }

    pub(crate) fn open_room_thread(
        &self,
        room: &RoomObject,
        root_id: matrix_sdk::ruma::OwnedEventId,
    ) {
        self.open_room_thread_raising(room, root_id, crate::chat_window::Raise::Now);
    }

    pub(crate) fn open_room_thread_raising(
        &self,
        room: &RoomObject,
        root_id: matrix_sdk::ruma::OwnedEventId,
        raise: crate::chat_window::Raise,
    ) {
        // A threads dialog can still be open while a sign-out finishes.
        if !self.can_open(room) {
            return;
        }
        let Some(sdk_room) = room.room() else {
            return;
        };
        self.place_thread(&self.windows(), room, root_id, raise, Placement::current());
        self.subscribe_room(sdk_room.room_id());
        self.recompute_open_rooms();
    }

    pub(super) fn place_thread(
        &self,
        windows: &[gtk::Window],
        room: &RoomObject,
        root_id: matrix_sdk::ruma::OwnedEventId,
        raise: crate::chat_window::Raise,
        placement: Placement,
    ) {
        if crate::chat_window::raise_held(windows, &room.room_id(), Some(root_id.as_str()), raise) {
            return;
        }
        match placement {
            Placement::Docked => {
                if let Some(window) = docked_window(windows) {
                    window.open_thread_embedded(room, root_id, raise);
                    window.present();
                }
            }
            Placement::Windows(grouping) => {
                let window = self.ensure_chat_window(room, grouping);
                crate::chat_window::open_thread_in(&window.imp().tab_view, room, root_id, raise);
                window.present();
            }
        }
    }

    pub(crate) fn mention_in_room(&self, room: &matrix_sdk::Room, name: &str, user_id: &str) {
        let room = self.room_object_for(room);
        self.open_room(&room);
        if let Some((_, tab)) =
            crate::chat_window::room_tab_anywhere(&self.windows(), &room.room_id(), None)
        {
            tab.mention(name, user_id);
        }
    }

    /// Opens a thread for the cross-room thread browser, which has no tab of its own.
    pub(crate) fn open_room_thread_panel(
        &self,
        room: &RoomObject,
        root_id: matrix_sdk::ruma::OwnedEventId,
    ) {
        self.open_room(room);
        if let Some((_, tab)) =
            crate::chat_window::room_tab_anywhere(&self.windows(), &room.room_id(), None)
        {
            tab.open_thread_panel(root_id);
        }
    }

    /// Creates the bucket's chat window if needed and drops closed ones from the map. Callers look
    /// for the room's tab first.
    pub(super) fn ensure_chat_window(
        &self,
        room: &RoomObject,
        grouping: crate::settings::TabGrouping,
    ) -> ChatWindow {
        let Some(bucket) = window_bucket(grouping, &room.parent_space_id()) else {
            // "floating" grouping: one window per room, never stored.
            return ChatWindow::new(self);
        };
        if let Some(window) = self.imp().chat_windows.borrow().get(&bucket).cloned() {
            return window;
        }
        let window = ChatWindow::new(self);
        window.connect_close_request(glib::clone!(
            #[weak(rename_to = app)]
            self,
            #[strong]
            bucket,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_| {
                app.imp().chat_windows.borrow_mut().remove(&bucket);
                glib::Propagation::Proceed
            }
        ));
        self.imp()
            .chat_windows
            .borrow_mut()
            .insert(bucket, window.clone());
        window
    }

    /// Creates the object if the buddy list has none, taking the parent space from the list's index
    /// so by-space grouping picks the right window.
    pub(super) fn room_object_for(&self, room: &matrix_sdk::Room) -> RoomObject {
        let id = room.room_id().to_string();
        let roster = self.roster_window().map(|window| window.roster_view());
        let held = roster.as_ref().and_then(|roster| {
            roster
                .room_objects(&HashSet::from([id.clone()]))
                .remove(&id)
        });
        if let Some(held) = held {
            return held;
        }
        let object = RoomObject::new(room);
        crate::models::track_standalone_room(&object);
        if let Some((space_id, space_name)) = roster.and_then(|roster| roster.parent_of(&id)) {
            object.set_parent_space_id(space_id);
            object.set_parent_space_name(space_name);
        }
        object
    }

    /// Retries longer than the wait for a just-joined room's type. The first attempt can't
    /// find the event. A failed open and a too-old message explain themselves.
    pub(crate) fn open_room_and_jump(&self, room_id: &str, event_id: &str) {
        let Ok(id) = RoomId::parse(room_id) else {
            return;
        };
        if self.open_room_by_id(&id, crate::support::generation::latest_open())
            == Opening::Elsewhere
        {
            return;
        }
        let mut jump = JumpTries::new(room_id, event_id);
        retry_until(
            JUMP_TICK,
            JUMP_TRIES,
            glib::clone!(
                #[weak(rename_to = app)]
                self,
                #[upgrade_or]
                Attempt::Done,
                move || jump.step(&app.windows())
            ),
            |_| {},
        );
    }

    /// A thread reply opens the thread, and any other hit opens the room at the message. An edit
    /// with no original in the results fetches the message to learn its thread. The latest open
    /// wins, so an older lookup's result opens nothing.
    pub(crate) fn open_hit(&self, hit: &crate::matrix::SearchHit) {
        self.open_hit_with(hit, Self::open_target);
    }

    // Takes `open` as a parameter so tests can observe the target.
    fn open_hit_with(
        &self,
        hit: &crate::matrix::SearchHit,
        open: impl FnOnce(&Self, crate::matrix::HitTarget<'_>) + 'static,
    ) {
        let stamp = crate::support::generation::start_open();
        let room = hit
            .needs_thread_lookup()
            .then(|| self.sdk_room(&hit.room_id))
            .flatten();
        let Some(room) = room else {
            open(self, hit.opens());
            return;
        };
        let asked = hit.event_id.clone();
        let lookup = crate::support::runtime::spawn_tokio(async move {
            crate::matrix::message_thread(&room, &asked, crate::matrix::Reach::Homeserver).await
        });
        let lookup = async move { lookup.await.unwrap_or_default() };
        self.open_after_lookup(stamp, &hit.room_id, &hit.event_id, lookup, open);
    }

    fn open_after_lookup(
        &self,
        stamp: u64,
        room_id: &str,
        event_id: &str,
        lookup: impl std::future::Future<Output = Option<String>> + 'static,
        open: impl FnOnce(&Self, crate::matrix::HitTarget<'_>) + 'static,
    ) {
        found::open_after_lookup(self, stamp, room_id, event_id, lookup, open);
    }

    pub(crate) fn open_target(&self, target: crate::matrix::HitTarget<'_>) {
        match target {
            crate::matrix::HitTarget::Thread { room_id, root } => {
                self.open_room_and_thread(room_id, root);
            }
            crate::matrix::HitTarget::Message { room_id, event_id } => {
                self.open_room_and_jump(room_id, event_id);
            }
        }
    }

    pub(crate) fn sdk_room(&self, room_id: &str) -> Option<matrix_sdk::Room> {
        let client = self.imp().session.borrow().clone()?;
        crate::matrix::room_by_id(&client, room_id)
    }

    /// Opens the thread instead of searching the timeline: a thread reply isn't in it.
    pub(crate) fn open_room_and_thread(&self, room: &str, thread: &str) {
        let (owned, thread) = (room.to_owned(), thread.to_owned());
        self.open_then_retry(room, move |windows| {
            crate::chat_window::thread_in_room_tab(windows, &owned, &thread)
        });
    }

    /// Retries for longer than the wait for a just-joined room's type: the first attempt can't
    /// find the tab.
    pub(crate) fn open_room_and_quote(&self, room_id: &str, sender: &str, body: &str) {
        let (owned, sender, body) = (room_id.to_owned(), sender.to_owned(), body.to_owned());
        self.open_then_retry(room_id, move |windows| {
            crate::chat_window::quote_in_room_tab(windows, &owned, &sender, &body)
        });
    }

    // Opens the room here, then retries `step` until done, out of tries or a later open starts.
    fn open_then_retry(
        &self,
        room_id: &str,
        mut step: impl FnMut(&[gtk::Window]) -> Attempt + 'static,
    ) {
        let Ok(id) = RoomId::parse(room_id) else {
            return;
        };
        if self.open_room_by_id(&id, crate::support::generation::latest_open())
            == Opening::Elsewhere
        {
            return;
        }
        let stamp = crate::support::generation::latest_open();
        retry_until(
            QUOTE_TICK,
            QUOTE_TRIES,
            glib::clone!(
                #[weak(rename_to = app)]
                self,
                #[upgrade_or]
                Attempt::Done,
                move || {
                    if !crate::support::generation::is_latest_open(stamp) {
                        return Attempt::Done;
                    }
                    step(&app.windows())
                }
            ),
            |_| {},
        );
    }

    /// Starting the open cancels any pending hit lookup, but a refused open cancels nothing.
    pub(super) fn open_room_now(&self, room_id: &RoomId) -> Opening {
        let Some(room) = self.openable_room(room_id) else {
            return Opening::Elsewhere;
        };
        let stamp = crate::support::generation::start_open();
        self.open_known(room, stamp, None)
    }

    /// A later open wins, so a stale stamp opens nothing. `then` doesn't run for a space, an
    /// invite, a stale stamp or a sign-out.
    pub(super) fn open_room_after(
        &self,
        room_id: &RoomId,
        stamp: u64,
        then: Option<AfterOpen>,
    ) -> Opening {
        if !crate::support::generation::is_latest_open(stamp) {
            return Opening::Elsewhere;
        }
        let Some(room) = self.openable_room(room_id) else {
            return Opening::Elsewhere;
        };
        self.open_known(room, stamp, then)
    }

    /// Tells a waiting caller whether a tab can appear and cancels nothing. `stamp` is the open
    /// that asked, and an open that waits for the room's type opens it only while it is the latest.
    pub(super) fn open_room_by_id(&self, room_id: &RoomId, stamp: u64) -> Opening {
        let Some(room) = self.openable_room(room_id) else {
            return Opening::Elsewhere;
        };
        self.open_known(room, stamp, None)
    }

    // Shows a toast and returns `None` if the room can't be opened.
    fn openable_room(&self, room_id: &RoomId) -> Option<matrix_sdk::Room> {
        let client = self.imp().session.borrow().clone()?;
        let Some(room) = client.get_room(room_id) else {
            tracing::warn!(
                room = crate::logging::scoped(&room_id),
                "tried to open room unknown to device"
            );
            if let Some(window) = self.active_window() {
                crate::support::widgets::toast_near(
                    &window,
                    &gettextrs::gettext(
                        "This device doesn't have the room yet. Try again in a few seconds.",
                    ),
                );
            }
            return None;
        };
        if !invite::openable(room.state()) {
            if let Some(window) = self.active_window() {
                crate::support::widgets::toast_near(
                    &window,
                    &gettextrs::gettext("You're not in this room."),
                );
            }
            return None;
        }
        Some(room)
    }

    fn open_known(&self, room: matrix_sdk::Room, stamp: u64, then: Option<AfterOpen>) -> Opening {
        let invited = room.state() == matrix_sdk::RoomState::Invited;
        // A room joined a moment ago has no type until the next sync, and a space must not open as
        // a chat.
        if !invited && room.create_content().is_none() {
            let generation = crate::matrix::current_session_generation();
            glib::spawn_future_local(weak!(self as app, async move {
                let probe = room.clone();
                let is_space = crate::support::runtime::spawn_tokio(async move {
                    crate::matrix::is_space_once_known(&probe, ROOM_TYPE_WAIT).await
                })
                .await
                .unwrap_or_else(|_| room.is_space());
                app.open_after_type_wait(&room, is_space, generation, stamp, then);
            }));
            return Opening::Chat;
        }
        self.open_then(&room, invite::destination(invited, room.is_space()), then)
    }

    // Skips the open if the user signed out during the wait (the room belongs to the old account)
    // or a later open took priority.
    fn open_after_type_wait(
        &self,
        room: &matrix_sdk::Room,
        is_space: bool,
        generation: u64,
        stamp: u64,
        then: Option<AfterOpen>,
    ) -> bool {
        if !crate::support::generation::is_latest_open(stamp)
            || !crate::matrix::session_is(generation)
        {
            return false;
        }
        let _ = self.open_then(room, invite::destination(false, is_space), then);
        true
    }

    fn open_then(
        &self,
        room: &matrix_sdk::Room,
        destination: invite::Destination,
        then: Option<AfterOpen>,
    ) -> Opening {
        let opening = self.open_at(room.clone(), destination);
        if let Some(then) = then.filter(|_| opening == Opening::Chat) {
            then(self, room);
        }
        opening
    }

    fn open_at(&self, room: matrix_sdk::Room, destination: invite::Destination) -> Opening {
        match destination {
            invite::Destination::Chat => {
                self.open_room(&self.room_object_for(&room));
                Opening::Chat
            }
            invite::Destination::Space => {
                self.activate_action("open-space", Some(&room.room_id().as_str().to_variant()));
                Opening::Elsewhere
            }
            invite::Destination::Invite => {
                self.offer_invite(room);
                Opening::Elsewhere
            }
        }
    }
}

/// Runs after a room's chat tab opens, such as the invite offer for a new room.
pub(super) type AfterOpen = Box<dyn FnOnce(&MatrixClientApplication, &matrix_sdk::Room)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Opening {
    Chat,
    /// No chat tab will appear. A notice explained why, or a space or an invite opened instead.
    Elsewhere,
}

// Wait between jump attempts. The timeline needs time to load.
const JUMP_TICK: std::time::Duration = std::time::Duration::from_millis(600);
// 20 attempts span 12 s, longer than [`ROOM_TYPE_WAIT`]. A just-joined room has its tab by
// the last attempt.
const JUMP_TRIES: u8 = 20;
const QUOTE_TICK: std::time::Duration = std::time::Duration::from_millis(200);
// 60 attempts at 200 ms also span 12 s.
const QUOTE_TRIES: u8 = 60;

// Attempts of one jump to a message. They share one flag, which shows the room timeline once.
// They belong to the open that is latest when they start, and a later open stops them.
struct JumpTries {
    room_id: String,
    event_id: String,
    shown: bool,
    stamp: u64,
}

impl JumpTries {
    fn new(room_id: &str, event_id: &str) -> Self {
        Self {
            room_id: room_id.to_owned(),
            event_id: event_id.to_owned(),
            shown: false,
            stamp: crate::support::generation::latest_open(),
        }
    }

    fn show_room_once(&mut self, windows: &[gtk::Window]) {
        if !self.shown {
            self.shown = crate::chat_window::show_room_in_tab(windows, &self.room_id);
        }
    }

    fn step(&mut self, windows: &[gtk::Window]) -> Attempt {
        if !crate::support::generation::is_latest_open(self.stamp) {
            return Attempt::Done;
        }
        self.show_room_once(windows);
        crate::chat_window::jump_in_room_tab(windows, &self.room_id, &self.event_id)
    }
}

fn retry_until(
    interval: std::time::Duration,
    tries: u8,
    mut step: impl FnMut() -> Attempt + 'static,
    end: impl FnOnce(Attempt) + 'static,
) {
    let mut remaining = tries;
    let mut end = Some(end);
    glib::timeout_add_local(interval, move || {
        remaining = remaining.saturating_sub(1);
        match step() {
            Attempt::Done => glib::ControlFlow::Break,
            last if remaining == 0 => {
                if let Some(end) = end.take() {
                    end(last);
                }
                glib::ControlFlow::Break
            }
            _ => glib::ControlFlow::Continue,
        }
    });
}

fn docked_window(windows: &[gtk::Window]) -> Option<MatrixClientWindow> {
    windows
        .iter()
        .find_map(|window| window.downcast_ref::<MatrixClientWindow>().cloned())
}

// `None` for a policy that never reuses a window. A room outside a space uses the empty bucket,
// which is also the single window's key and keeps that window under `by-space`.
fn window_bucket(policy: crate::settings::TabGrouping, space_id: &str) -> Option<String> {
    match policy {
        crate::settings::TabGrouping::Floating => None,
        crate::settings::TabGrouping::BySpace => Some(space_id.to_owned()),
        crate::settings::TabGrouping::Single => Some(String::new()),
    }
}

#[cfg(test)]
mod tests;
