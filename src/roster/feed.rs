//! Per-session tasks that feed the buddy list with room-list diffs and the recovery state. A
//! new session stops the previous session's tasks.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::{is_settled_at_top, RosterView};
use crate::matrix::RoomDiffReceiver;

impl RosterView {
    /// Each login installs a new receiver and stops the previous task.
    pub(crate) fn bind(&self, mut receiver: RoomDiffReceiver) {
        self.stop_diffs();
        let task = glib::spawn_future_local(weak!(self as view, async move {
            // Load the drafts after the first batch. The load removes the
            // drafts of rooms the account left, and before the first batch the set is empty.
            let mut drafts_loaded = false;
            while let Some(diffs) = receiver.recv().await {
                let diffs = crate::support::runtime::with_waiting(diffs, &mut receiver);
                if let Some(roster) = view.imp().roster.get() {
                    let since = glib::monotonic_time() - view.imp().last_scroll_us.get();
                    let at_top =
                        is_settled_at_top(view.imp().list_scroller.vadjustment().value(), since);
                    roster.apply(diffs);
                    // A row that sorts in above the first row moves the list's anchor down and
                    // hides the new row. At the top, the list stays at the top.
                    let list = view.imp().unified_list.get();
                    if at_top && list.model().is_some_and(|model| model.n_items() > 0) {
                        list.scroll_to(0, gtk::ListScrollFlags::empty(), None);
                    }
                    view.mark_first_paint(&list);
                    let client = view.imp().client.borrow().clone();
                    if let (false, Some(client)) = (drafts_loaded, client) {
                        drafts_loaded = true;
                        crate::chat::load_drafts(client, roster.room_ids());
                    }
                }
                crate::support::runtime::yield_to_main().await;
            }
        }));
        self.imp().diff_task.replace(Some(task));
    }

    // Records the first frame after `list` got rows, once per run.
    fn mark_first_paint(&self, list: &gtk::ListView) {
        use crate::support::metrics::{reached, Mark};
        if reached(Mark::RosterPainted) || list.model().is_none_or(|model| model.n_items() == 0) {
            return;
        }
        crate::support::metrics::reach_after_paint(self, Mark::RosterPainted);
    }

    /// Called when the window goes away, but the client lives on for the next session.
    pub(crate) fn stop_session_tasks(&self) {
        self.stop_diffs();
        self.stop_recovery_watch();
    }

    /// The room list keeps running for the next buddy list that attaches.
    pub(super) fn stop_diffs(&self) {
        if let Some(task) = self.imp().diff_task.take() {
            task.abort();
        }
    }

    pub(super) fn stop_recovery_watch(&self) {
        if let Some(task) = self.imp().recovery_task.take() {
            task.abort();
        }
    }
}
