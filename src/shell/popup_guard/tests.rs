//! Tests the guard on real GTK widgets. Popovers map on X11, as a Wayland compositor closes the
//! popover of an unfocused test window.

use adw::prelude::*;

use super::{apply, lost_focus, open_popovers, pressed, wanted_from};
use crate::domain::popup_guard::Trigger;

// `autohide` is true for menus.
fn window_with_popover(autohide: bool) -> (gtk::Window, gtk::Popover) {
    let button = gtk::Button::with_label("menu");
    let popover = gtk::Popover::builder()
        .autohide(autohide)
        .child(&gtk::Label::new(Some("item")))
        .build();
    popover.set_parent(&button);
    let window = gtk::Window::builder()
        .default_width(320)
        .default_height(240)
        .child(&button)
        .build();
    window.present();
    assert!(crate::test_support::pump_until(|| button.is_mapped()));
    popover.popup();
    assert!(crate::test_support::pump_until(|| popover.is_visible()));
    (window, popover)
}

fn gesture() -> gtk::Gesture {
    gtk::GestureClick::new().upcast()
}

#[test]
fn wsl_or_switch_enables_guard() {
    assert!(wanted_from(None, true, true));
    assert!(!wanted_from(None, true, false), "X11 needs no guard");
    assert!(!wanted_from(None, false, true));
    assert!(wanted_from(Some("1"), false, true));
    assert!(!wanted_from(Some("1"), false, false));
    assert!(!wanted_from(Some("0"), true, true));
    assert!(
        wanted_from(Some("yes"), true, true),
        "falls back to detection"
    );
}

#[test]
fn walk_finds_visible_popover_only() {
    crate::test_support::on_x11_for_popups();
    skip_without_gtk!();
    let (window, popover) = window_with_popover(true);
    assert_eq!(
        open_popovers(window.upcast_ref()),
        std::slice::from_ref(&popover)
    );
    popover.popdown();
    assert!(crate::test_support::pump_until(|| !popover.is_visible()));
    assert!(open_popovers(window.upcast_ref()).is_empty());
    window.destroy();
}

#[test]
fn press_on_window_closes_menu() {
    crate::test_support::on_x11_for_popups();
    skip_without_gtk!();
    let (window, popover) = window_with_popover(true);
    assert!(pressed(&window, &gesture(), true), "press closed menu");
    assert!(!popover.is_visible());
    assert!(!pressed(&window, &gesture(), true), "nothing left to close");
    window.destroy();
}

#[test]
fn press_in_popup_is_ignored() {
    crate::test_support::on_x11_for_popups();
    skip_without_gtk!();
    let (window, popover) = window_with_popover(true);
    assert!(!pressed(&window, &gesture(), false));
    assert!(popover.is_visible());
    window.destroy();
}

// The completion list and the onboarding cards have no grab, and follow their own rules.
#[test]
fn ungrabbed_popover_skips_press() {
    crate::test_support::on_x11_for_popups();
    skip_without_gtk!();
    let (window, popover) = window_with_popover(false);
    assert!(!pressed(&window, &gesture(), true));
    assert!(popover.is_visible());
    window.destroy();
}

#[test]
fn maximize_closes_menu_resize_does_not() {
    crate::test_support::on_x11_for_popups();
    skip_without_gtk!();
    let (window, popover) = window_with_popover(true);
    super::guard(&window);
    window.set_default_size(400, 300);
    assert!(popover.get_visible(), "size change keeps menu");
    window.notify("maximized");
    assert!(!popover.get_visible());
    window.destroy();
}

// In the Classic layout, a press in one window, or activating it, closes a menu in another window.
#[test]
fn other_window_press_closes_menu() {
    crate::test_support::on_x11_for_popups();
    skip_without_gtk!();
    let (first, popover) = window_with_popover(true);
    let second = gtk::Window::builder()
        .default_width(200)
        .default_height(200)
        .build();
    second.present();
    assert!(crate::test_support::pump_until(|| second.is_mapped()));
    assert!(pressed(&second, &gesture(), true));
    assert!(!popover.get_visible());

    popover.popup();
    assert!(crate::test_support::pump_until(|| popover.is_visible()));
    assert!(apply(&second, Trigger::OtherWindowActive, true));
    assert!(!popover.get_visible());
    popover.popup();
    assert!(crate::test_support::pump_until(|| popover.is_visible()));
    assert!(
        !apply(&first, Trigger::OtherWindowActive, true),
        "own window stays open"
    );
    second.destroy();
    first.destroy();
}

// An onboarding card that holds the keyboard has a grab, but it follows its own rules.
#[test]
fn own_rules_popover_survives_press() {
    crate::test_support::on_x11_for_popups();
    skip_without_gtk!();
    let (window, popover) = window_with_popover(true);
    popover.add_css_class(crate::domain::popup_guard::OWN_RULES);
    assert!(!pressed(&window, &gesture(), true));
    assert!(popover.is_visible());
    window.destroy();
}

#[test]
fn lost_focus_closes_menu_user_left() {
    crate::test_support::on_x11_for_popups();
    skip_without_gtk!();
    let (window, popover) = window_with_popover(true);
    let asked = std::rc::Rc::new(std::cell::Cell::new(false));
    let seen = asked.clone();
    lost_focus(&window, move || {
        seen.set(true);
        true
    });
    assert!(crate::test_support::pump_until(|| asked.get()));
    crate::test_support::pump();
    assert!(!popover.is_visible(), "closes after wait");
    window.destroy();
}

#[test]
fn focus_return_leaves_menu_open() {
    crate::test_support::on_x11_for_popups();
    skip_without_gtk!();
    let (window, popover) = window_with_popover(true);
    let asked = std::rc::Rc::new(std::cell::Cell::new(false));
    let seen = asked.clone();
    lost_focus(&window, move || {
        seen.set(true);
        false
    });
    assert!(crate::test_support::pump_until(|| asked.get()));
    assert!(popover.is_visible(), "focus returned");

    popover.set_state_flags(gtk::StateFlags::FOCUS_WITHIN, false);
    let asked = std::rc::Rc::new(std::cell::Cell::new(false));
    let seen = asked.clone();
    lost_focus(&window, move || {
        seen.set(true);
        true
    });
    assert!(crate::test_support::pump_until(|| asked.get()));
    crate::test_support::pump();
    assert!(popover.is_visible(), "user in menu");
    window.destroy();
}

#[test]
fn closed_popover_unrealizes_and_reopens() {
    crate::test_support::on_x11_for_popups();
    skip_without_gtk!();
    super::closed_hook::install();
    let (window, popover) = window_with_popover(true);
    popover.popdown();
    assert!(crate::test_support::pump_until(|| !popover.is_realized()));
    popover.popup();
    assert!(crate::test_support::pump_until(|| popover.is_visible()));
    assert!(popover.is_realized());
    assert!(popover.child().is_some_and(|child| child.is_mapped()));
    window.destroy();
}

#[test]
fn reopened_popover_is_realized() {
    crate::test_support::on_x11_for_popups();
    skip_without_gtk!();
    super::closed_hook::install();
    let (window, popover) = window_with_popover(true);
    popover.popdown();
    popover.popup();
    crate::test_support::pump();
    assert!(popover.get_visible());
    assert!(popover.is_realized(), "stays realized");
    window.destroy();
}

#[test]
fn destroyed_popover_is_not_found() {
    crate::test_support::on_x11_for_popups();
    skip_without_gtk!();
    let (window, popover) = window_with_popover(true);
    let weak = popover.downgrade();
    popover.unparent();
    drop(popover);
    crate::test_support::pump();
    assert!(weak.upgrade().is_none());
    assert!(open_popovers(window.upcast_ref()).is_empty());
    window.destroy();
}
