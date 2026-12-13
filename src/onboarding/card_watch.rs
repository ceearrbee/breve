//! Card behavior when its window or target changes. A card closes while its window is inactive and
//! returns with it, and each layout pass re-points its arrow at the target.
// The card has no grab, so it would stay over other windows after its window loses focus. A
// scroll or a divider drag moves the target without a window resize.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;

#[cfg(test)]
pub(super) use crate::support::away_wait::AWAY_WAIT;

/// Set while an inactive window hides a card, until the window is active again.
pub(super) type Away = Rc<Cell<bool>>;

/// A card with no window counts as active.
pub(super) fn window_is_active(popover: &gtk::Popover) -> bool {
    popover
        .root()
        .and_downcast::<gtk::Window>()
        .is_none_or(|window| window.is_active())
}

/// Closes `popover` while `window` is inactive and shows it again when active. Returns the handler.
pub(super) fn follow_activity(
    popover: &gtk::Popover,
    window: &gtk::Window,
    away: &Away,
) -> glib::SignalHandlerId {
    // A card that shows while its window is inactive waits the same way.
    popover.connect_map(glib::clone!(
        #[strong]
        away,
        #[weak]
        window,
        move |popover| {
            if !window.is_active() {
                close_if_still_inactive(popover, &away, still_inactive(&window));
            }
        }
    ));
    window.connect_is_active_notify(glib::clone!(
        #[weak]
        popover,
        #[strong]
        away,
        move |window| focus_changed(&popover, window.is_active(), &away, still_inactive(window))
    ))
}

// Check that reports whether `window` still has no focus. A window that is gone reports false.
fn still_inactive(window: &gtk::Window) -> impl Fn() -> bool + 'static {
    let window = window.downgrade();
    move || window.upgrade().is_some_and(|window| !window.is_active())
}

/// After the wait, `still_inactive` reports whether focus is still away.
pub(super) fn focus_changed(
    popover: &gtk::Popover,
    active: bool,
    away: &Away,
    still_inactive: impl Fn() -> bool + 'static,
) {
    if active {
        return_card(popover, away);
    } else {
        close_if_still_inactive(popover, away, still_inactive);
    }
}

fn close_if_still_inactive(
    popover: &gtk::Popover,
    away: &Away,
    still_inactive: impl Fn() -> bool + 'static,
) {
    let away = away.clone();
    crate::support::away_wait::after_wait(
        popover,
        || true,
        move |popover| {
            let shown = popover.is_visible() && popover.parent().is_some();
            if takes_the_card_away(!still_inactive(), popover.is_autohide(), shown) {
                away.set(true);
                popover.popdown();
            }
        },
    );
}

// Whether an inactive window hides a shown card. A card with a grab holds the keyboard after F6.
// Under `WSLg` that grab makes the window inactive. A card the user is working in stays and its
// `closed` signal ends it.
fn takes_the_card_away(window_active: bool, holds_keyboard: bool, shown: bool) -> bool {
    !window_active && !holds_keyboard && shown
}

/// Shows a card hidden by an inactive window. A card not waiting or already released stays as is.
pub(super) fn return_card(popover: &gtk::Popover, away: &Away) {
    if away.replace(false) && popover.parent().is_some() {
        popover.set_autohide(false);
        popover.popup();
    }
}

type Watch = Rc<RefCell<Option<(gtk::gdk::FrameClock, glib::SignalHandlerId)>>>;

/// Points `popover` at `target` again after each layout pass of `window`, while the card is on
/// screen. The frame clock lays out only after something moved (scroll, divider drag, resize), and
/// a card at rest causes no wake-ups. The handler stays on the clock from map to unmap.
pub(super) fn follow_target(popover: &gtk::Popover, target: &gtk::Widget, window: &gtk::Widget) {
    let watch = Watch::default();
    let (target, window) = (target.downgrade(), window.downgrade());
    let start = {
        let watch = watch.clone();
        move |card: &gtk::Popover| {
            stop_watching(&watch);
            if let (Some(target), Some(window)) = (target.upgrade(), window.upgrade()) {
                watch.replace(watch_layout(card, &target, &window));
            }
        }
    };
    if popover.is_mapped() {
        start(popover);
    }
    popover.connect_map(start);
    popover.connect_unmap(move |_| stop_watching(&watch));
}

fn watch_layout(
    card: &gtk::Popover,
    target: &gtk::Widget,
    window: &gtk::Widget,
) -> Option<(gtk::gdk::FrameClock, glib::SignalHandlerId)> {
    aim(card, target, window);
    let clock = window.frame_clock()?;
    let (card, target, window) = (card.downgrade(), target.downgrade(), window.downgrade());
    let handler = clock.connect_layout(move |_| {
        if let (Some(card), Some(target), Some(window)) =
            (card.upgrade(), target.upgrade(), window.upgrade())
        {
            if card.parent().is_some() {
                aim(&card, &target, &window);
            }
        }
    });
    Some((clock, handler))
}

fn stop_watching(watch: &Watch) {
    if let Some((clock, handler)) = watch.take() {
        clock.disconnect(handler);
    }
}

fn aim(popover: &gtk::Popover, target: &gtk::Widget, window: &gtk::Widget) {
    let Some(place) = super::card::place(target, window) else {
        return;
    };
    let (aimed, now) = popover.pointing_to();
    if !aimed || !same_place(&now, &place) {
        popover.set_pointing_to(Some(&place));
    }
}

fn same_place(a: &gtk::gdk::Rectangle, b: &gtk::gdk::Rectangle) -> bool {
    (a.x(), a.y(), a.width(), a.height()) == (b.x(), b.y(), b.width(), b.height())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inactive_window_hides_ungrabbed_card() {
        assert!(takes_the_card_away(false, false, true));
        assert!(!takes_the_card_away(true, false, true), "active");
        assert!(!takes_the_card_away(false, true, true), "the keyboard");
        assert!(!takes_the_card_away(false, false, false), "not shown");
    }

    fn shown_card() -> (gtk::Window, gtk::Popover) {
        let button = gtk::Button::new();
        let window = gtk::Window::builder().child(&button).build();
        window.present();
        let popover = gtk::Popover::new();
        popover.set_child(Some(&gtk::Label::new(Some("card"))));
        popover.set_autohide(false);
        popover.set_parent(&button);
        popover.popup();
        assert!(crate::test_support::pump_until(|| popover.is_visible()));
        (window, popover)
    }

    fn end(window: &gtk::Window, popover: &gtk::Popover) {
        popover.popdown();
        popover.unparent();
        window.destroy();
    }

    // Focus is simulated: a window gets no focus without a window manager.
    #[test]
    fn card_leaves_returns_with_window() {
        crate::test_support::on_x11_for_popups();
        skip_without_gtk!();
        let (window, popover) = shown_card();
        let away = Away::default();

        focus_changed(&popover, false, &away, || true);
        assert!(
            crate::test_support::pump_until(|| !popover.is_visible()),
            "card closes after wait"
        );
        assert!(away.get(), "card waits");

        focus_changed(&popover, true, &away, || false);
        assert!(!away.get());
        assert!(popover.is_visible(), "card returns");
        end(&window, &popover);
    }

    #[test]
    fn returning_window_leaves_card_open() {
        crate::test_support::on_x11_for_popups();
        skip_without_gtk!();
        let (window, popover) = shown_card();
        let away = Away::default();
        let asked = Rc::new(Cell::new(false));
        let seen = asked.clone();

        focus_changed(&popover, false, &away, move || {
            seen.set(true);
            false
        });
        assert!(crate::test_support::pump_until(|| asked.get()));
        assert!(popover.is_visible(), "the card stays");
        assert!(!away.get());
        end(&window, &popover);
    }

    #[test]
    fn keyboard_card_survives_inactive_window() {
        crate::test_support::on_x11_for_popups();
        skip_without_gtk!();
        let (window, popover) = shown_card();
        popover.popdown();
        popover.set_autohide(true);
        popover.popup();
        assert!(crate::test_support::pump_until(|| popover.is_visible()));
        let away = Away::default();
        let asked = Rc::new(Cell::new(false));
        let seen = asked.clone();

        focus_changed(&popover, false, &away, move || {
            seen.set(true);
            true
        });
        assert!(crate::test_support::pump_until(|| asked.get()));
        assert!(popover.is_visible(), "card keeps keyboard");
        assert!(!away.get());
        end(&window, &popover);
    }

    #[test]
    fn rectangles_match_all_values() {
        skip_without_gtk!();
        let a = gtk::gdk::Rectangle::new(1, 2, 30, 40);
        assert!(same_place(&a, &gtk::gdk::Rectangle::new(1, 2, 30, 40)));
        for other in [
            gtk::gdk::Rectangle::new(0, 2, 30, 40),
            gtk::gdk::Rectangle::new(1, 0, 30, 40),
            gtk::gdk::Rectangle::new(1, 2, 0, 40),
            gtk::gdk::Rectangle::new(1, 2, 30, 0),
        ] {
            assert!(!same_place(&a, &other));
        }
    }
}
