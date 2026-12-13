//! Closes the menus that `WSLg` leaves open on Wayland. [`crate::domain::popup_guard`] holds the
//! rules and this module applies them to every window.

mod closed_hook;
#[cfg(test)]
mod tests;

use adw::prelude::*;

use crate::domain::popup_guard::{claims_press, closes, PopupFacts, Trigger};

const SWITCH: &str = "BREVE_POPUP_GUARD";
const TRACE: &str = "BREVE_POPUP_TRACE";

// On by default under WSL on Wayland. `switch` is the value of `BREVE_POPUP_GUARD`: `1` turns the
// guard on anywhere on Wayland and `0` turns it off.
fn wanted_from(switch: Option<&str>, wsl: bool, wayland: bool) -> bool {
    match switch.map(str::trim) {
        Some("0") => false,
        Some("1") => wayland,
        _ => wsl && wayland,
    }
}

fn on_wayland() -> bool {
    gtk::gdk::Display::default()
        .is_some_and(|display| display.type_().name() == "GdkWaylandDisplay")
}

pub(crate) fn tracing_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os(TRACE).is_some_and(|value| value == "1"))
}

/// Watches each window of `app` from now on. Call once, after GTK starts. `BREVE_POPUP_TRACE=1`
/// logs what the compositor sends, without any widget text.
pub(crate) fn install(app: &impl IsA<gtk::Application>) {
    let switch = std::env::var(SWITCH).ok();
    if !wanted_from(
        switch.as_deref(),
        crate::support::wsl::is_wsl(),
        on_wayland(),
    ) {
        return;
    }
    tracing::info!("popover guard enabled");
    closed_hook::install();
    for window in app.as_ref().windows() {
        guard(&window);
    }
    app.as_ref().connect_window_added(|_, window| guard(window));
}

// The visible popovers in the mapped part of the tree under `root`, including nested ones. A
// popover is a child of the widget it points at and walking the mapped widgets finds them all.
pub(crate) fn open_popovers(root: &gtk::Widget) -> Vec<gtk::Popover> {
    let mut found = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(widget) = stack.pop() {
        if let Some(popover) = widget.downcast_ref::<gtk::Popover>() {
            if popover.is_visible() {
                found.push(popover.clone());
            }
        }
        let mut child = widget.first_child();
        while let Some(next) = child {
            child = next.next_sibling();
            if next.is_mapped() {
                stack.push(next);
            }
        }
    }
    found
}

fn facts(popover: &gtk::Popover, window: &gtk::Window, app_active: bool) -> PopupFacts {
    PopupFacts {
        autohide: popover.is_autohide(),
        own_rules: popover.has_css_class(crate::domain::popup_guard::OWN_RULES),
        shown: popover.is_visible() && popover.parent().is_some(),
        same_window: popover.root().is_some_and(|root| {
            root.upcast_ref::<gtk::Widget>() == window.upcast_ref::<gtk::Widget>()
        }),
        focus_within: popover
            .state_flags()
            .contains(gtk::StateFlags::FOCUS_WITHIN),
        app_active,
    }
}

fn app_active(window: &gtk::Window) -> bool {
    window
        .application()
        .is_some_and(|app| app.windows().iter().any(GtkWindowExt::is_active))
}

// The windows whose popovers a trigger in `window` can affect: `window` first, then the others.
fn windows_from(window: &gtk::Window) -> Vec<gtk::Window> {
    let mut all = vec![window.clone()];
    all.extend(
        gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|widget| widget.downcast::<gtk::Window>().ok())
            .filter(|other| other != window && other.is_mapped()),
    );
    all
}

/// Closes each popover that `trigger` in `window` closes, in all windows. Returns whether any did.
pub(super) fn apply(window: &gtk::Window, trigger: Trigger, app_active: bool) -> bool {
    let mut closed = false;
    let popovers = windows_from(window)
        .iter()
        .flat_map(|each| open_popovers(each.upcast_ref()))
        .collect::<Vec<_>>();
    for popover in popovers {
        if closes(trigger, facts(&popover, window, app_active)) {
            if tracing_on() {
                tracing::info!(?trigger, kind = %popover.type_().name(), "guard closes popover");
            }
            popover.popdown();
            closed = true;
        }
    }
    closed
}

fn guard(window: &gtk::Window) {
    let press = gtk::GestureClick::builder()
        .button(0)
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    press.connect_pressed(|gesture, _, _, _| {
        let Some(window) = gesture.widget().and_downcast::<gtk::Window>() else {
            return;
        };
        // A press in a popover also reaches its window. Only a press on the window's own surface
        // counts.
        let own = gesture
            .current_event()
            .and_then(|event| event.surface())
            .zip(window.surface())
            .is_some_and(|(at, own)| at == own);
        if tracing_on() {
            tracing::info!(own, "guard saw press");
        }
        pressed(&window, gesture.upcast_ref(), own);
    });
    window.add_controller(press);

    window.connect_is_active_notify(|window| {
        if tracing_on() {
            tracing::info!(active = window.is_active(), "window changed focus");
        }
        if window.is_active() {
            apply(window, Trigger::OtherWindowActive, true);
        } else {
            lost_focus(window, || !app_active_now());
        }
    });
    // Not the size properties: dragging a window edge notifies on every frame.
    for property in ["maximized", "fullscreened", "suspended"] {
        window.connect_notify_local(Some(property), |window, _| {
            apply(window, Trigger::WindowChanged, true);
        });
    }
    window.connect_hide(|window| {
        apply(window, Trigger::WindowChanged, true);
    });
    window.connect_close_request(|window| {
        apply(window, Trigger::WindowChanged, true);
        glib::Propagation::Proceed
    });
}

/// A press on `window`'s own surface (`own`, not a popup's) closes the window's menus. A press that
/// closed one does nothing else.
pub(super) fn pressed(window: &gtk::Window, gesture: &gtk::Gesture, own: bool) -> bool {
    if !own {
        return false;
    }
    let closed = apply(window, Trigger::PressInWindow, true);
    if claims_press(closed) {
        gesture.set_state(gtk::EventSequenceState::Claimed);
    }
    closed
}

fn app_active_now() -> bool {
    gtk::Window::list_toplevels()
        .iter()
        .filter_map(|widget| widget.downcast_ref::<gtk::Window>())
        .any(GtkWindowExt::is_active)
}

/// After the wait, closes the menus of `window` if `still_away` says the application still lacks
/// focus. A menu that holds the keyboard stays open: its grab made the window inactive.
pub(super) fn lost_focus(window: &gtk::Window, still_away: impl Fn() -> bool + 'static) {
    crate::support::away_wait::after_wait(window, still_away, |window| {
        apply(&window, Trigger::AppLostFocus, app_active(&window));
    });
}
