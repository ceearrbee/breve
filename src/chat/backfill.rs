//! Pill over the timeline while a page of history loads. It doesn't shift the timeline,
//! appears only after a delay, and stays long enough to read.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::ChatView;

const TOP_MARGIN: i32 = 12;
const GAP: i32 = 6;

pub(super) const SHOW_AFTER_MS: u64 = 300;
pub(super) const HOLD_MS: u64 = 400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Show,
    Hide,
    /// Call `tick` again after this many milliseconds.
    Wait(u64),
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct PillClock {
    loading_since: Option<u64>,
    shown_at: Option<u64>,
}

impl PillClock {
    pub(super) fn loading(&mut self, now: u64) -> Step {
        let since = *self.loading_since.get_or_insert(now);
        if self.shown_at.is_some() {
            return Step::Show;
        }
        self.wait_or_show(since, now)
    }

    pub(super) fn idle(&mut self, now: u64) -> Step {
        self.loading_since = None;
        self.tick(now)
    }

    pub(super) fn tick(&mut self, now: u64) -> Step {
        match (self.loading_since, self.shown_at) {
            (Some(_), Some(_)) => Step::Show,
            (Some(since), None) => self.wait_or_show(since, now),
            (None, Some(shown)) => {
                let held = now.saturating_sub(shown);
                if held >= HOLD_MS {
                    self.shown_at = None;
                    Step::Hide
                } else {
                    Step::Wait(HOLD_MS - held)
                }
            }
            (None, None) => Step::Hide,
        }
    }

    #[cfg(test)]
    pub(super) fn shown(&self) -> bool {
        self.shown_at.is_some()
    }

    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    fn wait_or_show(&mut self, since: u64, now: u64) -> Step {
        let waited = now.saturating_sub(since);
        if waited >= SHOW_AFTER_MS {
            self.shown_at = Some(now);
            Step::Show
        } else {
            Step::Wait(SHOW_AFTER_MS - waited)
        }
    }
}

#[derive(Default)]
pub(crate) struct BackfillState {
    clock: std::cell::Cell<PillClock>,
    timer: std::cell::RefCell<Option<glib::SourceId>>,
    // The load on screen fetches newer messages.
    forward: std::cell::Cell<bool>,
}

impl BackfillState {
    fn advance(&self, step: impl FnOnce(&mut PillClock) -> Step) -> Step {
        let mut clock = self.clock.get();
        let next = step(&mut clock);
        self.clock.set(clock);
        next
    }

    fn stop_timer(&self) {
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
    }

    fn reset(&self) {
        self.stop_timer();
        self.advance(|clock| {
            clock.reset();
            Step::Hide
        });
    }
}

/// Older-history loads name the day reached. `oldest_ms` is 0 when no message is loaded.
pub(super) fn words(forward: bool, oldest_ms: u64, now: Option<&glib::DateTime>) -> String {
    if forward {
        return gettextrs::gettext("Getting newer messages");
    }
    match (now, crate::support::time::datetime_from_ms(oldest_ms)) {
        (Some(now), Some(oldest)) => gettextrs::gettext("Getting earlier messages · back to {day}")
            .replace("{day}", &crate::support::time::reach_day(now, &oldest)),
        _ => gettextrs::gettext("Getting earlier messages"),
    }
}

impl ChatView {
    pub(crate) fn note_backfill(&self, loading: bool, forward: bool) {
        let backfill = &self.imp().backfill;
        if loading {
            backfill.forward.set(forward);
        }
        let now = now_ms();
        let step = backfill.advance(|clock| {
            if loading {
                clock.loading(now)
            } else {
                clock.idle(now)
            }
        });
        self.take_backfill_step(step);
    }

    pub(crate) fn reset_backfill(&self) {
        let imp = self.imp();
        imp.backfill.reset();
        imp.backfill_revealer.set_reveal_child(false);
    }

    fn take_backfill_step(&self, step: Step) {
        let imp = self.imp();
        imp.backfill.stop_timer();
        match step {
            Step::Show => self.show_backfill_pill(),
            Step::Hide => imp.backfill_revealer.set_reveal_child(false),
            Step::Wait(ms) => {
                let weak = self.downgrade();
                let timer =
                    glib::timeout_add_local_once(std::time::Duration::from_millis(ms), move || {
                        let Some(view) = weak.upgrade() else { return };
                        // A source that has already fired must not be removed.
                        view.imp().backfill.timer.take();
                        let step = view.imp().backfill.advance(|clock| clock.tick(now_ms()));
                        view.take_backfill_step(step);
                    });
                imp.backfill.timer.replace(Some(timer));
            }
        }
    }

    fn show_backfill_pill(&self) {
        let imp = self.imp();
        let oldest = imp
            .log
            .get()
            .map_or(0, crate::models::TimelineLog::oldest_timestamp_ms);
        let now = glib::DateTime::now_local().ok();
        let label = words(imp.backfill.forward.get(), oldest, now.as_ref());
        imp.backfill_label.set_label(&label);
        self.place_backfill_pill();
        let pill = &imp.backfill_revealer;
        pill.set_transition_duration(if crate::appearance::motion_allowed() {
            200
        } else {
            0
        });
        pill.set_reveal_child(true);
    }
}

impl ChatView {
    pub(super) fn follow_top_pills(&self) {
        let imp = self.imp();
        for other in [&*imp.new_activity_revealer, &*imp.unread_jump_revealer] {
            other.connect_reveal_child_notify(
                weak!(self as view, move |_| view.place_backfill_pill())
            );
        }
    }

    fn place_backfill_pill(&self) {
        let imp = self.imp();
        let over = [&*imp.new_activity_revealer, &*imp.unread_jump_revealer]
            .into_iter()
            .filter(|other| other.reveals_child())
            .filter_map(gtk::Revealer::child)
            .map(|child| child.measure(gtk::Orientation::Vertical, -1).1)
            .max();
        imp.backfill_revealer.set_margin_top(match over {
            Some(height) => TOP_MARGIN + height + GAP,
            None => TOP_MARGIN,
        });
    }
}

fn now_ms() -> u64 {
    u64::try_from(glib::monotonic_time() / 1000).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backfill_state_steps_through_clock() {
        let state = BackfillState::default();
        assert_eq!(
            state.advance(|clock| clock.loading(0)),
            Step::Wait(SHOW_AFTER_MS)
        );
        assert_eq!(state.advance(|clock| clock.tick(SHOW_AFTER_MS)), Step::Show);
        assert!(state.clock.get().shown());
        assert_eq!(
            state.advance(|clock| clock.idle(SHOW_AFTER_MS)),
            Step::Wait(HOLD_MS)
        );
        state.reset();
        assert_eq!(state.clock.get(), PillClock::default());
        assert!(state.timer.borrow().is_none());
    }

    #[test]
    fn fast_load_shows_no_pill() {
        let mut clock = PillClock::default();
        assert_eq!(clock.loading(1_000), Step::Wait(SHOW_AFTER_MS));
        assert_eq!(clock.idle(1_200), Step::Hide);
        assert_eq!(clock.tick(1_300), Step::Hide);
        assert!(!clock.shown());
    }

    #[test]
    fn slow_load_shows_pill() {
        let mut clock = PillClock::default();
        clock.loading(1_000);
        assert_eq!(clock.tick(1_100), Step::Wait(200));
        assert_eq!(clock.tick(1_300), Step::Show);
        assert!(clock.shown());
    }

    #[test]
    fn shown_pill_waits_out_hold() {
        let mut clock = PillClock::default();
        clock.loading(1_000);
        clock.tick(1_300);
        assert_eq!(clock.idle(1_350), Step::Wait(HOLD_MS - 50));
        assert_eq!(clock.tick(1_600), Step::Wait(100));
        assert_eq!(clock.tick(1_700), Step::Hide);
        assert!(!clock.shown());
        assert_eq!(clock.idle(5_000), Step::Hide);
        assert_eq!(clock.tick(9_000), Step::Hide);
    }

    #[test]
    fn reload_inside_hold_extends_pill() {
        let mut clock = PillClock::default();
        clock.loading(1_000);
        clock.tick(1_300);
        clock.idle(1_350);
        // If the next page starts before the hold ends, the pill stays.
        assert_eq!(clock.loading(1_400), Step::Show);
        assert_eq!(clock.tick(2_000), Step::Show);
        assert_eq!(clock.idle(2_100), Step::Hide);
    }

    #[test]
    fn second_loading_does_not_restart_delay() {
        let mut clock = PillClock::default();
        clock.loading(1_000);
        assert_eq!(clock.loading(1_200), Step::Wait(100));
        assert_eq!(clock.tick(1_300), Step::Show);
    }

    #[test]
    fn reset_forgets_pill() {
        let mut clock = PillClock::default();
        clock.loading(1_000);
        clock.tick(1_300);
        clock.reset();
        assert!(!clock.shown());
        assert_eq!(clock.tick(2_000), Step::Hide);
    }

    #[test]
    fn backwards_clock_waits_bounded() {
        let mut clock = PillClock::default();
        clock.loading(5_000);
        assert_eq!(clock.tick(4_000), Step::Wait(SHOW_AFTER_MS));
    }

    fn dt(y: i32, mo: i32, d: i32) -> glib::DateTime {
        glib::DateTime::from_local(y, mo, d, 12, 0, 0.0).expect("valid datetime")
    }

    fn ms(at: &glib::DateTime) -> u64 {
        u64::try_from(at.to_unix()).unwrap_or(0) * 1000
    }

    #[test]
    fn text_names_day_timeline_reached() {
        let now = dt(2026, 7, 1);
        assert_eq!(
            words(false, ms(&dt(2026, 5, 3)), Some(&now)),
            "Getting earlier messages · back to May 3"
        );
        assert_eq!(
            words(false, ms(&dt(2025, 12, 30)), Some(&now)),
            "Getting earlier messages · back to Dec 30, 2025"
        );
        assert_eq!(words(false, 0, Some(&now)), "Getting earlier messages");
        assert_eq!(
            words(false, ms(&dt(2026, 5, 3)), None),
            "Getting earlier messages"
        );
        assert_eq!(
            words(true, ms(&dt(2026, 5, 3)), Some(&now)),
            "Getting newer messages"
        );
    }
}
