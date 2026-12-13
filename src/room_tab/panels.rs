//! Side panel of a room tab, which shows members, threads and pins one page at a time.
//! It reopens at the page it showed last.

use super::*;

/// Panel width, in sp, from which the switcher shows full page names.
/// Below that width, the switcher shows icons.
pub(super) const SIDE_LABELS_FIT_SP: f64 = 390.0;

const SIDE_LABEL_SP: f64 = 100.0;

/// Width, in sp, at which the names of `pages` pages fit. [`SIDE_LABELS_FIT_SP`] covers three.
pub(super) fn side_labels_fit_sp(pages: usize) -> f64 {
    let more = u32::try_from(pages.saturating_sub(3)).unwrap_or(u32::MAX);
    SIDE_LABELS_FIT_SP + SIDE_LABEL_SP * f64::from(more)
}

#[cfg(test)]
pub(super) fn side_labels_breakpoint(switcher: &adw::InlineViewSwitcher) -> adw::Breakpoint {
    side_labels_breakpoint_for(switcher, 3)
}

pub(super) fn side_labels_breakpoint_for(
    switcher: &adw::InlineViewSwitcher,
    pages: usize,
) -> adw::Breakpoint {
    let breakpoint = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        side_labels_fit_sp(pages),
        adw::LengthUnit::Sp,
    ));
    breakpoint.add_setter(
        switcher,
        "display-mode",
        Some(&adw::InlineViewSwitcherDisplayMode::Icons.to_value()),
    );
    breakpoint
}

/// A thread open in the side panel has its own composer, so the main one hides.
pub(super) fn is_main_composer_visible(
    panel_open: bool,
    page: Option<&str>,
    inner: Option<&str>,
) -> bool {
    !(panel_open && page == Some("thread") && inner == Some("chat"))
}

/// Tab width, in sp, below which the side panel overlays the chat. It is the narrowest readable
/// chat plus the narrowest side panel.
pub(super) const SIDE_BESIDE_SP: f64 = 600.0;

pub(super) fn side_over_breakpoint(split: &adw::OverlaySplitView) -> adw::Breakpoint {
    let breakpoint = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        SIDE_BESIDE_SP,
        adw::LengthUnit::Sp,
    ));
    breakpoint.add_setter(split, "collapsed", Some(&true.to_value()));
    breakpoint
}

impl RoomTab {
    pub(crate) fn setup_side_overlay(&self) {
        let imp = self.imp();
        imp.tab_bin
            .add_breakpoint(side_over_breakpoint(&imp.side_split));
    }

    pub(super) fn sync_main_composer(&self) {
        self.imp()
            .chat_view
            .set_composer_visible(self.main_composer_on());
    }

    pub(super) fn main_composer_on(&self) -> bool {
        let imp = self.imp();
        let page = imp.side_stack.visible_child_name();
        let inner = imp.thread_inner.visible_child_name();
        is_main_composer_visible(
            imp.side_split.shows_sidebar(),
            page.as_deref(),
            inner.as_deref(),
        )
    }

    /// Runs again when the visible pages change, for example when a docked widget adds one.
    pub(super) fn update_side_labels(&self) {
        let imp = self.imp();
        let pages = imp.side_stack.pages();
        let shown = crate::support::list_model::items::<adw::ViewStackPage>(&pages)
            .filter(adw::ViewStackPage::is_visible)
            .count();
        if let Some(old) = imp.side_labels.take() {
            imp.side_bin.remove_breakpoint(&old);
        }
        let breakpoint = side_labels_breakpoint_for(&imp.side_switcher, shown);
        imp.side_bin.add_breakpoint(breakpoint.clone());
        imp.side_labels.replace(Some(breakpoint));
    }

    pub(crate) fn tools_button(&self) -> gtk::MenuButton {
        self.imp().header_overflow.get()
    }

    /// A bottom-pinned timeline is pinned again after the reflow.
    pub(super) fn close_side_panel(&self) {
        let imp = self.imp();
        let pinned = imp.chat_view.is_pinned();
        imp.side_split.set_show_sidebar(false);
        if pinned {
            imp.chat_view.repin_on_idle();
        }
    }

    pub(super) fn toggle_side_panel(&self) {
        let imp = self.imp();
        if imp.side_split.shows_sidebar() {
            self.close_side_panel();
            return;
        }
        let last = imp.side_stack.visible_child_name();
        self.open_side_panel_at(last.as_deref().unwrap_or("participants"));
    }

    pub(super) fn open_side_panel_at(&self, page: &str) {
        let imp = self.imp();
        let pinned = imp.chat_view.is_pinned();
        imp.side_stack.set_visible_child_name(page);
        imp.side_split.set_show_sidebar(true);
        self.ensure_side_page_loaded(page);
        if pinned {
            imp.chat_view.repin_on_idle();
        }
    }

    pub(super) fn ensure_side_page_loaded(&self, page: &str) {
        match page {
            "thread" => self.ensure_thread_list_loaded(),
            "participants" => self.ensure_members_loaded(),
            super::pins::PAGE => self.ensure_pins_loaded(),
            _ => {}
        }
    }

    pub(super) fn sync_panel_toggle(&self) {
        let imp = self.imp();
        let open = imp.side_split.shows_sidebar();
        if imp.panel_toggle.is_active() != open {
            imp.panel_toggle.set_active(open);
        }
    }

    pub(super) fn open_members_panel(&self) {
        self.open_side_panel_at("participants");
    }

    pub(super) fn open_threads_panel(&self) {
        self.after_leaving_panel_recording(Self::show_thread_list);
    }

    fn show_thread_list(&self) {
        let pinned = self.imp().chat_view.is_pinned();
        self.leave_panel_thread();
        self.imp().side_stack.set_visible_child_name("thread");
        self.imp().side_split.set_show_sidebar(true);
        self.ensure_thread_list_loaded();
        if pinned {
            self.imp().chat_view.repin_on_idle();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The side panel is at most 400 sp wide, so a fourth page shows icons only.
    #[test]
    fn label_width_grows_at_four() {
        assert!((side_labels_fit_sp(3) - SIDE_LABELS_FIT_SP).abs() < f64::EPSILON);
        assert!((side_labels_fit_sp(2) - SIDE_LABELS_FIT_SP).abs() < f64::EPSILON);
        assert!(side_labels_fit_sp(4) > 400.0);
    }
}
