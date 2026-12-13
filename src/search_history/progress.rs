use std::rc::Rc;
use std::time::Duration;

use super::model::Plan;
use super::session::Session;

const TICK: Duration = Duration::from_millis(250);

impl Session {
    /// The timer stops when the read ends.
    pub(super) fn watch_progress(self: &Rc<Self>) {
        if let Some(timer) = self.progress_timer.take() {
            timer.remove();
        }
        self.show_progress();
        let weak = Rc::downgrade(self);
        let timer = glib::timeout_add_local(TICK, move || {
            let Some(session) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if !session.is_busy() {
                session.progress_timer.take();
                return glib::ControlFlow::Break;
            }
            session.show_progress();
            // A load after the first runs below the list, and its status line follows.
            session.redraw_status();
            glib::ControlFlow::Continue
        });
        self.progress_timer.replace(Some(timer));
    }

    fn show_progress(&self) {
        let now = glib::DateTime::now_local().ok();
        let reach = self.scan.borrow().snapshot();
        self.ui
            .progress
            .set_label(&super::reach::loading_words(reach.as_ref(), now.as_ref()));
    }

    /// The history of the homeserver, or what this device holds.
    pub(super) fn reach_line(&self) -> Option<String> {
        let now = glib::DateTime::now_local().ok();
        match self.plan_now() {
            Plan::Browse => self
                .scan
                .borrow()
                .snapshot()
                .map(|reach| super::reach::status_words(&reach, now.as_ref())),
            Plan::Device => self
                .device_reach()
                .map(|reach| super::reach::status_words(&reach, now.as_ref())),
            Plan::Search | Plan::EncryptedWords => None,
        }
    }

    /// Says how far a search of one user's member events looked, when it found nothing.
    pub(super) fn no_membership(&self) -> Option<String> {
        let members_only = super::session::involving(&self.ui.filters.filters()) == Some(true);
        // A stopped read claims nothing about what it didn't read.
        if self.plan_now() != Plan::Browse || !members_only || self.stopped.get() {
            return None;
        }
        let name = self.ui.filters.picked_user_name()?;
        let now = glib::DateTime::now_local().ok();
        Some(super::reach::no_membership_words(
            &name,
            self.scan.borrow().snapshot().as_ref(),
            now.as_ref(),
        ))
    }

    pub(super) fn stop(self: &Rc<Self>) {
        self.stopped.set(true);
        self.set_continuing(false);
        self.stop_work();
        self.end_busy();
        self.forget_question();
        self.show();
    }
}
