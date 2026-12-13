//! Remembers which conversations were open and reopens them at session start. The record is a
//! flat list of room IDs and thread roots, and tab-grouping settings decide where each goes.

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::ruma::RoomId;

use super::MatrixClientApplication;

const CLOSED_RING: usize = 10;

// Separates the room ID and the thread root in one record entry. No room or event ID contains
// `|`, which lets the `open-rooms` schema keep its `as` type.
const THREAD_MARK: char = '|';

// Marks a second view of a room at the start of a record entry: `+` for view 1, `++` for view 2.
// A room ID starts with `!`, which keeps a room's own entry from starting with the mark.
const VIEW_MARK: char = '+';

/// A room and its thread are separate conversations, so separate entries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ClosedTab {
    pub(crate) room_id: String,
    pub(crate) thread_root: Option<String>,
    /// 0 for the room's tab, n for view n from Open Another View.
    pub(crate) view: u32,
}
use crate::chat_window::ChatWindow;
use crate::window::MatrixClientWindow;

impl MatrixClientApplication {
    /// The list has no duplicates. A thread entry carries its root and the replay opens it.
    pub(super) fn open_rooms_ordered(&self) -> Vec<String> {
        let mut ordered: Vec<String> = Vec::new();
        for window in self.windows() {
            let ids = if let Some(chat) = window.downcast_ref::<ChatWindow>() {
                chat.open_record_entries()
            } else if let Some(roster) = window.downcast_ref::<MatrixClientWindow>() {
                roster.open_record_entries()
            } else {
                continue;
            };
            for id in ids {
                if !ordered.contains(&id) {
                    ordered.push(id);
                }
            }
        }
        ordered
    }

    /// A tab docked beside the buddy list doesn't count.
    pub(super) fn rooms_open_apart(&self) -> std::collections::HashSet<String> {
        self.windows()
            .iter()
            .filter_map(|window| window.downcast_ref::<ChatWindow>())
            .flat_map(ChatWindow::open_record_entries)
            .map(|entry| decode_entry(&entry).room_id)
            .collect()
    }

    /// A quit, a sign-out and the replay all close windows and must not empty the record.
    pub(super) fn persist_open_rooms(&self, open: &[String], current: Option<&str>) {
        let imp = self.imp();
        if imp.quitting.get() || imp.replaying.get() || !crate::settings::REOPEN_ROOMS.get() {
            return;
        }
        let recents = imp.recents.borrow();
        let mru: Vec<&str> = recents.entries().collect();
        let record =
            crate::settings::to_persist_by(open, &mru, crate::settings::REOPEN_CAP, |entry| {
                decode_entry(entry).room_id
            });
        let current = current.filter(|id| record.iter().any(|kept| kept == id));
        let layout = self
            .roster_window()
            .and_then(|window| window.pane_layout())
            .and_then(|layout| layout.split_record());
        crate::settings::set_open_rooms(&record, current, layout.as_deref());
    }

    /// Stops recording until the next session starts, which lets a teardown keep the record. An
    /// expired session keeps it for a later sign-in to the same account.
    pub(super) fn stop_recording_open_rooms(&self) {
        self.imp().replaying.set(true);
        self.imp().replay.bump();
    }

    /// Called on sign-out, before the windows close.
    pub(super) fn forget_open_rooms(&self) {
        self.stop_recording_open_rooms();
        crate::settings::clear_open_rooms();
    }

    /// Returns the number of tabs that will open, for [`crate::window::initial_page`].
    pub(super) fn reopen_saved_rooms(&self) -> usize {
        let imp = self.imp();
        // A teardown left recording stopped. This session takes it over now.
        imp.replaying.set(true);
        let stamp = imp.replay.bump();
        let queue = self.replay_queue();
        if queue.is_empty() {
            imp.replaying.set(false);
            return 0;
        }
        let opened = queue.len();
        if crate::settings::single_window_enabled() {
            if let Some(window) = self.roster_window() {
                window.plan_panes(crate::window::panes::record::restore(
                    &queue,
                    crate::settings::open_layout().as_deref(),
                ));
            }
        }
        self.open_one_each_turn(queue, stamp);
        opened
    }

    // A room the client doesn't know is left out. The count is the number of tabs that will open.
    fn replay_queue(&self) -> Vec<String> {
        if !crate::settings::REOPEN_ROOMS.get() {
            return Vec::new();
        }
        let record = crate::settings::open_rooms();
        if record.is_empty() {
            return Vec::new();
        }
        let known = known_entries(&record, |id| self.entry_state(id));
        replay_order(&known, crate::settings::current_open_room().as_deref())
    }

    fn entry_state(&self, id: &str) -> Option<matrix_sdk::RoomState> {
        let room_id = RoomId::parse(&decode_entry(id).room_id).ok()?;
        let client = self.imp().session.borrow().clone()?;
        let state = client.get_room(&room_id).map(|room| room.state());
        if !reopenable(state) {
            tracing::debug!(
                room = crate::logging::scoped(&room_id),
                "saved room unknown or left; not reopening"
            );
        }
        state
    }

    /// Opens one conversation per main-loop turn so the buddy list can draw and respond. Only the
    /// last entry is raised. A teardown or a newer replay ends the chain for `stamp`.
    pub(super) fn open_one_each_turn(&self, queue: Vec<String>, stamp: u64) {
        if !self.imp().replay.is_current(stamp) {
            return;
        }
        let mut queue = queue.into_iter();
        let Some(id) = queue.next() else {
            if let Some(window) = self.roster_window() {
                window.finish_pane_plan();
            }
            self.imp().replaying.set(false);
            self.recompute_open_rooms();
            return;
        };
        let last = queue.len() == 0;
        self.reopen_one(
            &id,
            if last {
                crate::chat_window::Raise::Now
            } else {
                crate::chat_window::Raise::Later
            },
        );
        let rest: Vec<String> = queue.collect();
        glib::idle_add_local_once(weak!(self as app, move || app.open_one_each_turn(rest, stamp)));
    }

    /// Ignored during a replay or a sign-out.
    pub(crate) fn remember_closed_room(
        &self,
        room_id: &str,
        thread_root: Option<String>,
        view: u32,
    ) {
        if room_id.is_empty() || self.imp().replaying.get() {
            return;
        }
        let entry = ClosedTab {
            room_id: room_id.to_owned(),
            thread_root,
            view,
        };
        push_closed(&mut self.imp().closed_rooms.borrow_mut(), entry);
    }

    /// Skips rooms the client no longer knows. Returns true if a conversation opened.
    pub(crate) fn reopen_closed_room(&self) -> bool {
        loop {
            // The borrow ends here: `reopen_one` opens a window.
            let next = self.imp().closed_rooms.borrow_mut().pop();
            let Some(entry) = next else {
                return false;
            };
            if self.reopen_one(&encode_entry(&entry), crate::chat_window::Raise::Now) {
                return true;
            }
        }
    }

    // Returns `false` for a room the client doesn't know.
    fn reopen_one(&self, id: &str, raise: crate::chat_window::Raise) -> bool {
        let entry = decode_entry(id);
        let Ok(room_id) = RoomId::parse(&entry.room_id) else {
            return false;
        };
        let Some(client) = self.imp().session.borrow().clone() else {
            return false;
        };
        // A room the user left or was banned from since closing it isn't a conversation.
        let Some(room) = client
            .get_room(&room_id)
            .filter(|room| reopenable(Some(room.state())))
        else {
            tracing::debug!(
                room = crate::logging::scoped(&room_id),
                "saved room unknown or left; not reopening"
            );
            return false;
        };
        let object = self.room_object_for(&room);
        let thread = entry
            .thread_root
            .as_deref()
            .and_then(|held| matrix_sdk::ruma::EventId::parse(held).ok());
        if entry.view > 0 {
            self.open_view_raising(&object, thread, entry.view, raise);
            return true;
        }
        match thread {
            Some(thread) => self.open_room_thread_raising(&object, thread, raise),
            None => self.open_room_raising(&object, raise),
        }
        true
    }
}

// Replay order of `known`: oldest first (the record is newest first), a second view after its
// room's tab so the room doesn't raise over it, and the on-screen tab again at the end. Opening an
// open tab raises it and adds none.
fn replay_order(known: &[String], current: Option<&str>) -> Vec<String> {
    let mut queue: Vec<String> = known.iter().rev().cloned().collect();
    queue.sort_by_key(|entry| decode_entry(entry).view);
    if let Some(id) = current {
        if queue.iter().any(|held| held == id) {
            queue.push(id.to_owned());
        }
    }
    queue
}

/// One [`VIEW_MARK`] per view number.
pub(crate) fn encode_tab(room_id: &str, thread_root: Option<&str>, view: u32) -> String {
    let marks: String =
        std::iter::repeat_n(VIEW_MARK, usize::try_from(view).unwrap_or(0)).collect();
    match thread_root {
        Some(root) => format!("{marks}{room_id}{THREAD_MARK}{root}"),
        None => format!("{marks}{room_id}"),
    }
}

/// The inverse of [`encode_tab`]. An entry with no mark is the room itself.
pub(crate) fn decode_entry(entry: &str) -> ClosedTab {
    let body = entry.trim_start_matches(VIEW_MARK);
    // The mark is one byte, so the byte count is the mark count.
    let view = u32::try_from(entry.len() - body.len()).unwrap_or(u32::MAX);
    match body.split_once(THREAD_MARK) {
        Some((room_id, root)) if !root.is_empty() => ClosedTab {
            room_id: room_id.to_owned(),
            thread_root: Some(root.to_owned()),
            view,
        },
        _ => ClosedTab {
            room_id: body.trim_end_matches(THREAD_MARK).to_owned(),
            thread_root: None,
            view,
        },
    }
}

fn encode_entry(entry: &ClosedTab) -> String {
    encode_tab(&entry.room_id, entry.thread_root.as_deref(), entry.view)
}

// Removes duplicates by the full entry, so a room and its thread stay separate.
fn push_closed(ring: &mut Vec<ClosedTab>, entry: ClosedTab) {
    ring.retain(|held| held != &entry);
    ring.push(entry);
    if ring.len() > CLOSED_RING {
        ring.remove(0);
    }
}

// Entries of `record` whose room passes [`reopenable`]. A record that holds only left rooms
// gives none and the window shows Home.
fn known_entries(
    record: &[String],
    state_of: impl Fn(&str) -> Option<matrix_sdk::RoomState>,
) -> Vec<String> {
    record
        .iter()
        .filter(|id| reopenable(state_of(id)))
        .cloned()
        .collect()
}

fn reopenable(state: Option<matrix_sdk::RoomState>) -> bool {
    state.is_some_and(super::invite::openable)
}

#[cfg(test)]
mod tests {
    use super::{
        decode_entry, encode_tab, known_entries, push_closed, reopenable, replay_order, ClosedTab,
        CLOSED_RING,
    };

    #[test]
    fn only_reopenable_rooms_count() {
        use matrix_sdk::RoomState;
        let record = ids(&[
            "!joined:example.org",
            "!left:example.org",
            "!banned:example.org",
            "!gone:example.org",
        ]);
        let known = known_entries(&record, |id| match id {
            "!joined:example.org" => Some(RoomState::Joined),
            "!left:example.org" => Some(RoomState::Left),
            "!banned:example.org" => Some(RoomState::Banned),
            _ => None,
        });
        assert_eq!(known, ids(&["!joined:example.org"]));
        assert!(known_entries(&ids(&["!left:example.org"]), |_| Some(RoomState::Left)).is_empty());
    }

    #[test]
    fn left_or_banned_not_reopenable() {
        use matrix_sdk::RoomState;
        assert!(reopenable(Some(RoomState::Joined)));
        assert!(reopenable(Some(RoomState::Invited)));
        assert!(!reopenable(Some(RoomState::Left)));
        assert!(!reopenable(Some(RoomState::Banned)));
        assert!(
            !reopenable(Some(RoomState::Knocked)),
            "knock not reopenable"
        );
        assert!(!reopenable(None));
    }

    fn ids(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn replay_opens_oldest_first() {
        let known = ids(&[
            "!third:example.org",
            "!second:example.org",
            "!first:example.org",
        ]);

        assert_eq!(
            replay_order(&known, Some("!second:example.org")),
            ids(&[
                "!first:example.org",
                "!second:example.org",
                "!third:example.org",
                "!second:example.org"
            ]),
        );
    }

    #[test]
    fn missing_current_room_not_raised() {
        let known = ids(&["!second:example.org", "!first:example.org"]);

        assert_eq!(
            replay_order(&known, Some("!gone:example.org")),
            ids(&["!first:example.org", "!second:example.org"]),
            "missing entry left out"
        );
        assert_eq!(
            replay_order(&known, None),
            ids(&["!first:example.org", "!second:example.org"]),
            "last tab raised"
        );
        assert!(replay_order(&[], Some("!first:example.org")).is_empty());
    }

    fn test_app() -> crate::application::MatrixClientApplication {
        crate::application::MatrixClientApplication::new(
            "io.github.ceearrbee.Breve.Test",
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        )
    }

    #[test]
    fn old_replay_chain_leaves_flag_set() {
        use gtk::subclass::prelude::*;
        skip_without_gtk!();
        let app = test_app();
        app.imp().replaying.set(true);
        let stamp = app.imp().replay.bump();
        app.stop_recording_open_rooms();
        app.open_one_each_turn(Vec::new(), stamp);
        assert!(app.imp().replaying.get(), "old chain not recording");
    }

    #[test]
    fn finished_replay_resumes_recording() {
        use gtk::subclass::prelude::*;
        skip_without_gtk!();
        let app = test_app();
        app.imp().replaying.set(true);
        let stamp = app.imp().replay.bump();
        app.open_one_each_turn(Vec::new(), stamp);
        assert!(!app.imp().replaying.get());
    }

    #[test]
    fn closed_tab_remembered_unless_replaying() {
        use gtk::subclass::prelude::*;
        skip_without_gtk!();
        let app = crate::application::MatrixClientApplication::new(
            "io.github.ceearrbee.Breve.Test",
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.remember_closed_room("", None, 0);
        assert!(app.imp().closed_rooms.borrow().is_empty());
        app.remember_closed_room("!a:example.org", Some("$root".to_owned()), 2);
        app.imp().replaying.set(true);
        app.remember_closed_room("!b:example.org", None, 0);
        assert_eq!(
            *app.imp().closed_rooms.borrow(),
            vec![ClosedTab {
                room_id: "!a:example.org".to_owned(),
                thread_root: Some("$root".to_owned()),
                view: 2,
            }]
        );
    }

    fn room(id: &str) -> ClosedTab {
        ClosedTab {
            room_id: id.to_owned(),
            thread_root: None,
            view: 0,
        }
    }

    #[test]
    fn newest_close_on_top_merges() {
        let mut ring = Vec::new();
        push_closed(&mut ring, room("!a:example.org"));
        push_closed(&mut ring, room("!b:example.org"));
        // Closing the first room again moves it up instead of adding a duplicate.
        push_closed(&mut ring, room("!a:example.org"));
        assert_eq!(ring, vec![room("!b:example.org"), room("!a:example.org")]);
    }

    #[test]
    fn ring_forgets_oldest_close() {
        let mut ring = Vec::new();
        for index in 0..(CLOSED_RING + 3) {
            push_closed(&mut ring, room(&format!("!room{index}:example.org")));
        }
        assert_eq!(ring.len(), CLOSED_RING);
        assert_eq!(ring.first(), Some(&room("!room3:example.org")));
        assert_eq!(
            ring.last(),
            Some(&room(&format!("!room{}:example.org", CLOSED_RING + 2)))
        );
    }

    #[test]
    fn thread_and_room_separate_entries() {
        let mut ring = Vec::new();
        let thread = ClosedTab {
            room_id: "!a:example.org".to_owned(),
            thread_root: Some("$root".to_owned()),
            view: 0,
        };
        push_closed(&mut ring, room("!a:example.org"));
        push_closed(&mut ring, thread.clone());
        assert_eq!(ring.len(), 2, "thread not merged");
        assert_eq!(ring.pop(), Some(thread));
        assert_eq!(ring.pop(), Some(room("!a:example.org")));
    }

    #[test]
    fn record_entry_holds_room_thread() {
        assert_eq!(encode_tab("!a:example.org", None, 0), "!a:example.org");
        assert_eq!(
            encode_tab("!a:example.org", Some("$root"), 0),
            "!a:example.org|$root"
        );
        assert_eq!(decode_entry("!a:example.org"), room("!a:example.org"));
        assert_eq!(
            decode_entry("!a:example.org|$root"),
            ClosedTab {
                room_id: "!a:example.org".to_owned(),
                thread_root: Some("$root".to_owned()),
                view: 0,
            }
        );
        // A mark with nothing after it is the room, not a thread without a root.
        assert_eq!(decode_entry("!a:example.org|"), room("!a:example.org"));
    }

    #[test]
    fn second_view_round_trips() {
        assert_eq!(encode_tab("!a:example.org", None, 1), "+!a:example.org");
        assert_eq!(encode_tab("!a:example.org", None, 2), "++!a:example.org");
        assert_eq!(
            encode_tab("!a:example.org", Some("$root"), 1),
            "+!a:example.org|$root"
        );
        for (room_id, thread_root, view) in [
            ("!a:example.org", None, 0),
            ("!a:example.org", None, 1),
            ("!a:example.org", None, 3),
            ("!a:example.org", Some("$root"), 0),
            ("!a:example.org", Some("$root"), 2),
        ] {
            let entry = encode_tab(room_id, thread_root, view);
            assert_eq!(
                decode_entry(&entry),
                ClosedTab {
                    room_id: room_id.to_owned(),
                    thread_root: thread_root.map(str::to_owned),
                    view,
                },
                "{entry}"
            );
        }
    }

    #[test]
    fn view_entry_ranks_with_room() {
        let open = ids(&["!b:example.org", "+!a:example.org"]);
        let kept = crate::settings::to_persist_by(
            &open,
            &["!a:example.org", "!b:example.org"],
            1,
            |entry| decode_entry(entry).room_id,
        );
        assert_eq!(kept, ids(&["+!a:example.org"]));
    }

    #[test]
    fn second_view_survives_dedup() {
        let open = ids(&["!a:example.org", "+!a:example.org", "!a:example.org"]);
        let kept = crate::settings::to_persist(&open, &["!a:example.org"], 10);
        assert_eq!(kept, ids(&["!a:example.org", "+!a:example.org"]));
    }

    #[test]
    fn replay_opens_view_after_room() {
        // The list runs newest first, and the room was visited after its view.
        let known = ids(&["!a:example.org", "+!a:example.org", "!b:example.org"]);
        assert_eq!(
            replay_order(&known, Some("!a:example.org")),
            ids(&[
                "!b:example.org",
                "!a:example.org",
                "+!a:example.org",
                "!a:example.org"
            ]),
        );
    }

    #[test]
    fn closed_second_view_ring_entry() {
        let mut ring = Vec::new();
        let view = ClosedTab {
            view: 1,
            ..room("!a:example.org")
        };
        push_closed(&mut ring, room("!a:example.org"));
        push_closed(&mut ring, view.clone());
        assert_eq!(ring.len(), 2);
        assert_eq!(super::encode_entry(&view), "+!a:example.org");
    }
}
