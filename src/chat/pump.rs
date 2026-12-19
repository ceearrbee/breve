//! Applies timeline diff batches to an open chat, keeps the scroll in place and tracks
//! back-pagination. A view reset bumps `timeline_generation`, which stops the old pump.

use super::*;
use matrix_sdk_ui::eyeball_im::VectorDiff;

pub(super) type TimelineOpened = Result<
    (
        crate::matrix::TimelineDiffReceiver,
        CommandSender,
        crate::matrix::TimelineStatusReceiver,
    ),
    crate::matrix::TimelineError,
>;

// The view while it exists and shows the timeline of `generation`. `reset_view` bumps the
// generation. A pump for an older timeline then stops and writes nothing into the new store.
fn live(weak: &glib::WeakRef<ChatView>, generation: u64) -> Option<ChatView> {
    let view = weak.upgrade()?;
    if !view.imp().timeline_generation.is_current(generation) {
        tracing::debug!(generation, "pump of older timeline stopped");
        return None;
    }
    Some(view)
}

impl ChatView {
    pub(super) fn drive_timeline<F>(&self, opener: F)
    where
        F: std::future::Future<Output = TimelineOpened> + Send + 'static,
    {
        // Weak, upgraded per batch: the view owns the command sender, so a strong ref would keep
        // this channel open and the loop running.
        let weak_view = self.downgrade();
        let generation = self.imp().timeline_generation.current();
        glib::spawn_future_local(async move {
            let (receiver, command, status_rx) =
                match crate::support::runtime::spawn_tokio_try(opener).await {
                    Ok(streams) => streams,
                    Err(error) => {
                        tracing::warn!(%error, "failed to open timeline");
                        if let Some(view) = live(&weak_view, generation) {
                            view.show_open_failure();
                        }
                        return;
                    }
                };
            if let Some(view) = live(&weak_view, generation) {
                view.pump_opened(receiver, command, status_rx, None);
            }
        });
    }

    /// `land` names a message to scroll to after the first batch.
    pub(super) fn pump_opened(
        &self,
        mut receiver: crate::matrix::TimelineDiffReceiver,
        command: CommandSender,
        status_rx: crate::matrix::TimelineStatusReceiver,
        land: Option<String>,
    ) {
        let weak_view = self.downgrade();
        let generation = self.imp().timeline_generation.current();
        self.adopt_timeline(command, status_rx);
        glib::spawn_future_local(async move {
            let mut land = land;
            while let Some(diffs) = receiver.recv().await {
                let Some(view) = live(&weak_view, generation) else {
                    break;
                };
                view.apply_batch(crate::support::runtime::with_waiting(diffs, &mut receiver));
                if let Some(event_id) = land.take() {
                    view.walk_to_message(&event_id);
                }
                drop(view);
                crate::support::runtime::yield_to_main().await;
            }
        });
    }

    fn adopt_timeline(
        &self,
        command: CommandSender,
        status_rx: crate::matrix::TimelineStatusReceiver,
    ) {
        let imp = self.imp();
        imp.command.replace(Some(command));
        // Asked before the receipt below, which moves the marker.
        if imp.read.take_marker_request() {
            self.read_fully_read_marker();
        }
        // A restore doesn't move the fully-read marker on open: that removes the "New messages"
        // divider. The move waits for the bottom.
        if !imp.read.pending_restore.get() {
            self.request_receipt(true);
        }
        imp.opened.set(true);
        self.drive_status(status_rx);
        self.flush_posts();
    }

    fn show_open_failure(&self) {
        self.imp().opened.set(true);
        self.imp().load_failed.set(true);
        self.update_page();
    }

    // Records the first frame of a timeline with rows, and a hidden view records on a later batch.
    fn mark_first_timeline_paint(&self, rows: u32) {
        use crate::support::metrics::{reached, Mark};
        if rows == 0 || !reached(Mark::RoomOpened) || reached(Mark::TimelinePainted) {
            return;
        }
        crate::support::metrics::reach_after_paint(self, Mark::TimelinePainted);
    }

    pub(super) fn apply_batch(
        &self,
        diffs: Vec<VectorDiff<std::sync::Arc<matrix_sdk_ui::timeline::TimelineItem>>>,
    ) {
        let Some(log) = self.imp().log.get() else {
            return;
        };
        let at_bottom = self.at_bottom();
        let pushed = pushed_back(&diffs);
        let start_before = log.reached_start();
        let cleared = clears_log(&diffs);
        let shape = log.apply(diffs);
        self.mark_first_timeline_paint(log.len());
        if drops_history(cleared, start_before, log.reached_start()) {
            self.drop_history_if_cleared();
        }
        // A pure tail append and an annotation-only `Set` batch skip the full O(n) filter.
        self.after_log_updated(shape);
        let appended = self.pushed_content(log, pushed);
        self.maybe_show_earlier_room();
        self.fetch_poll_relations();
        self.capture_first_unread();
        // Saved place and restore scroll to their own message, no bottom pin.
        if self.imp().read.pending_place.borrow().is_some() {
            self.try_restore_place();
            return;
        }
        if self.imp().read.pending_restore.get() {
            self.try_restore_read_position();
            return;
        }
        // Focused on a message: not the live timeline, so no pin and no read receipt.
        if self.is_focused() {
            self.request_newer_if_needed();
            return;
        }
        let follow = crate::settings::FOLLOW_NEW_MESSAGES.get();
        // `stick_bottom` covers layout changes and growing images that briefly leave the view off
        // bottom. With the setting off, a stale `at_bottom` from an earlier batch in this frame
        // must not pin again.
        let pinned = self.imp().scroll.stick_bottom.get() || (at_bottom && follow);
        let others = appended && self.pushed_from_others(log, pushed);
        let follows = super::follow::follows_batch(pinned, follow, others);
        if follows {
            self.scroll_to_bottom();
            if appended {
                self.announce_arrival();
            }
            // Receipt only. The divider stays, and a background tab must not mark a message read.
            self.request_receipt(false);
        } else if pinned {
            self.set_sticky(false);
            self.imp().new_activity.set(true);
            self.update_jump_indicators();
        } else if appended {
            self.imp().new_activity.set(true);
            self.update_jump_indicators();
        }
    }

    // A cache reset (Decline and Block, cache repair) empties the open timeline, so the next page
    // asks for history again. The earlier room drops too, or its rows would lack the divider.
    fn drop_history_if_cleared(&self) {
        self.imp().scroll.refill_autofill();
        if !matches!(
            self.imp().earlier.state.get(),
            super::earlier_room::EarlierRoom::Waiting | super::earlier_room::EarlierRoom::Asking
        ) {
            self.drop_earlier();
        }
    }

    // Drains the back-pagination status channel into the loading banner and failure page.
    fn drive_status(&self, mut status_rx: crate::matrix::TimelineStatusReceiver) {
        let weak_view = self.downgrade();
        let generation = self.imp().timeline_generation.current();
        glib::spawn_future_local(async move {
            use crate::matrix::TimelineStatus;
            while let Some(status) = status_rx.recv().await {
                let Some(view) = live(&weak_view, generation) else {
                    break;
                };
                match status {
                    TimelineStatus::ActionFailed {
                        action,
                        error,
                        reason,
                        unsent,
                    } => {
                        view.toast(&super::action_failure::words(action, &error, reason));
                        if let Some(text) = unsent.filter(|_| view.composer_is_empty()) {
                            view.restore_draft(&text);
                            view.save_draft();
                        }
                        if action == crate::matrix::FailedAction::Voice {
                            view.voice_send_failed();
                        }
                    }
                    TimelineStatus::Receipt { stamp, sent } => view.finish_receipt(stamp, sent),
                    TimelineStatus::Restarted => {
                        view.note_backfill(false, false);
                        view.reopen_after_repair();
                        break;
                    }
                    TimelineStatus::ReachedEnd => view.imp().focus.at_end.set(true),
                    other => view.show_progress(progress_of(&other)),
                }
            }
        });
    }

    fn show_progress(&self, progress: Progress) {
        self.note_backfill(progress.loading, progress.newer);
        self.imp()
            .timeline_list
            .update_state(&[gtk::accessible::State::Busy(progress.loading)]);
        // An empty load sends no diffs, so the end of a load selects the page again. An empty
        // page asks once more.
        if self.imp().load_failed.replace(progress.failed) != progress.failed || progress.idle {
            self.update_page();
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "four independent switches of the view"
)]
struct Progress {
    loading: bool,
    newer: bool,
    failed: bool,
    idle: bool,
}

fn progress_of(status: &crate::matrix::TimelineStatus) -> Progress {
    use crate::matrix::TimelineStatus as Status;
    match status {
        Status::Loading => Progress {
            loading: true,
            ..Progress::default()
        },
        Status::LoadingNewer => Progress {
            loading: true,
            newer: true,
            ..Progress::default()
        },
        Status::Failed => Progress {
            failed: true,
            ..Progress::default()
        },
        Status::Idle => Progress {
            idle: true,
            ..Progress::default()
        },
        _ => Progress::default(),
    }
}

pub(super) fn clears_log<T>(diffs: &[VectorDiff<T>]) -> bool {
    diffs
        .iter()
        .any(|d| matches!(d, VectorDiff::Clear | VectorDiff::Reset { .. }))
}

/// A batch drops history if it replaced the timeline or removed the start marker. With local echoes
/// the SDK clears with removes instead of a `Clear`.
pub(super) fn drops_history(cleared: bool, start_before: bool, start_after: bool) -> bool {
    cleared || (start_before && !start_after)
}

#[cfg(test)]
mod tests {
    use super::{progress_of, Progress};
    use crate::matrix::TimelineStatus;

    #[test]
    fn loading_newer_sets_both_flags() {
        let newer = progress_of(&TimelineStatus::LoadingNewer);
        assert!(newer.loading && newer.newer && !newer.failed);
        let older = progress_of(&TimelineStatus::Loading);
        assert!(older.loading && !older.newer);
    }

    #[test]
    fn failed_and_idle_stand_alone() {
        assert_eq!(
            progress_of(&TimelineStatus::Failed),
            Progress {
                failed: true,
                ..Progress::default()
            }
        );
        assert_eq!(
            progress_of(&TimelineStatus::Idle),
            Progress {
                idle: true,
                ..Progress::default()
            }
        );
        assert_eq!(
            progress_of(&TimelineStatus::ReachedEnd),
            Progress::default()
        );
    }
}
