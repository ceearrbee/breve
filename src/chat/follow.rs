//! Keeps the timeline pinned to the newest message, and only a user scroll releases the pin.
//! Hidden tabs catch up at their next map. It also places the "New messages" line.

use std::cell::Cell;
use std::time::{Duration, Instant};

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::ChatView;
use crate::matrix::TimelineCommand;
use crate::models::{TimelineItemObject, TimelineLog};

// View moves within this window of a user input count as the user's.
const USER_INPUT_WINDOW: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug)]
#[expect(clippy::struct_excessive_bools)]
pub(super) struct Move {
    pub pinned: bool,
    pub at_bottom: bool,
    pub mapped: bool,
    /// `upper` or `page-size` changed since the last move.
    pub layout_moved: bool,
    pub user_scrolled: bool,
}

/// At the bottom the view is always pinned. A user scroll pins or unpins by where it ends, while
/// an unmapped view or a layout change keeps the current pin.
pub(super) fn pin_after_move(m: Move) -> bool {
    if m.at_bottom {
        return true;
    }
    if m.user_scrolled {
        return false;
    }
    if !m.mapped || m.layout_moved {
        return m.pinned;
    }
    false
}

/// `follow` is the setting. A pinned timeline follows another user's message only when it's on.
/// Batches with no new message from others (a growing image, the user's own echo) stay pinned.
pub(super) fn follows_batch(pinned: bool, follow: bool, others_appended: bool) -> bool {
    pinned && (follow || !others_appended)
}

/// `viewed` is true only while the window has focus. A `queued` receipt means messages arrived
/// while the user wasn't looking, and the "New messages" line then stays before them.
#[expect(clippy::fn_params_excessive_bools)]
pub(super) fn left_at_end(
    viewed: bool,
    pinned: bool,
    held: bool,
    thread: bool,
    queued: bool,
) -> bool {
    viewed && pinned && !held && !thread && !queued
}

#[derive(Default)]
pub(crate) struct Follow {
    last_upper: Cell<f64>,
    last_page_size: Cell<f64>,
    user_input_at: Cell<Option<Instant>>,
    /// A follow requested while out of sight. The next map runs it.
    pub(super) repin_on_map: Cell<bool>,
    /// On screen in the active window.
    pub(super) viewed: Cell<bool>,
}

impl Follow {
    pub(super) fn note_input(&self) {
        self.user_input_at.set(Some(Instant::now()));
    }

    pub(super) fn user_scrolled(&self) -> bool {
        self.user_input_at
            .get()
            .is_some_and(|at| at.elapsed() < USER_INPUT_WINDOW)
    }

    // Records the new values and returns true if either changed.
    fn layout_moved(&self, upper: f64, page_size: f64) -> bool {
        // Both record, as a `||` would skip the second.
        let upper_moved = (self.last_upper.replace(upper) - upper).abs() >= 0.5;
        let page_moved = (self.last_page_size.replace(page_size) - page_size).abs() >= 0.5;
        upper_moved || page_moved
    }
}

impl ChatView {
    pub(super) fn watch_user_scroll(&self) {
        let scrolled = self.imp().scrolled.get();
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = self.downgrade();
        wheel.connect_scroll(move |controller, _, _| {
            // Ctrl and the wheel zoom the room, and the move that follows is a layout change.
            let zoom = controller
                .current_event_state()
                .contains(gtk::gdk::ModifierType::CONTROL_MASK);
            if let Some(view) = weak.upgrade().filter(|_| !zoom) {
                view.imp().scroll.follow.note_input();
            }
            glib::Propagation::Proceed
        });
        scrolled.add_controller(wheel);

        let drag = gtk::GestureDrag::new();
        drag.set_propagation_phase(gtk::PropagationPhase::Capture);
        drag.connect_drag_update(weak!(self as view, move |_, _, _| {
            view.imp().scroll.follow.note_input();
        }));
        scrolled.add_controller(drag);

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = self.downgrade();
        keys.connect_key_pressed(move |_, key, _, _| {
            if is_scroll_key(key) {
                if let Some(view) = weak.upgrade() {
                    view.imp().scroll.follow.note_input();
                }
            }
            glib::Propagation::Proceed
        });
        scrolled.add_controller(keys);
    }

    pub(super) fn pushed_from_others(&self, log: &TimelineLog, pushed: usize) -> bool {
        let filter = self.imp().filter.get();
        let store = log.model();
        let total = store.n_items();
        let first = total.saturating_sub(u32::try_from(pushed).unwrap_or(u32::MAX));
        super::timeline::has_new_content((first..total).filter_map(|index| {
            let item = store.item(index).and_downcast::<TimelineItemObject>()?;
            let shown = !item.is_own() && filter.is_none_or(|filter| filter.match_(&item));
            Some((item.kind(), shown))
        }))
    }

    pub(super) fn pin_after_value_change(&self, at_bottom: bool) -> bool {
        let imp = self.imp();
        let adj = imp.scrolled.vadjustment();
        let m = Move {
            pinned: imp.scroll.stick_bottom.get(),
            at_bottom,
            mapped: self.is_mapped(),
            layout_moved: imp.scroll.follow.layout_moved(adj.upper(), adj.page_size()),
            user_scrolled: imp.scroll.follow.user_scrolled(),
        };
        let pinned = pin_after_move(m);
        if m.pinned && !pinned {
            tracing::debug!(
                value = adj.value(),
                upper = adj.upper(),
                page = adj.page_size(),
                "follow: released by reader"
            );
        }
        pinned
    }

    /// When mapped, a pinned timeline scrolls to its end after its first layout. While out of
    /// sight the adjustment is stale, so a batch's follow waits for this.
    pub(super) fn repin_after_map(&self) {
        let pending = self.imp().scroll.follow.repin_on_map.take();
        if !pending && !self.imp().scroll.stick_bottom.get() {
            return;
        }
        // The first tick runs before that frame's layout.
        let first = Cell::new(true);
        self.add_tick_callback(move |view, _| {
            if first.replace(false) {
                return glib::ControlFlow::Continue;
            }
            if view.imp().scroll.stick_bottom.get() {
                view.scroll_to_bottom();
            }
            glib::ControlFlow::Break
        });
    }

    /// Called on a tab switch, window close or lost focus after the user saw the end. Moves the
    /// "New messages" line to the end, so what arrives while they're away shows under it.
    pub(super) fn mark_left_off(&self) {
        let imp = self.imp();
        if !left_at_end(
            imp.scroll.follow.viewed.get(),
            imp.scroll.stick_bottom.get(),
            self.receipts_held(),
            imp.is_thread.get(),
            imp.read.receipt_queued(),
        ) || !imp.opened.get()
        {
            return;
        }
        let public = self.receipt_is_public();
        let stamp = self.clear_unread_optimistic();
        self.send_command(TimelineCommand::MarkRead { public, stamp });
    }
}

fn is_scroll_key(key: gtk::gdk::Key) -> bool {
    use gtk::gdk::Key;
    matches!(
        key,
        Key::Up
            | Key::Down
            | Key::Page_Up
            | Key::Page_Down
            | Key::Home
            | Key::End
            | Key::KP_Up
            | Key::KP_Down
            | Key::KP_Page_Up
            | Key::KP_Page_Down
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(pinned: bool, at_bottom: bool) -> Move {
        Move {
            pinned,
            at_bottom,
            mapped: true,
            layout_moved: false,
            user_scrolled: false,
        }
    }

    #[test]
    fn end_always_pins() {
        assert!(pin_after_move(moved(false, true)));
        assert!(pin_after_move(Move {
            user_scrolled: true,
            ..moved(false, true)
        }));
    }

    #[test]
    fn layout_move_leaves_pin_set() {
        let m = Move {
            layout_moved: true,
            ..moved(true, false)
        };
        assert!(pin_after_move(m), "resize or growth");
        assert!(
            !pin_after_move(Move { pinned: false, ..m }),
            "unpinned: no pin"
        );
    }

    #[test]
    fn hidden_view_holds_pin() {
        let m = Move {
            mapped: false,
            ..moved(true, false)
        };
        assert!(pin_after_move(m));
    }

    #[test]
    fn only_user_scroll_releases_pin() {
        let m = Move {
            user_scrolled: true,
            layout_moved: true,
            ..moved(true, false)
        };
        assert!(!pin_after_move(m), "scroll up");
        assert!(!pin_after_move(Move { mapped: false, ..m }));
    }

    #[test]
    fn causeless_move_releases_pin() {
        assert!(!pin_after_move(moved(true, false)));
    }

    #[test]
    fn batch_follows_by_setting() {
        assert!(follows_batch(true, true, true), "on: a new message follows");
        assert!(!follows_batch(true, false, true), "off: it stays");
        assert!(follows_batch(true, false, false), "off: growth follows");
        assert!(!follows_batch(false, true, true), "scrolled up: it stays");
    }

    #[test]
    fn read_line_only_at_end() {
        assert!(left_at_end(true, true, false, false, false));
        assert!(!left_at_end(false, true, false, false, false), "not viewed");
        assert!(
            !left_at_end(true, false, false, false, false),
            "scrolled up"
        );
        assert!(
            !left_at_end(true, true, true, false, false),
            "marked unread"
        );
        assert!(!left_at_end(true, true, false, true, false), "a thread");
        assert!(
            !left_at_end(true, true, false, false, true),
            "queued messages"
        );
    }

    #[test]
    fn layout_moved_compares_last_move() {
        let follow = Follow::default();
        assert!(follow.layout_moved(1000.0, 400.0), "the first sizes");
        assert!(!follow.layout_moved(1000.0, 400.0));
        assert!(follow.layout_moved(1200.0, 400.0), "a row grew");
        assert!(follow.layout_moved(1200.0, 380.0), "the page got smaller");
        assert!(follow.layout_moved(1300.0, 360.0), "both moved");
        assert!(!follow.layout_moved(1300.0, 360.0), "both recorded");
        assert!(!follow.layout_moved(1300.2, 360.0), "under half a pixel");
    }
}
