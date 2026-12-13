//! Joins the earlier room's timeline above an upgraded room's when that one reaches its start.
//! Unread counts, receipts, search, pins and export stay with each room.

use super::*;

/// Progress of joining the earlier timeline, and a view reset starts over.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum EarlierRoom {
    #[default]
    Waiting,
    Asking,
    Shown,
    /// No earlier room to join, so the start row keeps its button.
    Refused,
}

impl ChatView {
    pub(super) fn history_reached_start(&self) -> bool {
        let imp = self.imp();
        let own = imp
            .log
            .get()
            .is_some_and(crate::models::TimelineLog::reached_start);
        own && imp.earlier.reached_start()
    }

    /// Pages the earlier room once the room's own timeline has reached its start.
    pub(super) fn page_older(&self) {
        let imp = self.imp();
        let own_done = imp
            .log
            .get()
            .is_some_and(crate::models::TimelineLog::reached_start);
        if own_done && imp.earlier.request_page() {
            return;
        }
        self.send_command(TimelineCommand::Paginate);
    }

    pub(super) fn room_of_row(&self, item: &TimelineItemObject) -> Option<matrix_sdk::Room> {
        if item.earlier() {
            return self.imp().earlier.room.borrow().clone();
        }
        self.imp().room.borrow().as_ref().and_then(RoomObject::room)
    }

    pub(super) fn drop_earlier(&self) {
        let imp = self.imp();
        imp.earlier.forget();
        if let Some(log) = imp.log.get() {
            log.set_divider(false);
        }
    }

    /// Called after each batch. It checks once, when the whole timeline has reached its start.
    pub(super) fn maybe_show_earlier_room(&self) {
        let imp = self.imp();
        if imp.earlier.state.get() != EarlierRoom::Waiting
            || imp.is_thread.get()
            || self.is_focused()
            || !imp
                .log
                .get()
                .is_some_and(crate::models::TimelineLog::reached_start)
        {
            return;
        }
        let Some(room) = imp.room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        imp.earlier.state.set(EarlierRoom::Asking);
        let generation = imp.timeline_generation.current();
        crate::support::widgets::on_tokio(
            self,
            async move {
                let earlier = crate::matrix::predecessor_above(&room).await?;
                let opened = crate::matrix::open(earlier.clone()).await;
                match opened {
                    Ok(streams) => Some((earlier, streams)),
                    Err(error) => {
                        tracing::warn!(%error, "failed to open earlier room's timeline");
                        None
                    }
                }
            },
            move |view, found| {
                let imp = view.imp();
                if !imp.timeline_generation.is_current(generation) {
                    return;
                }
                // Timelines cleared during the lookup lost their start, so ask again when it
                // returns.
                if !imp
                    .log
                    .get()
                    .is_some_and(crate::models::TimelineLog::reached_start)
                {
                    imp.earlier.state.set(EarlierRoom::Waiting);
                    return;
                }
                // A stopped lookup isn't asked again on each batch.
                match found {
                    Ok(Some((earlier, (diffs, command, status)))) => {
                        view.adopt_earlier(earlier, diffs, command, status);
                    }
                    Ok(None) | Err(_) => imp.earlier.state.set(EarlierRoom::Refused),
                }
            },
        );
    }

    fn adopt_earlier(
        &self,
        earlier: matrix_sdk::Room,
        mut diffs: crate::matrix::TimelineDiffReceiver,
        command: CommandSender,
        status: crate::matrix::TimelineStatusReceiver,
    ) {
        let imp = self.imp();
        imp.earlier.show(earlier, command);
        if let Some(log) = imp.log.get() {
            log.set_divider(true);
        }
        let generation = imp.timeline_generation.current();
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            while let Some(batch) = diffs.recv().await {
                let Some(view) = live_earlier(&weak, generation) else {
                    break;
                };
                let batch = crate::support::runtime::with_waiting(batch, &mut diffs);
                if let Some(log) = view.imp().earlier.log.get() {
                    let shape = log.apply(batch);
                    view.after_log_updated(shape);
                }
                drop(view);
                crate::support::runtime::yield_to_main().await;
            }
        });
        self.watch_earlier_status(status);
    }

    pub(super) fn watch_earlier_status(&self, mut status: crate::matrix::TimelineStatusReceiver) {
        let generation = self.imp().timeline_generation.current();
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            while let Some(state) = status.recv().await {
                let Some(view) = live_earlier(&weak, generation) else {
                    break;
                };
                let loading = state == crate::matrix::TimelineStatus::Loading;
                view.note_backfill(loading, false);
                // `Restarted` (dead cache) or a failed first fill ends the join, so the start row
                // offers View Older Messages again.
                if matches!(
                    state,
                    crate::matrix::TimelineStatus::Failed
                        | crate::matrix::TimelineStatus::Restarted
                ) {
                    tracing::warn!(?state, "earlier room's timeline stopped; showing one room");
                    view.drop_earlier();
                    view.imp().earlier.state.set(EarlierRoom::Refused);
                    view.after_log_updated(crate::models::BatchShape::full());
                    break;
                }
            }
        });
    }
}

fn live_earlier(weak: &glib::WeakRef<ChatView>, generation: u64) -> Option<ChatView> {
    let view = weak.upgrade()?;
    let imp = view.imp();
    (imp.timeline_generation.is_current(generation) && imp.earlier.is_shown()).then_some(view)
}
