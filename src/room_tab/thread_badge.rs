//! Badge of a tab that shows a thread. It counts unread messages of that thread only.

use super::*;
use crate::matrix::thread_counts::ThreadCounts;

impl RoomTab {
    pub(super) fn watch_thread_counts(&self, room: &RoomObject, thread_root: OwnedEventId) {
        self.stop_thread_counts();
        let Some(sdk_room) = room.room() else {
            return;
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let handle =
            crate::support::runtime::spawn_abortable(crate::matrix::thread_counts::watch_one(
                sdk_room.client(),
                sdk_room.room_id().to_owned(),
                thread_root,
                tx,
            ));
        self.imp().thread_counts_watch.replace(Some(handle));
        let tab = self.downgrade();
        glib::spawn_future_local(async move {
            while let Some(update) = rx.recv().await {
                let Some(tab) = tab.upgrade() else {
                    break;
                };
                tab.note_thread_counts(&update.root_event_id, update.counts);
            }
        });
    }

    /// Takes counts for `root` and drops counts of a thread the tab no longer shows.
    pub(crate) fn note_thread_counts(&self, root: &str, counts: ThreadCounts) {
        let shown = self
            .imp()
            .thread_root
            .borrow()
            .as_ref()
            .map(ToString::to_string);
        if shown.as_deref() != Some(root) {
            return;
        }
        self.imp().thread_counts.set(counts);
        crate::chat_window::refresh_tab_title(self);
    }

    pub(super) fn stop_thread_counts(&self) {
        if let Some(watch) = self.imp().thread_counts_watch.take() {
            watch.abort();
        }
        self.imp().thread_counts.set(ThreadCounts::default());
    }

    /// The counts the badge shows when the tab shows a thread, `None` on the room view.
    pub(crate) fn thread_counts(&self) -> Option<ThreadCounts> {
        self.is_thread().then(|| self.imp().thread_counts.get())
    }
}
