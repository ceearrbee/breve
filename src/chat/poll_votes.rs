//! Votes on a stable poll that have no timeline row, such as Element's unstable vote or end.
//! Relations of each stable poll in view are read once per open.
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::ChatView;
use crate::matrix::TimelineCommand;

impl ChatView {
    /// Requests relations of polls not yet requested, and a view out of sight waits until shown.
    pub(super) fn fetch_poll_relations(&self) {
        if !self.on_screen() {
            return;
        }
        let imp = self.imp();
        let Some(log) = imp.log.get() else {
            return;
        };
        let Some(command) = imp.command.borrow().clone() else {
            return;
        };
        let generation = imp.timeline_generation.current();
        for poll_id in log.take_polls_to_fetch() {
            let Ok(event_id) = matrix_sdk::ruma::OwnedEventId::try_from(poll_id.as_str()) else {
                continue;
            };
            let (reply, answer) = tokio::sync::oneshot::channel();
            let request = TimelineCommand::PollRelations {
                poll_id: event_id,
                reply,
            };
            if command.send(request).is_err() {
                return;
            }
            let weak = self.downgrade();
            glib::spawn_future_local(async move {
                // A closed timeline drops the sender, and the poll keeps its count.
                let Ok(events) = answer.await else {
                    return;
                };
                let Some(view) = weak.upgrade() else {
                    return;
                };
                if !view.imp().timeline_generation.is_current(generation) {
                    return;
                }
                if let Some(log) = view.imp().log.get() {
                    log.add_fetched_relations(&poll_id, &events);
                }
            });
        }
    }
}
