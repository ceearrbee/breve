//! Onboarding walk of a conversation: bar buttons, message box and expression button.

use super::*;
use crate::onboarding::eligibility::{CoachStep, CONVERSATION_STEPS};
use crate::onboarding::walks::{self, WalkId};

impl RoomTab {
    pub(super) fn watch_walk(&self) {
        let tab = self.downgrade();
        self.imp().panel_toggle.connect_map(move |anchor| {
            let tab = tab.clone();
            walks::arrive(WalkId::Conversation, anchor, move || {
                let tab = tab.clone();
                walks::steps_with_copy(&CONVERSATION_STEPS, move |step| {
                    tab.upgrade()?.chat_view().onboarding_target(step)
                })
            });
        });
    }

    pub(crate) fn bar_button(&self, step: CoachStep) -> Option<gtk::Widget> {
        let imp = self.imp();
        Some(match step {
            CoachStep::RoomSearch => imp.search_button.get().upcast(),
            CoachStep::PanelsButton => imp.panel_toggle.get().upcast(),
            CoachStep::RoomMenu => imp.header_overflow.get().upcast(),
            _ => return None,
        })
    }
}
