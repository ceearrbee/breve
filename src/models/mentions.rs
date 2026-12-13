use gtk::gio;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use crate::matrix::{MentionEntry, MENTION_LOG_CAP};

mod imp {
    use std::cell::{Cell, RefCell};

    use super::*;
    use glib::Properties;

    #[derive(Default, Properties)]
    #[properties(wrapper_type = super::MentionObject)]
    pub struct MentionObject {
        #[property(get, set)]
        pub room_id: RefCell<String>,
        #[property(get, set)]
        pub room_name: RefCell<String>,
        #[property(get, set)]
        pub sender: RefCell<String>,
        #[property(get, set)]
        pub sender_id: RefCell<String>,
        #[property(get, set)]
        pub body: RefCell<String>,
        #[property(get, set)]
        pub event_id: RefCell<String>,
        #[property(get, set)]
        pub timestamp_ms: Cell<u64>,
        #[property(get, set)]
        pub emote: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MentionObject {
        const NAME: &'static str = "MentionObject";
        type Type = super::MentionObject;
    }

    #[glib::derived_properties]
    impl ObjectImpl for MentionObject {}

    impl std::fmt::Debug for MentionObject {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("MentionObject").finish_non_exhaustive()
        }
    }
}

glib::wrapper! {
    pub struct MentionObject(ObjectSubclass<imp::MentionObject>);
}

impl MentionObject {
    fn from_entry(entry: &MentionEntry) -> Self {
        let obj: Self = glib::Object::new();
        obj.set_room_id(entry.room_id.as_str());
        obj.set_room_name(entry.room_name.as_str());
        obj.set_sender(entry.sender.as_str());
        obj.set_sender_id(entry.sender_id.as_str());
        obj.set_body(entry.body.as_str());
        obj.set_event_id(entry.event_id.as_str());
        obj.set_timestamp_ms(entry.timestamp_ms);
        obj.set_emote(entry.emote);
        obj
    }
}

/// Handle over one `gio::ListStore` that all clones share.
#[derive(Clone, Debug)]
pub(crate) struct MentionLog {
    store: gio::ListStore,
    // A mention arrived since the log was last opened. New windows light the bell from it.
    unseen: std::rc::Rc<std::cell::Cell<bool>>,
    // Newest mention time at the last open. A newer row is new.
    seen_until: std::rc::Rc<std::cell::Cell<u64>>,
}

impl Default for MentionLog {
    fn default() -> Self {
        Self {
            store: gio::ListStore::new::<MentionObject>(),
            unseen: std::rc::Rc::default(),
            seen_until: std::rc::Rc::default(),
        }
    }
}

impl MentionLog {
    pub(crate) fn model(&self) -> gio::ListStore {
        self.store.clone()
    }

    pub(crate) fn record(&self, entry: &MentionEntry) {
        self.record_capped(entry, MENTION_LOG_CAP);
    }

    // Replaces any earlier entry for the event, inserts by time (newest first), trims to `cap`.
    fn record_capped(&self, entry: &MentionEntry, cap: usize) {
        let event_id = entry.event_id.as_str();
        if let Some(position) = self.position_of(event_id) {
            self.store.remove(position);
        }
        let place = self
            .store
            .iter::<MentionObject>()
            .filter_map(Result::ok)
            .position(|held| held.timestamp_ms() <= entry.timestamp_ms)
            .and_then(|index| u32::try_from(index).ok())
            .unwrap_or_else(|| self.store.n_items());
        self.store.insert(place, &MentionObject::from_entry(entry));
        let cap = u32::try_from(cap).unwrap_or(u32::MAX);
        while self.store.n_items() > cap {
            self.store.remove(self.store.n_items() - 1);
        }
    }

    /// Inserts history by time. History counts as seen. It isn't new at the next open.
    pub(crate) fn backfill(&self, entries: Vec<MentionEntry>) {
        let newest = entries
            .iter()
            .map(|entry| entry.timestamp_ms)
            .max()
            .unwrap_or(0);
        for entry in entries.into_iter().rev() {
            self.record(&entry);
        }
        self.seen_until.set(self.seen_until.get().max(newest));
    }

    /// Called at session end so the next account doesn't see this one's message text.
    pub(crate) fn clear(&self) {
        self.store.remove_all();
        self.unseen.set(false);
        self.seen_until.set(0);
    }

    pub(crate) fn unseen(&self) -> bool {
        self.unseen.get()
    }

    pub(crate) fn mark_seen(&self) {
        self.unseen.set(false);
        let newest = self
            .store
            .iter::<MentionObject>()
            .filter_map(Result::ok)
            .map(|obj| obj.timestamp_ms())
            .max()
            .unwrap_or(0);
        self.seen_until.set(self.seen_until.get().max(newest));
    }

    /// Newest mention time at the last open; 0 before the first open.
    pub(crate) fn seen_until(&self) -> u64 {
        self.seen_until.get()
    }

    pub(crate) fn forget_event(&self, event_id: &str) {
        if let Some(position) = self.position_of(event_id) {
            self.store.remove(position);
        }
    }

    pub(crate) fn forget_room(&self, room_id: &str) {
        let mut at = 0;
        while at < self.store.n_items() {
            let held = self.store.item(at).and_downcast::<MentionObject>();
            if held.is_some_and(|obj| obj.room_id() == room_id) {
                self.store.remove(at);
            } else {
                at += 1;
            }
        }
    }

    /// Returns `true` for a new mention, which lights the bell.
    pub(crate) fn apply(&self, note: &crate::matrix::MentionNote) -> bool {
        use crate::matrix::MentionNote;
        match note {
            MentionNote::Mention(entry) => {
                self.record(entry);
                self.unseen.set(true);
                return true;
            }
            MentionNote::Deleted(event_id) => self.forget_event(event_id),
            MentionNote::Left(room_id) => self.forget_room(room_id),
        }
        false
    }

    pub(crate) fn snapshot(&self) -> Vec<MentionObject> {
        self.store
            .iter::<MentionObject>()
            .filter_map(Result::ok)
            .collect()
    }

    fn position_of(&self, event_id: &str) -> Option<u32> {
        self.store
            .iter::<MentionObject>()
            .filter_map(Result::ok)
            .position(|obj| obj.event_id() == event_id)
            .and_then(|index| u32::try_from(index).ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::ruma::{OwnedEventId, OwnedRoomId};

    fn entry(event: &str, ts: u64) -> MentionEntry {
        MentionEntry {
            room_id: OwnedRoomId::try_from("!r:example.org").unwrap(),
            room_name: "Room".to_owned(),
            sender: "Alice".to_owned(),
            sender_id: "@alice:example.org".to_owned(),
            body: "hi @me".to_owned(),
            event_id: OwnedEventId::try_from(event).unwrap(),
            timestamp_ms: ts,
            emote: false,
        }
    }

    fn event_ids(log: &MentionLog) -> Vec<String> {
        log.snapshot().iter().map(MentionObject::event_id).collect()
    }

    #[test]
    fn forgotten_event_leaves_log() {
        use crate::matrix::MentionNote;
        let log = MentionLog::default();
        assert!(log.apply(&MentionNote::Mention(entry("$a:example.org", 1))));
        log.record(&entry("$b:example.org", 2));
        assert!(!log.apply(&MentionNote::Deleted("$a:example.org".to_owned())));
        assert_eq!(event_ids(&log), ["$b:example.org"]);
        log.forget_event("$a:example.org");
        assert_eq!(event_ids(&log), ["$b:example.org"]);
    }

    #[test]
    fn left_room_drops_its_mentions() {
        use crate::matrix::MentionNote;
        let log = MentionLog::default();
        log.record(&entry("$a:example.org", 1));
        log.record(&entry("$c:example.org", 3));
        let mut other = entry("$b:example.org", 2);
        other.room_id = OwnedRoomId::try_from("!other:example.org").unwrap();
        log.record(&other);
        assert!(!log.apply(&MentionNote::Left("!r:example.org".to_owned())));
        assert_eq!(event_ids(&log), ["$b:example.org"]);
    }

    #[test]
    fn from_entry_maps_every_field() {
        let obj = MentionObject::from_entry(&entry("$a:example.org", 42));
        assert_eq!(obj.room_id(), "!r:example.org");
        assert_eq!(obj.room_name(), "Room");
        assert_eq!(obj.sender(), "Alice");
        assert_eq!(obj.sender_id(), "@alice:example.org");
        assert_eq!(obj.body(), "hi @me");
        assert_eq!(obj.event_id(), "$a:example.org");
        assert_eq!(obj.timestamp_ms(), 42);
        assert!(!obj.emote());
    }

    #[test]
    fn action_entry_sets_emote() {
        let mut action = entry("$a:example.org", 42);
        action.emote = true;
        assert!(MentionObject::from_entry(&action).emote());
    }

    #[test]
    fn log_newest_first_deduped_capped() {
        let log = MentionLog::default();
        log.record_capped(&entry("$a:example.org", 1), 3);
        log.record_capped(&entry("$b:example.org", 2), 3);
        assert_eq!(event_ids(&log), ["$b:example.org", "$a:example.org"]);

        log.record_capped(&entry("$a:example.org", 3), 3);
        assert_eq!(event_ids(&log), ["$a:example.org", "$b:example.org"]);

        log.record_capped(&entry("$c:example.org", 4), 3);
        log.record_capped(&entry("$d:example.org", 5), 3);
        assert_eq!(
            event_ids(&log),
            ["$d:example.org", "$c:example.org", "$a:example.org"]
        );
    }

    #[test]
    fn empty_log_holds_nothing() {
        let log = MentionLog::default();
        assert!(log.snapshot().is_empty());
    }

    #[test]
    fn backfill_appends_in_server_order() {
        let log = MentionLog::default();
        // The server page is newest first.
        log.backfill(vec![
            entry("$new:example.org", 9),
            entry("$old:example.org", 1),
        ]);
        assert_eq!(event_ids(&log), ["$new:example.org", "$old:example.org"]);
    }

    #[test]
    fn backfill_dedups_live_mention() {
        let log = MentionLog::default();
        log.record(&entry("$a:example.org", 5));
        log.backfill(vec![entry("$a:example.org", 5), entry("$b:example.org", 1)]);
        assert_eq!(event_ids(&log), ["$a:example.org", "$b:example.org"]);
    }

    #[test]
    fn backfill_older_sorts_under_live() {
        let log = MentionLog::default();
        log.record(&entry("$live:example.org", 50));
        log.backfill(vec![
            entry("$b:example.org", 20),
            entry("$a:example.org", 10),
        ]);
        assert_eq!(
            event_ids(&log),
            ["$live:example.org", "$b:example.org", "$a:example.org"]
        );
        // A reconnect replays the same page, so nothing moves.
        log.backfill(vec![
            entry("$b:example.org", 20),
            entry("$a:example.org", 10),
        ]);
        assert_eq!(
            event_ids(&log),
            ["$live:example.org", "$b:example.org", "$a:example.org"]
        );
    }

    #[test]
    fn open_marks_held_mentions_seen() {
        let log = MentionLog::default();
        assert_eq!(log.seen_until(), 0);
        log.backfill(vec![
            entry("$a:example.org", 10),
            entry("$b:example.org", 20),
        ]);
        log.mark_seen();
        assert_eq!(log.seen_until(), 20);
        log.apply(&crate::matrix::MentionNote::Mention(entry(
            "$c:example.org",
            30,
        )));
        assert_eq!(log.seen_until(), 20, "new mention stays unseen");
        log.clear();
        assert_eq!(log.seen_until(), 0);
    }

    #[test]
    fn history_counts_as_seen() {
        let log = MentionLog::default();
        log.backfill(vec![
            entry("$a:example.org", 10),
            entry("$b:example.org", 20),
        ]);
        assert_eq!(log.seen_until(), 20);
        log.apply(&crate::matrix::MentionNote::Mention(entry(
            "$c:example.org",
            30,
        )));
        assert_eq!(log.seen_until(), 20);
    }

    #[test]
    fn live_mention_lights_bell() {
        let log = MentionLog::default();
        log.backfill(vec![entry("$old:example.org", 1)]);
        assert!(!log.unseen(), "history lights no bell");
        let shared = log.clone();
        assert!(log.apply(&crate::matrix::MentionNote::Mention(entry(
            "$n:example.org",
            2
        ))));
        assert!(shared.unseen(), "shared bell");
        log.mark_seen();
        assert!(!shared.unseen());
        log.apply(&crate::matrix::MentionNote::Mention(entry(
            "$m:example.org",
            3,
        )));
        log.clear();
        assert!(!log.unseen(), "next account");
    }

    #[test]
    fn clear_empties_all_holders() {
        let log = MentionLog::default();
        let other = log.clone();
        log.record(&entry("$a:example.org", 1));
        log.record(&entry("$b:example.org", 2));
        other.clear();
        assert!(log.snapshot().is_empty());
        log.clear();
        log.record(&entry("$c:example.org", 3));
        assert_eq!(event_ids(&other), ["$c:example.org"]);
    }

    #[test]
    fn clone_shares_one_store() {
        let log = MentionLog::default();
        let other = log.clone();
        other.record(&entry("$a:example.org", 1));
        assert_eq!(log.snapshot().len(), 1);
    }
}
