//! Home's onboarding walk, using the pointers and text of the full tour.

use gtk::prelude::*;

use super::HomeView;
use crate::onboarding::eligibility::HOME_STEPS;
use crate::onboarding::walks::{self, WalkId};

impl HomeView {
    /// A collapsed icon strip has no button on screen, so the offer then points at Home itself.
    pub(super) fn offer_walk(&self) {
        let Some(window) = self
            .root()
            .and_downcast::<crate::window::MatrixClientWindow>()
        else {
            return;
        };
        let button = window.roster_view().home_button();
        let anchor = if button.is_mapped() {
            button
        } else {
            self.clone().upcast()
        };
        let home = self.downgrade();
        walks::arrive(WalkId::Home, &anchor, move || {
            let home = home.clone();
            walks::steps_with_copy(&HOME_STEPS, move |pane| {
                home.upgrade()?.onboarding_target(pane)
            })
        });
    }
}
