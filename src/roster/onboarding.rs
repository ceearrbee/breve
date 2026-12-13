//! Buddy list side of onboarding. It holds the first-steps card for layouts with no Home, the facts
//! that complete a step, and the tips.

use super::*;
use crate::onboarding::checklist::{has_more_than_one, Item};
use crate::onboarding::checklist_card::{self, Place};

const CHECKLIST_MAX_HEIGHT: i32 = 220;

impl RosterView {
    /// Puts the first-steps card under the notice. A scroller caps its height. A short screen
    /// keeps the list in view and the card sets no minimum window height.
    pub(super) fn mount_checklist(&self) {
        let note = self.imp().recovery_note.get();
        if let Some(parent) = note.parent().and_downcast::<gtk::Box>() {
            let card = checklist_card::new(Place::BuddyList);
            let scroller = gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_height(true)
                .max_content_height(CHECKLIST_MAX_HEIGHT)
                .child(&card)
                .build();
            card.bind_property("visible", &scroller, "visible")
                .sync_create()
                .build();
            parent.insert_child_after(&scroller, Some(&note));
        }
    }

    /// Completes steps that happen away from the card: recovery, device verification, a second
    /// conversation. The session aborts the returned task when it ends.
    pub(crate) fn watch_first_steps(&self, client: &Client) -> glib::JoinHandle<()> {
        let mut setup = crate::matrix::watch_setup_done(client);
        let watch = glib::spawn_future_local(async move {
            while let Some(step) = setup.recv().await {
                checklist_card::record(match step {
                    crate::matrix::SetupDone::Recovery => Item::Recovery,
                    crate::matrix::SetupDone::Verified => Item::Verify,
                });
            }
        });
        let Some(roster) = self.imp().roster.get() else {
            return watch;
        };
        let direct = roster.home_direct.clone();
        let rooms = roster.home_rooms.clone();
        let count = move || direct.n_items() + rooms.n_items();
        let check = move || {
            if has_more_than_one(count()) {
                checklist_card::record(Item::Conversation);
            }
        };
        check();
        let check = std::rc::Rc::new(check);
        for model in [roster.home_direct.clone(), roster.home_rooms.clone()] {
            let check = check.clone();
            let handler = model.connect_items_changed(move |_, _, _, _| check());
            self.hold_session_handler(model.upcast(), handler);
        }
        watch
    }

    pub(crate) fn home_button(&self) -> gtk::Widget {
        self.imp().home_button.get().upcast()
    }
}
