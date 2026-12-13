//! Releases the history of a long timeline hidden for [`TRIM_AFTER`] with over [`TRIM_ROWS`] rows,
//! by dropping its log and parking it. The next map reopens it, and composer state stays.

use std::time::Duration;

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::ChatView;
use crate::models::{RoomObject, TimelineLog};

const TRIM_AFTER: Duration = Duration::from_secs(600);
const LOW_TRIM_AFTER: Duration = Duration::from_secs(120);

fn trim_after() -> Duration {
    if crate::support::performance::active() {
        LOW_TRIM_AFTER
    } else {
        TRIM_AFTER
    }
}
const TRIM_ROWS: u32 = 40;

#[derive(Debug, Clone, Copy)]
#[expect(clippy::struct_excessive_bools)] // independent facts, not a state
pub(super) struct TrimFacts {
    pub(super) rows: u32,
    /// At the newest message, and a new open shows the same place.
    pub(super) pinned: bool,
    pub(super) place_saved: bool,
    /// At a search hit or a pin, and its return trip ends with the log.
    pub(super) focused: bool,
    pub(super) opened: bool,
    /// A reply or an edit refers to a row of the timeline.
    pub(super) composing: bool,
    pub(super) parked: bool,
    pub(super) restoring: bool,
    pub(super) walking: bool,
    pub(super) failed: bool,
    /// A thread is short, and its view opens differently.
    pub(super) thread: bool,
}

pub(super) fn should_trim(facts: TrimFacts) -> bool {
    facts.rows > TRIM_ROWS
        && (facts.pinned || facts.place_saved)
        && facts.opened
        && !facts.focused
        && !facts.composing
        && !facts.parked
        && !facts.restoring
        && !facts.walking
        && !facts.failed
        && !facts.thread
}

#[derive(Default)]
pub(crate) struct TrimState {
    timer: std::cell::RefCell<Option<glib::SourceId>>,
    /// Set while the timeline is parked. Map reopens it like a new open.
    pub(crate) parked: std::cell::Cell<bool>,
    parked_up: std::cell::Cell<bool>,
    /// Set by unpark. An open that misses the saved message walks back to it instead of going
    /// to the bottom. Each open clears it.
    pub(crate) walk_on_miss: std::cell::RefCell<Option<String>>,
    /// A walk that another view's open stopped, with this view's timeline generation. The next
    /// map resumes it if the timeline is unchanged.
    pub(crate) resume_walk: std::cell::RefCell<Option<(String, u64)>>,
    on_parked: std::cell::RefCell<Option<Box<dyn Fn()>>>,
}

impl TrimState {
    fn stop_timer(&self) {
        if let Some(id) = self.timer.take() {
            id.remove();
        }
    }

    fn mark_parked(&self) {
        self.parked.set(true);
        if let Some(on_parked) = self.on_parked.borrow().as_ref() {
            on_parked();
        }
    }

    #[cfg(test)]
    fn armed(&self) -> bool {
        self.timer.borrow().is_some()
    }
}

impl ChatView {
    pub(super) fn arm_trim(&self) {
        self.cancel_trim();
        let weak = self.downgrade();
        let id = glib::timeout_add_local_once(trim_after(), move || {
            let Some(view) = weak.upgrade() else {
                return;
            };
            // The source ended, so a later `remove` must not see it.
            view.imp().trim.timer.take();
            if should_trim(view.trim_facts()) {
                view.park();
            }
        });
        self.imp().trim.timer.replace(Some(id));
    }

    pub(super) fn cancel_trim(&self) {
        self.imp().trim.stop_timer();
    }

    fn trim_facts(&self) -> TrimFacts {
        let imp = self.imp();
        TrimFacts {
            rows: imp.log.get().map_or(0, TimelineLog::len),
            pinned: imp.scroll.stick_bottom.get(),
            place_saved: self.saved_place_id().is_some(),
            focused: self.is_focused(),
            opened: imp.opened.get(),
            composing: imp.composer.in_context(),
            parked: imp.pending_timeline.borrow().is_some(),
            restoring: imp.read.pending_restore.get(),
            walking: imp.scroll.event_walk.borrow().is_some(),
            failed: imp.load_failed.get(),
            thread: imp.is_thread.get(),
        }
    }

    pub(crate) fn park(&self) {
        let imp = self.imp();
        let Some(sdk_room) = imp.room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        let thread = imp.thread_root.borrow().clone();
        let rows = imp.log.get().map_or(0, TimelineLog::len);
        imp.trim.parked_up.set(!imp.scroll.stick_bottom.get());
        self.drop_log();
        imp.read.drop_receipt();
        imp.pending_timeline.replace(Some((sdk_room, thread)));
        imp.trim.mark_parked();
        tracing::debug!(rows, "released history of off-screen timeline");
    }

    /// Sets the read state of a parked timeline, like a new open. Map calls it before opening.
    pub(super) fn unpark(&self) {
        if !self.imp().trim.parked.replace(false) {
            return;
        }
        let room = self.imp().room.borrow().clone();
        if let Some(room) = room {
            self.prime_read_state(&room);
        }
        let imp = self.imp();
        let target = imp
            .read
            .pending_place
            .borrow()
            .as_ref()
            .map(|(id, _)| id.clone());
        if imp.trim.parked_up.replace(false) {
            imp.trim.walk_on_miss.replace(target);
        }
    }

    pub(super) fn resume_place_walk(&self) {
        let imp = self.imp();
        let Some((event_id, generation)) = imp.trim.resume_walk.take() else {
            return;
        };
        if imp.timeline_generation.is_current(generation)
            && imp.scroll.event_walk.borrow().is_none()
        {
            self.walk_to_place(&event_id);
        }
    }

    // The saved place's message, unless the view was at the bottom.
    fn saved_place_id(&self) -> Option<String> {
        let room_id = self.imp().room.borrow().as_ref()?.room_id();
        super::place::recall(&room_id).map(|(event_id, _)| event_id)
    }

    /// Runs `handler` after the trim parks the timeline, and the tab uses it to release its thread
    /// list.
    pub(crate) fn set_parked_handler(&self, handler: impl Fn() + 'static) {
        self.imp().trim.on_parked.replace(Some(Box::new(handler)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mark_parked_sets_flag_handler() {
        let trim = TrimState::default();
        trim.mark_parked();
        assert!(trim.parked.get(), "no handler: the mark still sets");
        let calls = std::rc::Rc::new(std::cell::Cell::new(0));
        trim.on_parked.replace(Some(Box::new({
            let calls = std::rc::Rc::clone(&calls);
            move || calls.set(calls.get() + 1)
        })));
        trim.parked.set(false);
        trim.mark_parked();
        assert!(trim.parked.get());
        assert_eq!(calls.get(), 1);
        trim.stop_timer();
        assert!(!trim.armed());
    }

    fn tall() -> TrimFacts {
        TrimFacts {
            rows: TRIM_ROWS + 1,
            pinned: true,
            place_saved: false,
            focused: false,
            opened: true,
            composing: false,
            parked: false,
            restoring: false,
            walking: false,
            failed: false,
            thread: false,
        }
    }

    #[test]
    fn only_long_idle_timeline_trimmed() {
        assert!(should_trim(tall()));
        let keeps = [
            TrimFacts {
                rows: TRIM_ROWS,
                ..tall()
            },
            TrimFacts {
                pinned: false,
                ..tall()
            },
            TrimFacts {
                opened: false,
                ..tall()
            },
            TrimFacts {
                focused: true,
                ..tall()
            },
            TrimFacts {
                composing: true,
                ..tall()
            },
            TrimFacts {
                parked: true,
                ..tall()
            },
            TrimFacts {
                restoring: true,
                ..tall()
            },
            TrimFacts {
                walking: true,
                ..tall()
            },
            TrimFacts {
                failed: true,
                ..tall()
            },
            TrimFacts {
                thread: true,
                ..tall()
            },
        ];
        for facts in keeps {
            assert!(!should_trim(facts), "{facts:?}");
        }
    }

    #[test]
    fn scrolled_up_trims_with_place() {
        let up = TrimFacts {
            pinned: false,
            ..tall()
        };
        assert!(!should_trim(up));
        assert!(should_trim(TrimFacts {
            place_saved: true,
            ..up
        }));
        assert!(!should_trim(TrimFacts {
            place_saved: true,
            composing: true,
            ..up
        }));
    }

    #[test]
    fn hidden_fifty_row_timeline_trimmed() {
        assert!(should_trim(TrimFacts { rows: 50, ..tall() }));
    }

    #[test]
    fn timer_stops_on_cancel_shutdown() {
        skip_without_gtk!();
        let view = ChatView::default();
        view.arm_trim();
        assert!(view.imp().trim.armed());
        view.cancel_trim();
        assert!(!view.imp().trim.armed());
        view.arm_trim();
        view.shutdown();
        assert!(!view.imp().trim.armed());
    }

    fn sdk_room() -> (
        matrix_sdk::test_utils::mocks::MatrixMockServer,
        matrix_sdk::Room,
    ) {
        let context = glib::MainContext::new();
        context.block_on(crate::test_support::on_runtime(async {
            let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            let room_id = matrix_sdk::ruma::room_id!("!trim:localhost");
            let room = server.sync_joined_room(&client, room_id).await;
            (server, room)
        }))
    }

    #[test]
    fn parked_timeline_restores_bottom_draft() {
        skip_without_gtk!();
        let (_server, room) = sdk_room();
        let view = ChatView::default();
        let parked = std::rc::Rc::new(std::cell::Cell::new(false));
        view.set_parked_handler({
            let parked = std::rc::Rc::clone(&parked);
            move || parked.set(true)
        });
        view.imp()
            .room
            .replace(Some(crate::models::RoomObject::new(&room)));
        view.set_composer_text("half a thought");
        view.imp().opened.set(true);
        view.imp().read.queue_receipt(true);
        view.imp().scroll.stick_bottom.set(false);

        view.park();
        let imp = view.imp();
        assert!(imp.pending_timeline.borrow().is_some(), "the log is parked");
        assert!(!imp.opened.get());
        assert!(!imp.read.receipt_queued());
        assert!(parked.get(), "tab notified");
        assert_eq!(view.composer_text(), "half a thought");

        view.unpark();
        assert!(!imp.trim.parked.get());
        assert!(imp.scroll.stick_bottom.get(), "sticks to bottom");
    }

    #[test]
    fn scrolled_view_returns_to_place() {
        skip_without_gtk!();
        let (_server, room) = sdk_room();
        let view = ChatView::default();
        let object = crate::models::RoomObject::new(&room);
        crate::chat::place::remember(
            &object.room_id(),
            crate::chat::place::Place::At {
                event_id: "$old:localhost".into(),
                offset: 12.0,
            },
        );
        view.imp().room.replace(Some(object));
        view.imp().opened.set(true);
        view.imp().scroll.stick_bottom.set(false);
        assert!(view.trim_facts().place_saved);

        view.park();
        view.unpark();
        let imp = view.imp();
        assert_eq!(
            imp.read
                .pending_place
                .borrow()
                .as_ref()
                .map(|p| p.0.as_str()),
            Some("$old:localhost"),
            "saved message first"
        );
        assert_eq!(
            imp.trim.walk_on_miss.borrow().as_deref(),
            Some("$old:localhost")
        );

        view.place_missed(imp.read.place_round());
        assert!(imp.trim.walk_on_miss.borrow().is_none());
        assert_eq!(view.walking_to().as_deref(), Some("$old:localhost"));
        assert!(!imp.scroll.stick_bottom.get(), "no bottom jump");
    }

    #[test]
    fn missed_place_goes_bottom_untrimmed() {
        skip_without_gtk!();
        let view = ChatView::default();
        let imp = view.imp();
        imp.read.arm_place(Some(("$gone:localhost".into(), 0.0)));
        let stale = imp.read.place_round();
        imp.read.arm_place(Some(("$newer:localhost".into(), 0.0)));
        imp.scroll.stick_bottom.set(false);
        view.place_missed(stale);
        assert!(
            imp.read.pending_place.borrow().is_some(),
            "later open keeps place"
        );
        assert!(!imp.scroll.stick_bottom.get());

        view.place_missed(imp.read.place_round());
        assert!(imp.read.pending_place.borrow().is_none());
        assert!(view.walking_to().is_none());
        assert!(imp.scroll.stick_bottom.get(), "no trim: the bottom");
    }

    #[test]
    fn walk_resumes_on_same_timeline() {
        skip_without_gtk!();
        let (_server, room) = sdk_room();
        let view = ChatView::default();
        view.imp()
            .room
            .replace(Some(crate::models::RoomObject::new(&room)));
        let imp = view.imp();
        let old = imp.timeline_generation.current();
        imp.timeline_generation.bump();
        imp.trim
            .resume_walk
            .replace(Some(("$old:localhost".into(), old)));
        view.resume_place_walk();
        assert!(view.walking_to().is_none(), "another timeline: no walk");
        assert!(imp.trim.resume_walk.borrow().is_none());

        let now = imp.timeline_generation.current();
        imp.trim
            .resume_walk
            .replace(Some(("$old:localhost".into(), now)));
        view.resume_place_walk();
        assert_eq!(view.walking_to().as_deref(), Some("$old:localhost"));
    }

    #[test]
    fn plain_open_forgets_walk() {
        skip_without_gtk!();
        let (_server, room) = sdk_room();
        let view = ChatView::default();
        let object = crate::models::RoomObject::new(&room);
        view.imp()
            .trim
            .walk_on_miss
            .replace(Some("$stale:localhost".into()));
        view.imp()
            .trim
            .resume_walk
            .replace(Some(("$stale:localhost".into(), 0)));
        view.prime_read_state(&object);
        assert!(view.imp().trim.walk_on_miss.borrow().is_none());
        assert!(view.imp().trim.resume_walk.borrow().is_none());
    }
}
