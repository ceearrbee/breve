//! Conversation widgets that the guided tour and one-time tips point at.

use super::*;

impl ChatView {
    /// `None` if the conversation can't show the tip, so the tip stays unmarked and comes back.
    pub(crate) fn tip_target(&self, id: crate::onboarding::state::TipId) -> Option<gtk::Widget> {
        use crate::onboarding::state::TipId;
        let widget: gtk::Widget = match id {
            TipId::RoomOpened | TipId::EncryptedRoom | TipId::SendFailed | TipId::DraftKept => {
                self.imp().message_entry.get().upcast()
            }
            // The side-panel button in the tab's header, whose panel shows the threads.
            TipId::ThreadOpened => self
                .ancestor(crate::room_tab::RoomTab::static_type())
                .and_downcast::<crate::room_tab::RoomTab>()?
                .panel_button()
                .upcast(),
            // The tab's tools menu, which has Search and History. The widgets tip shows on the
            // Widgets tab of Files and Widgets.
            TipId::LongRoom => self
                .ancestor(crate::room_tab::RoomTab::static_type())
                .and_downcast::<crate::room_tab::RoomTab>()?
                .tools_button()
                .upcast(),
            // The rest belong to the buddy list, Home or the members.
            _ => return None,
        };
        (widget.is_mapped() && widget.width() > 0).then_some(widget)
    }

    /// `None` for a view that doesn't own it, or a widget that isn't on screen.
    pub(crate) fn onboarding_target(
        &self,
        step: crate::onboarding::eligibility::CoachStep,
    ) -> Option<gtk::Widget> {
        use crate::onboarding::eligibility::CoachStep;
        let widget: gtk::Widget = match step {
            CoachStep::ExpressionButton => self.imp().expression_button.get().upcast(),
            CoachStep::Composer => self.imp().composer_bar.get().upcast(),
            CoachStep::RoomSearch | CoachStep::PanelsButton | CoachStep::RoomMenu => self
                .ancestor(crate::room_tab::RoomTab::static_type())
                .and_downcast::<crate::room_tab::RoomTab>()?
                .bar_button(step)?,
            _ => return None,
        };
        (widget.is_mapped() && widget.width() > 0).then_some(widget)
    }
}
