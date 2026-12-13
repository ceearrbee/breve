//! Routes commands to the timeline task of the view.

use adw::subclass::prelude::*;

use super::ChatView;
use crate::matrix::TimelineCommand;

impl ChatView {
    /// With no timeline open, a user-requested command gets a toast instead of being dropped.
    pub(super) fn send_command(&self, command: TimelineCommand) {
        // Posts wait for the live timeline. A view at a message can be a thread.
        let Some(command) = self.hold_post(command) else {
            return;
        };
        let stated = command.asked_by_user();
        let sent = match self.imp().command.borrow().as_ref() {
            Some(sender) => sender.send(command).is_ok(),
            None => false,
        };
        if !sent && stated {
            self.toast_not_open();
        }
    }

    pub(super) fn timeline_open(&self) -> bool {
        self.imp()
            .command
            .borrow()
            .as_ref()
            .is_some_and(|sender| !sender.is_closed())
    }

    pub(super) fn toast_not_open(&self) {
        self.toast(&gettextrs::gettext(
            "The conversation is not open yet. Try again in a few seconds.",
        ));
    }
}
