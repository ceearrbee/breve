//! Tells whether the user can see a conversation.
//! The all-tabs grid maps each tab with a stale snapshot for one frame, so mapping isn't enough.

use std::time::Duration;

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::ChatView;

// All-tabs grid close animation (libadwaita `TRANSITION_DURATION`), and deferred work waits for it.
const GRID_CLOSES: Duration = Duration::from_millis(400);

pub(crate) fn on_screen(selected: bool, grid_open: bool) -> bool {
    selected && !grid_open
}

impl ChatView {
    pub(crate) fn on_screen(&self) -> bool {
        self.is_mapped()
            && on_screen(
                self.is_selected_tab(),
                self.tab_grid().is_some_and(|grid| grid.is_open()),
            )
    }

    fn tab_grid(&self) -> Option<adw::TabOverview> {
        self.ancestor(adw::TabOverview::static_type())
            .and_downcast()
    }

    // A view in no tabs counts as selected.
    fn is_selected_tab(&self) -> bool {
        let Some(tabs) = self
            .ancestor(adw::TabView::static_type())
            .and_downcast::<adw::TabView>()
        else {
            return true;
        };
        tabs.selected_page()
            .is_some_and(|page| self.is_ancestor(&page.child()) || page.child() == *self)
    }

    /// Runs deferred work now, or after the grid closes.
    pub(super) fn on_map(&self) {
        self.cancel_trim();
        self.follow_tab_grid();
        self.repin_after_map();
        if self.on_screen() {
            self.run_shown_work();
        }
    }

    pub(super) fn on_unmap(&self) {
        // The left-off mark holds back receipts while the user stays. After the user leaves,
        // the next read clears it.
        self.mark_left_off();
        self.imp().scroll.follow.viewed.set(false);
        self.imp().read.hold_receipts.set(false);
        self.save_place();
        self.pause_media();
        self.hold_recording();
        self.unfollow_tab_grid();
        self.unwatch_window_active();
        // The list is a popover of the composer. It stays open over a view that's out of
        // sight, and shows again after the view maps.
        self.hide_mention_popover();
        self.arm_trim();
    }

    /// The completion list takes no focus and doesn't hide itself, so a window that stays
    /// inactive closes it.
    pub(super) fn window_activity_changed(&self, window: &gtk::Window) {
        let weak = window.downgrade();
        self.focus_changed(window.is_active(), move || {
            weak.upgrade().is_some_and(|window| !window.is_active())
        });
    }

    /// After the wait, `still_inactive` says whether the focus is still away.
    pub(super) fn focus_changed(&self, active: bool, still_inactive: impl Fn() -> bool + 'static) {
        self.flush_pending_receipt();
        if active {
            self.imp().scroll.follow.viewed.set(self.on_screen());
            return;
        }
        if self.on_screen() {
            self.mark_left_off();
        }
        self.imp().scroll.follow.viewed.set(false);
        crate::support::away_wait::after_wait(self, still_inactive, |view| {
            view.hide_mention_popover();
        });
    }

    fn pause_media(&self) {
        let list = self.imp().timeline_list.get();
        for row in super::unread_jump::realized_rows(list.upcast_ref()) {
            row.pause_media();
        }
    }

    // Queued receipts, settings changes, composer loads and a parked timeline.
    fn run_shown_work(&self) {
        let active = self
            .root()
            .and_downcast::<gtk::Window>()
            .is_some_and(|window| window.is_active());
        self.imp().scroll.follow.viewed.set(active);
        self.unpark();
        self.watch_window_active();
        self.flush_pending_receipt();
        self.flush_pending_updates();
        self.flush_pending_composer_loads();
        self.flush_pending_timeline();
        self.resume_place_walk();
        self.fetch_poll_relations();
        self.reage_now();
    }

    fn follow_tab_grid(&self) {
        self.unfollow_tab_grid();
        let Some(grid) = self.tab_grid() else {
            return;
        };
        let weak = self.downgrade();
        let handler = grid.connect_open_notify(move |grid| {
            let Some(view) = weak.upgrade() else {
                return;
            };
            if let Some(source) = view.imp().after_grid.take() {
                source.remove();
            }
            if grid.is_open() {
                return;
            }
            let weak = view.downgrade();
            let source = glib::timeout_add_local_once(GRID_CLOSES, move || {
                let Some(view) = weak.upgrade() else {
                    return;
                };
                view.imp().after_grid.take();
                if view.on_screen() {
                    view.run_shown_work();
                }
            });
            view.imp().after_grid.replace(Some(source));
        });
        self.imp()
            .tab_grid_watch
            .replace(Some((grid.downgrade(), handler)));
    }

    fn unfollow_tab_grid(&self) {
        if let Some(source) = self.imp().after_grid.take() {
            source.remove();
        }
        if let Some((grid, handler)) = self.imp().tab_grid_watch.take() {
            if let Some(grid) = grid.upgrade() {
                grid.disconnect(handler);
            }
        }
    }
}
