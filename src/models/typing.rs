//! Who is typing in each room, for the typing dots in the roster. Written by the sync typing
//! handler (`matrix/sync.rs`). The rules are in [`crate::domain::typing`].

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use std::cell::RefCell;

use crate::domain::typing::TypingRooms;

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct TypingStore {
        pub(super) rooms: RefCell<TypingRooms>,
        pub(super) expiry: RefCell<Option<glib::SourceId>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TypingStore {
        const NAME: &'static str = "BreveTypingStore";
        type Type = super::TypingStore;
    }

    impl ObjectImpl for TypingStore {
        // `changed` fires when the typists of the given room ID change.
        fn signals() -> &'static [glib::subclass::Signal] {
            static SIGNALS: std::sync::OnceLock<Vec<glib::subclass::Signal>> =
                std::sync::OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![glib::subclass::Signal::builder("changed")
                    .param_types([String::static_type()])
                    .build()]
            })
        }

        fn dispose(&self) {
            if let Some(timer) = self.expiry.take() {
                timer.remove();
            }
        }
    }
}

// This clock is monotonic, so a wall-clock jump can't keep the dots on.
fn clock_ms() -> u64 {
    u64::try_from(glib::monotonic_time() / 1000).unwrap_or(0)
}

glib::wrapper! {
    pub struct TypingStore(ObjectSubclass<imp::TypingStore>);
}

thread_local! {
    static STORE: TypingStore = glib::Object::new();
}

pub(crate) fn store() -> TypingStore {
    STORE.with(Clone::clone)
}

impl TypingStore {
    pub(crate) fn is_typing(&self, room_id: &str) -> bool {
        self.typist_count(room_id) > 0
    }

    pub(crate) fn typist_count(&self, room_id: &str) -> u32 {
        let rooms = self.imp().rooms.borrow();
        let typists = rooms.typists(room_id, clock_ms());
        u32::try_from(typists.len()).unwrap_or(u32::MAX)
    }

    /// The caller removes the signed-in user. Emits `changed` if the typists differ.
    pub(crate) fn set(&self, room_id: &str, typists: Vec<String>) {
        self.set_at(room_id, typists, clock_ms());
    }

    fn set_at(&self, room_id: &str, typists: Vec<String>, at_ms: u64) {
        let changed = self.imp().rooms.borrow_mut().set(room_id, typists, at_ms);
        self.arm_expiry();
        if changed {
            self.emit_changed(room_id);
        }
    }

    pub(crate) fn clear(&self) {
        let gone = self.imp().rooms.borrow_mut().clear();
        if let Some(timer) = self.imp().expiry.take() {
            timer.remove();
        }
        for room_id in gone {
            self.emit_changed(&room_id);
        }
    }

    fn expire_at(&self, now_ms: u64) {
        let gone = self.imp().rooms.borrow_mut().expire(now_ms);
        self.arm_expiry();
        for room_id in gone {
            self.emit_changed(&room_id);
        }
    }

    fn arm_expiry(&self) {
        if let Some(timer) = self.imp().expiry.take() {
            timer.remove();
        }
        let Some(next) = self.imp().rooms.borrow().next_expiry() else {
            return;
        };
        let wait = std::time::Duration::from_millis(next.saturating_sub(clock_ms()));
        let weak = self.downgrade();
        let timer = glib::timeout_add_local_once(wait, move || {
            let Some(store) = weak.upgrade() else { return };
            // The timer source already fired. Don't remove it.
            store.imp().expiry.take();
            store.expire_at(clock_ms().max(next));
        });
        self.imp().expiry.replace(Some(timer));
    }

    fn emit_changed(&self, room_id: &str) {
        self.emit_by_name::<()>("changed", &[&room_id.to_owned()]);
    }

    pub(crate) fn connect_changed<F: Fn(&str) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("changed", false, move |args| {
            if let Ok(room_id) = args[1].get::<String>() {
                f(&room_id);
            }
            None
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::typing::TYPING_EXPIRY_MS;

    fn heard(store: &TypingStore) -> std::rc::Rc<RefCell<Vec<String>>> {
        let heard = std::rc::Rc::new(RefCell::new(Vec::new()));
        let log = heard.clone();
        store.connect_changed(move |room_id| log.borrow_mut().push(room_id.to_owned()));
        heard
    }

    #[test]
    fn set_and_stop_emit_once() {
        let store: TypingStore = glib::Object::new();
        let heard = heard(&store);
        store.set("!a:example.org", vec!["@alice:example.org".to_owned()]);
        store.set("!a:example.org", vec!["@alice:example.org".to_owned()]);
        assert!(store.is_typing("!a:example.org"));
        assert!(!store.is_typing("!b:example.org"));
        store.set("!a:example.org", Vec::new());
        store.set("!a:example.org", Vec::new());
        assert!(!store.is_typing("!a:example.org"));
        assert_eq!(*heard.borrow(), ["!a:example.org", "!a:example.org"]);
    }

    #[test]
    fn lost_stop_expires_and_emits() {
        let store: TypingStore = glib::Object::new();
        let heard = heard(&store);
        let now = clock_ms();
        store.set_at(
            "!a:example.org",
            vec!["@alice:example.org".to_owned()],
            now - TYPING_EXPIRY_MS + 50,
        );
        assert!(store.is_typing("!a:example.org"));
        assert!(crate::test_support::pump_until(|| !store
            .is_typing("!a:example.org")
            && heard.borrow().len() == 2));
        assert_eq!(*heard.borrow(), ["!a:example.org", "!a:example.org"]);
        assert!(
            store.imp().expiry.borrow().is_none(),
            "quiet store, no timer"
        );
    }

    #[test]
    fn typing_clock_is_monotonic() {
        let monotonic = u64::try_from(glib::monotonic_time() / 1000).unwrap_or(0);
        assert!(clock_ms().abs_diff(monotonic) < 1000);
    }

    #[test]
    fn clear_ends_every_room() {
        let store: TypingStore = glib::Object::new();
        store.set("!a:example.org", vec!["@alice:example.org".to_owned()]);
        let heard = heard(&store);
        store.clear();
        assert!(!store.is_typing("!a:example.org"));
        assert_eq!(*heard.borrow(), ["!a:example.org"]);
    }
}
