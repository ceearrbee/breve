//! Card shown beside a widget, with a ring on it, for coach marks and one-time tips.
//! The card hangs off the target's window: a popover inherits its parent's button styles.

use std::cell::RefCell;

use adw::prelude::*;

use super::card_watch::{self, Away};

/// Ring class for a card's target. Defined in `style/onboarding.css`, heavier in `style-hc.css`.
pub(crate) const RING_CLASS: &str = "onboarding-spot";

pub(crate) struct CardAction {
    pub(crate) label: String,
    /// Application action the button runs. With `None`, the caller connects the button.
    pub(crate) action_name: Option<&'static str>,
}

pub(crate) struct CardSpec {
    pub(crate) title: String,
    pub(crate) body: String,
    /// Position in the sequence, such as "2 of 4". A standalone tip has none.
    pub(crate) progress: Option<String>,
    /// Label of the quiet button at the start, such as "Skip". A card without one isn't part of a
    /// sequence and has nothing to stop.
    pub(crate) dismiss: Option<String>,
    pub(crate) back: bool,
    /// Label of the button that ends the card, such as "Next", "Done" or "Close".
    pub(crate) forward: String,
    pub(crate) action: Option<CardAction>,
}

/// Built card. The caller connects the buttons, as only it knows what comes next.
pub(crate) struct Card {
    pub(crate) popover: gtk::Popover,
    pub(crate) action: Option<gtk::Button>,
    pub(crate) back: Option<gtk::Button>,
    pub(crate) dismiss: Option<gtk::Button>,
    pub(crate) forward: gtk::Button,
    /// Escape presses the quiet exit if present, else `forward`.
    pub(crate) escape: gtk::Button,
    /// Announced to screen readers when the card first shows.
    pub(crate) announcement: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CardKey {
    Leave,
    Enter,
}

fn card_key(keyval: gtk::gdk::Key, state: gtk::gdk::ModifierType) -> Option<CardKey> {
    let held = state
        & (gtk::gdk::ModifierType::CONTROL_MASK
            | gtk::gdk::ModifierType::ALT_MASK
            | gtk::gdk::ModifierType::SHIFT_MASK
            | gtk::gdk::ModifierType::SUPER_MASK);
    match keyval {
        _ if !held.is_empty() => None,
        gtk::gdk::Key::Escape => Some(CardKey::Leave),
        gtk::gdk::Key::F6 => Some(CardKey::Enter),
        _ => None,
    }
}

const BODY_WIDTH_CHARS: i32 = 34;

pub(crate) fn build(spec: &CardSpec) -> Card {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);

    if let Some(progress) = spec.progress.as_deref() {
        let label = gtk::Label::new(Some(progress));
        label.set_xalign(0.0);
        label.add_css_class("caption");
        label.add_css_class("dimmed");
        content.append(&label);
    }
    let title = crate::support::widgets::heading_label(&spec.title, 2);
    title.add_css_class("title-4");
    title.set_xalign(0.0);
    content.append(&title);
    let body = gtk::Label::new(Some(&spec.body));
    body.set_wrap(true);
    body.set_max_width_chars(BODY_WIDTH_CHARS);
    body.set_xalign(0.0);
    content.append(&body);

    let (row, buttons) = button_row(spec);
    content.append(&row);

    let popover = gtk::Popover::new();
    popover.set_child(Some(&content));
    // A click on a button must not dismiss the card before the click is handled. Without a grab
    // the keys go to the window, and [`attach`] adds Escape and F6 handling there.
    popover.set_autohide(false);
    popover.add_css_class(crate::domain::popup_guard::OWN_RULES);
    popover.set_has_arrow(true);
    let escape = buttons
        .dismiss
        .clone()
        .unwrap_or_else(|| buttons.forward.clone());
    // After F6, Escape inside the card closes it too.
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        escape,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, keyval, _, state| {
            if card_key(keyval, state) == Some(CardKey::Leave) {
                escape.emit_clicked();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        }
    ));
    popover.add_controller(keys);
    let announcement = format!(
        "{}. {} {}",
        spec.title,
        spec.body,
        gettextrs::gettext("Press F6 to move focus into the card.")
    );
    Card {
        popover,
        action: buttons.action,
        back: buttons.back,
        dismiss: buttons.dismiss,
        forward: buttons.forward,
        escape,
        announcement,
    }
}

struct Buttons {
    action: Option<gtk::Button>,
    back: Option<gtk::Button>,
    dismiss: Option<gtk::Button>,
    forward: gtk::Button,
}

fn button_row(spec: &CardSpec) -> (gtk::Box, Buttons) {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let dismiss = spec.dismiss.as_deref().map(|label| {
        let button = gtk::Button::with_label(label);
        button.add_css_class("flat");
        row.append(&button);
        button
    });
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    row.append(&spacer);
    let action = spec.action.as_ref().map(|action| {
        let button = gtk::Button::with_label(&action.label);
        if let Some(name) = action.action_name {
            button.set_action_name(Some(name));
        }
        row.append(&button);
        button
    });
    let back = spec.back.then(|| {
        let button = gtk::Button::with_label(&gettextrs::gettext("Back"));
        button.add_css_class("flat");
        row.append(&button);
        button
    });
    let forward = gtk::Button::with_label(&spec.forward);
    forward.add_css_class("suggested-action");
    row.append(&forward);
    (
        row,
        Buttons {
            action,
            back,
            dismiss,
            forward,
        },
    )
}

// A card attached to a window, with its target and the handlers that follow window resizes.
struct Pointing {
    card: glib::WeakRef<gtk::Popover>,
    target: glib::WeakRef<gtk::Widget>,
    window: glib::WeakRef<gtk::Widget>,
    handlers: Vec<glib::SignalHandlerId>,
    keys: gtk::EventControllerKey,
    forward: glib::WeakRef<gtk::Button>,
}

thread_local! {
    // Target of each card on a window. [`release`] removes the ring from the right widget.
    static TARGETS: RefCell<Vec<Pointing>> = const { RefCell::new(Vec::new()) };
}

/// Points `card` at `target`, which gets a ring while the card shows. The card is parented to the
/// target's window and follows resizes. If the target has no window yet, it becomes the parent.
/// The caller shows the card.
pub(crate) fn attach(card: &Card, target: &impl IsA<gtk::Widget>, position: gtk::PositionType) {
    let target = target.as_ref();
    ring_while_shown(&card.popover, target);
    card.popover.set_position(position);
    let Some(window) = target.root().and_upcast::<gtk::Widget>() else {
        card.popover.set_parent(target);
        return;
    };
    card.popover.set_parent(&window);
    let mut handlers = follow(&card.popover, target, &window);
    let away = Away::default();
    if let Some(top) = window.downcast_ref::<gtk::Window>() {
        handlers.push(card_watch::follow_activity(&card.popover, top, &away));
    }
    card_watch::follow_target(&card.popover, target, &window);
    let keys = window_keys(card, &window, &away);
    TARGETS.with(|targets| {
        let mut targets = targets.borrow_mut();
        targets.retain(|pointing| pointing.card.upgrade().is_some());
        targets.push(Pointing {
            card: card.popover.downgrade(),
            target: target.downgrade(),
            window: window.downgrade(),
            handlers,
            keys,
            forward: card.forward.downgrade(),
        });
    });
}

fn ring_while_shown(popover: &gtk::Popover, target: &gtk::Widget) {
    popover.connect_map(weak!(target, move |_| target.add_css_class(RING_CLASS)));
    popover.connect_unmap(weak!(target, move |_| target.remove_css_class(RING_CLASS)));
}

// Escape also ends a walk while the card is hidden. F6 needs a visible card.
fn window_key(key: Option<CardKey>, card_shown: bool) -> Option<CardKey> {
    match key {
        Some(CardKey::Enter) if !card_shown => None,
        key => key,
    }
}

fn attached(popover: &gtk::Popover) -> bool {
    TARGETS.with(|targets| {
        targets
            .borrow()
            .iter()
            .any(|pointing| pointing.card.upgrade().as_ref() == Some(popover))
    })
}

/// Moves the keyboard into the card on `window` for F6 (`win.next-region`). False without a card.
pub(crate) fn enter_on(window: &gtk::Widget) -> bool {
    let found = TARGETS.with(|targets| {
        targets.borrow().iter().find_map(|pointing| {
            let card = pointing.card.upgrade()?;
            let shown = pointing.window.upgrade().as_ref() == Some(window)
                && card.is_visible()
                && !card.is_autohide();
            shown.then(|| (card, pointing.forward.upgrade()))
        })
    });
    let Some((card, Some(forward))) = found else {
        return false;
    };
    enter(&card, &forward);
    true
}

// Gives `card` a grab so the keys go to it, and focuses `forward`. Autohide can change only on a
// hidden popover, so the card pops down first and the `closed` handler ignores that close.
fn enter(card: &gtk::Popover, forward: &gtk::Button) {
    card.popdown();
    card.set_autohide(true);
    card.popup();
    forward.grab_focus();
}

// Keyboard access to the card on `window`: announces the card the first time it shows, Escape
// presses its quiet exit, and F6 moves focus into it. A window with `win.next-region` handles F6
// first and calls [`enter_on`]. The bubble phase lets a dialog or field handle Escape first.
fn window_keys(card: &Card, window: &gtk::Widget, away: &Away) -> gtk::EventControllerKey {
    let announcement = card.announcement.clone();
    let announced = std::cell::Cell::new(false);
    card.popover.connect_map(weak!(window, move |_| {
        if !announced.replace(true) {
            crate::support::announce::announce(
                &window,
                &announcement,
                gtk::AccessibleAnnouncementPriority::Medium,
            );
        }
    }));
    // An outside click closes a card that has the keyboard, and the walk or tip removes it later.
    // A window that loses focus closes it too, and the card then waits for the window.
    card.popover.connect_closed(glib::clone!(
        #[strong]
        away,
        move |popover| {
            if !popover.is_autohide() {
                return;
            }
            let (popover, away) = (popover.downgrade(), away.clone());
            glib::idle_add_local_once(move || {
                let Some(popover) = popover.upgrade().filter(attached) else {
                    return;
                };
                popover.set_autohide(false);
                if card_watch::window_is_active(&popover) {
                    popover.popup();
                } else {
                    away.set(true);
                }
            });
        }
    ));
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(glib::clone!(
        #[weak(rename_to = popover)]
        card.popover,
        #[weak(rename_to = escape)]
        card.escape,
        #[weak(rename_to = forward)]
        card.forward,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, keyval, _, state| match window_key(card_key(keyval, state), popover.is_visible()) {
            Some(CardKey::Leave) => {
                escape.emit_clicked();
                glib::Propagation::Stop
            }
            Some(CardKey::Enter) => {
                enter(&popover, &forward);
                glib::Propagation::Stop
            }
            None => glib::Propagation::Proceed,
        }
    ));
    window.add_controller(keys.clone());
    keys
}

pub(super) fn place(target: &gtk::Widget, window: &gtk::Widget) -> Option<gtk::gdk::Rectangle> {
    target.compute_bounds(window).map(|bounds| {
        #[expect(clippy::cast_possible_truncation)]
        gtk::gdk::Rectangle::new(
            bounds.x().round() as i32,
            bounds.y().round() as i32,
            bounds.width().round() as i32,
            bounds.height().round() as i32,
        )
    })
}

// Points `popover` at `target` now and after each resize of `window`. The position is read in the
// next idle callback, after layout. A tick callback would keep the frame clock running.
fn follow(
    popover: &gtk::Popover,
    target: &gtk::Widget,
    window: &gtk::Widget,
) -> Vec<glib::SignalHandlerId> {
    popover.set_pointing_to(place(target, window).as_ref());
    [
        "default-width",
        "default-height",
        "maximized",
        "fullscreened",
    ]
    .into_iter()
    .map(|property| {
        let (popover, target) = (popover.downgrade(), target.downgrade());
        window.connect_notify_local(Some(property), move |window, _| {
            let (popover, target, window) = (popover.clone(), target.clone(), window.downgrade());
            glib::idle_add_local_once(move || {
                if let (Some(popover), Some(target), Some(window)) =
                    (popover.upgrade(), target.upgrade(), window.upgrade())
                {
                    popover.set_pointing_to(place(&target, &window).as_ref());
                }
            });
        })
    })
    .collect()
}

/// Removes the card and its ring from the target. Accepts a card with no target.
pub(crate) fn release(popover: &gtk::Popover) {
    let pointing = TARGETS.with(|targets| {
        let mut targets = targets.borrow_mut();
        let index = targets
            .iter()
            .position(|pointing| pointing.card.upgrade().as_ref() == Some(popover))?;
        Some(targets.swap_remove(index))
    });
    let mut target = None;
    if let Some(pointing) = pointing {
        if let Some(window) = pointing.window.upgrade() {
            for handler in pointing.handlers {
                window.disconnect(handler);
            }
            window.remove_controller(&pointing.keys);
        }
        target = pointing.target.upgrade();
    }
    if let Some(target) = target.or_else(|| popover.parent()) {
        target.remove_css_class(RING_CLASS);
    }
    popover.popdown();
    popover.unparent();
}

pub(crate) fn progress_label(position: usize, total: usize) -> String {
    gettextrs::gettext("{n} of {total}")
        .replace("{n}", &position.to_string())
        .replace("{total}", &total.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> CardSpec {
        CardSpec {
            title: "Your account".to_owned(),
            body: "Your name shows here.".to_owned(),
            progress: Some(progress_label(2, 4)),
            dismiss: Some("Skip".to_owned()),
            back: true,
            forward: "Next".to_owned(),
            action: None,
        }
    }

    #[gtk::test]
    fn sequence_card_has_every_button() {
        skip_without_gtk!();
        let card = build(&spec());
        assert!(card.back.is_some());
        assert!(card.dismiss.is_some());
        assert_eq!(card.forward.label().unwrap(), "Next");
        assert!(!card.popover.is_autohide(), "click keeps card");
    }

    #[gtk::test]
    fn lone_card_has_forward_only() {
        skip_without_gtk!();
        let card = build(&CardSpec {
            progress: None,
            dismiss: None,
            back: false,
            forward: "Close".to_owned(),
            ..spec()
        });
        assert!(card.back.is_none());
        assert!(card.dismiss.is_none());
    }

    fn buttons_of(card: &Card) -> Vec<gtk::Button> {
        let content = card.popover.child().expect("the card has content");
        let mut buttons = Vec::new();
        let mut row = content.last_child();
        while let Some(widget) = row {
            if let Some(button) = widget.downcast_ref::<gtk::Button>() {
                buttons.push(button.clone());
            }
            buttons.extend(
                widget
                    .observe_children()
                    .into_iter()
                    .flatten()
                    .filter_map(|child| child.downcast::<gtk::Button>().ok()),
            );
            row = widget.prev_sibling();
        }
        buttons
    }

    #[gtk::test]
    fn action_button_names_its_action() {
        skip_without_gtk!();
        let card = build(&CardSpec {
            action: Some(CardAction {
                label: "Verify".to_owned(),
                action_name: Some("app.security"),
            }),
            ..spec()
        });
        let named = buttons_of(&card)
            .into_iter()
            .any(|button| button.action_name().as_deref() == Some("app.security"));
        assert!(named, "action name set");
    }

    #[gtk::test]
    fn ring_removed_on_release() {
        skip_without_gtk!();
        let target = gtk::Button::new();
        let card = build(&spec());
        attach(&card, &target, gtk::PositionType::Bottom);
        assert!(!target.has_css_class(RING_CLASS), "no card yet");
        target.add_css_class(RING_CLASS);
        assert!(card.popover.parent().is_some());
        release(&card.popover);
        assert!(!target.has_css_class(RING_CLASS));
        assert!(card.popover.parent().is_none());
        release(&card.popover);
    }

    #[gtk::test]
    fn card_parented_to_window() {
        skip_without_gtk!();
        let target = gtk::Button::new();
        let icon_strip = gtk::Box::new(gtk::Orientation::Vertical, 0);
        icon_strip.add_css_class("spaces-rail");
        icon_strip.append(&target);
        let window = gtk::Window::builder().child(&icon_strip).build();
        let card = build(&spec());
        attach(&card, &target, gtk::PositionType::Bottom);
        assert_eq!(card.popover.parent(), Some(window.clone().upcast()));
        release(&card.popover);
        assert!(card.popover.parent().is_none());
        window.destroy();
    }

    #[test]
    fn escape_leaves_card_f6_enters() {
        use gtk::gdk::{Key, ModifierType};
        let none = ModifierType::empty();
        assert_eq!(card_key(Key::Escape, none), Some(CardKey::Leave));
        assert_eq!(card_key(Key::F6, none), Some(CardKey::Enter));
        assert_eq!(card_key(Key::F6, ModifierType::SHIFT_MASK), None);
        assert_eq!(card_key(Key::Return, none), None);
    }

    #[gtk::test]
    fn escape_presses_quiet_exit() {
        skip_without_gtk!();
        let card = build(&spec());
        assert_eq!(&card.escape, card.dismiss.as_ref().expect("Skip"));
        let tip = build(&CardSpec {
            dismiss: None,
            ..spec()
        });
        assert_eq!(tip.escape, tip.forward);
    }

    #[gtk::test]
    fn announcement_has_title_body_hint() {
        skip_without_gtk!();
        let card = build(&spec());
        assert!(card.announcement.contains("Your account"));
        assert!(card.announcement.contains("Your name shows here."));
        assert!(card.announcement.contains("F6"));
    }

    #[test]
    fn ring_shows_with_card() {
        crate::test_support::on_x11_for_popups();
        skip_without_gtk!();
        let target = gtk::Button::new();
        let window = gtk::Window::builder().child(&target).build();
        window.present();
        let card = build(&spec());
        attach(&card, &target, gtk::PositionType::Bottom);
        assert!(!target.has_css_class(RING_CLASS), "no card yet");
        card.popover.popup();
        assert!(crate::test_support::pump_until(|| card.popover.is_mapped()));
        assert!(target.has_css_class(RING_CLASS));
        card.popover.popdown();
        assert!(crate::test_support::pump_until(|| !card
            .popover
            .is_mapped()));
        assert!(!target.has_css_class(RING_CLASS), "ring removed");
        release(&card.popover);
        window.destroy();
    }

    #[test]
    fn escape_works_f6_needs_card() {
        assert_eq!(
            window_key(Some(CardKey::Leave), false),
            Some(CardKey::Leave)
        );
        assert_eq!(window_key(Some(CardKey::Leave), true), Some(CardKey::Leave));
        assert_eq!(window_key(Some(CardKey::Enter), true), Some(CardKey::Enter));
        assert_eq!(window_key(Some(CardKey::Enter), false), None);
        assert_eq!(window_key(None, true), None);
    }

    #[gtk::test]
    fn f6_in_window_enters_card() {
        skip_without_gtk!();
        let target = gtk::Button::new();
        let window = gtk::Window::builder().child(&target).build();
        window.present();
        let card = build(&spec());
        attach(&card, &target, gtk::PositionType::Bottom);
        card.popover.popup();
        assert!(enter_on(window.upcast_ref()), "the card takes F6");
        assert!(card.popover.is_autohide(), "card has keyboard");

        let other = gtk::Window::new();
        assert!(!enter_on(other.upcast_ref()), "F6 unhandled");
        release(&card.popover);
        window.destroy();
    }

    // After the wait the card shows only while the window is active. Without a window manager no
    // window gets focus and only the case that holds is checked. `card_watch` covers each case.
    // Plain `#[test]`: `#[gtk::test]` starts GTK before the backend can be set.
    #[test]
    fn card_follows_focus_of_its_window() {
        crate::test_support::on_x11_for_popups();
        skip_without_gtk!();
        let target = gtk::Button::new();
        let window = gtk::Window::builder().child(&target).build();
        window.present();
        let card = build(&spec());
        let popover = card.popover.clone();
        attach(&card, &target, gtk::PositionType::Bottom);
        popover.popup();
        assert!(crate::test_support::pump_until(|| popover.is_visible()));

        crate::test_support::pump_for(card_watch::AWAY_WAIT * 3);
        // Under load the focus can change after the wait, and the card follows one wait later.
        // Wait for the result to settle instead of checking one frame.
        let agree = crate::test_support::settled(|| popover.is_visible() == window.is_active());
        assert!(agree, "card follows window");
        assert!(attached(&popover), "closed card kept");
        release(&popover);
        window.destroy();
    }

    // The target moves without a window resize, as in a scroll.
    #[gtk::test]
    fn arrow_follows_target_that_moves() {
        skip_without_gtk!();
        let target = gtk::Button::with_label("Target");
        let spacer = gtk::Box::new(gtk::Orientation::Vertical, 0);
        spacer.set_size_request(10, 10);
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        column.append(&spacer);
        column.append(&target);
        let window = gtk::Window::builder()
            .child(&column)
            .default_width(400)
            .default_height(400)
            .build();
        window.present();
        assert!(crate::test_support::pump_until(|| target.height() > 0));
        let card = build(&spec());
        let popover = card.popover.clone();
        attach(&card, &target, gtk::PositionType::Bottom);
        popover.popup();
        assert!(crate::test_support::pump_until(|| popover.is_mapped()));
        assert!(crate::test_support::pump_until(|| popover.pointing_to().0));
        let before = popover.pointing_to().1.y();

        spacer.set_size_request(10, 150);
        assert!(
            crate::test_support::pump_until(|| popover.pointing_to().1.y() > before + 100),
            "arrow stayed at {before}"
        );
        release(&popover);
        window.destroy();
    }

    // When a hidden card shows again, it points at its target again. No timer runs while hidden.
    #[gtk::test]
    fn hidden_card_skips_target() {
        skip_without_gtk!();
        let target = gtk::Button::with_label("Target");
        let spacer = gtk::Box::new(gtk::Orientation::Vertical, 0);
        spacer.set_size_request(10, 10);
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        column.append(&spacer);
        column.append(&target);
        let window = gtk::Window::builder()
            .child(&column)
            .default_width(400)
            .default_height(400)
            .build();
        window.present();
        assert!(crate::test_support::pump_until(|| target.height() > 0));
        let card = build(&spec());
        let popover = card.popover.clone();
        attach(&card, &target, gtk::PositionType::Bottom);
        popover.popup();
        assert!(crate::test_support::pump_until(|| popover.pointing_to().0));
        let before = popover.pointing_to().1.y();

        popover.popdown();
        assert!(crate::test_support::pump_until(|| !popover.is_mapped()));
        spacer.set_size_request(10, 150);
        let moved = |target: &gtk::Button, window: &gtk::Window| {
            place(target.upcast_ref(), window.upcast_ref()).map(|place| place.y())
        };
        assert!(crate::test_support::pump_until(
            || moved(&target, &window) > Some(before + 100)
        ));
        assert_eq!(popover.pointing_to().1.y(), before, "a hidden card waits");

        popover.popup();
        assert!(
            crate::test_support::pump_until(|| popover.pointing_to().1.y() > before + 100),
            "arrow back on target"
        );
        release(&popover);
        window.destroy();
    }

    #[test]
    fn progress_label_shows_both_numbers() {
        let label = progress_label(2, 4);
        assert!(label.contains('2'), "{label}");
        assert!(label.contains('4'), "{label}");
    }
}
