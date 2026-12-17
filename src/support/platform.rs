//! Window sizing, long-press helpers and desktop integration.

use gtk::prelude::*;

/// Follows the desktop clock format and Do Not Disturb. Later calls do nothing.
pub(crate) fn follow_system_settings(window: &impl IsA<gtk::Window>) {
    let _ = window;
    crate::support::desktop_clock::read();
    crate::support::do_not_disturb::watch();
}

const SCREEN_SHARE_PERCENT: i32 = 90;

pub(crate) type Size = (i32, i32);

thread_local! {
    static CUTTING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// True while a window's default size is cut to fit the screen. A cut size isn't the
/// user's choice, so callers don't save it.
pub(crate) fn is_cutting() -> bool {
    CUTTING.get()
}

/// Keeps `window` no larger than its screen. A 1280x720 screen is shorter than some defaults.
/// Reads the size at realize, after the code that set it and before the first frame.
pub(crate) fn fit_on_screen(window: &gtk::Window) {
    window.connect_realize(|window| {
        if let Some(screen) = screen_of(window) {
            cut_to(window, screen);
        }
    });
}

/// Cuts `window`'s default size to fit `screen`. A saved size is untouched, see [`is_cutting`].
pub(crate) fn cut_to(window: &gtk::Window, screen: Size) {
    let wanted = window.default_size();
    let fitted = fitted_size(wanted, screen);
    if fitted != wanted {
        CUTTING.set(true);
        window.set_default_size(fitted.0, fitted.1);
        CUTTING.set(false);
    }
}

/// Adds `window` to the application of `parent`, else the default one. `app.*` actions then
/// resolve and the `window_added` hook fits it. With no application the window is fitted
/// here: a window with only a transient parent reaches no hook.
pub(crate) fn join_application(window: &impl IsA<gtk::Window>, parent: Option<&gtk::Window>) {
    let window: &gtk::Window = window.as_ref();
    if window.application().is_some() {
        return;
    }
    let app = parent
        .and_then(GtkWindowExt::application)
        .or_else(|| gtk::gio::Application::default().and_downcast::<gtk::Application>());
    match app {
        Some(app) => window.set_application(Some(&app)),
        None if !window.is_realized() => fit_on_screen(window),
        None => {}
    }
}

/// Screen of [`reference_window`], else the largest. An unmapped window has no position yet.
pub(crate) fn screen_of(window: &gtk::Window) -> Option<Size> {
    let display = WidgetExt::display(window);
    let screen_size_of = |other: &gtk::Window| {
        let monitor = display.monitor_at_surface(&other.surface()?)?;
        let geometry = monitor.geometry();
        Some((geometry.width(), geometry.height()))
    };
    let known = reference_window(window).as_ref().and_then(screen_size_of);
    choose_screen(known, &screens(&display))
}

// Window whose screen `window` uses: itself once mapped, else its parent if mapped, else
// the last used mapped application window (the window list puts the last used first).
fn reference_window(window: &gtk::Window) -> Option<gtk::Window> {
    if window.is_mapped() {
        return Some(window.clone());
    }
    window
        .transient_for()
        .filter(WidgetExt::is_mapped)
        .or_else(|| {
            window.application().and_then(|app| {
                app.windows()
                    .into_iter()
                    .find(|other| other != window && other.is_mapped())
            })
        })
}

fn screens(display: &gtk::gdk::Display) -> Vec<Size> {
    display
        .monitors()
        .iter::<gtk::gdk::Monitor>()
        .flatten()
        .map(|monitor| {
            let geometry = monitor.geometry();
            (geometry.width(), geometry.height())
        })
        .collect()
}

/// Uses `known`, else the largest of `all`, the guess that cuts a window the least.
pub(crate) fn choose_screen(known: Option<Size>, all: &[Size]) -> Option<Size> {
    known.or_else(|| {
        all.iter()
            .copied()
            .max_by_key(|&(width, height)| i64::from(width) * i64::from(height))
    })
}

/// Cuts `wanted` to [`SCREEN_SHARE_PERCENT`] of `screen` per axis. Sizes of 0 or less stay.
pub(crate) fn fitted_size(wanted: (i32, i32), screen: (i32, i32)) -> (i32, i32) {
    let fit = |want: i32, room: i32| {
        if want <= 0 || room <= 0 {
            want
        } else {
            want.min(room * SCREEN_SHARE_PERCENT / 100)
        }
    };
    (fit(wanted.0, screen.0), fit(wanted.1, screen.1))
}

/// Runs `open` at the press position (widget coordinates) on a touch long press. Touch
/// has no second button or hover. The press claims its touch so the lift isn't also a tap.
pub(crate) fn on_long_press(widget: &impl IsA<gtk::Widget>, open: impl Fn(f64, f64) + 'static) {
    let press = gtk::GestureLongPress::new();
    press.set_touch_only(true);
    press.connect_pressed(move |press, x, y| {
        open(x, y);
        press.set_state(gtk::EventSequenceState::Claimed);
    });
    widget.add_controller(press);
}

/// Calls `open` with the widget and the pointer on a secondary click or a touch long press.
pub(crate) fn on_context_press(
    widget: &impl IsA<gtk::Widget>,
    open: impl Fn(&gtk::Widget, f64, f64) + 'static,
) {
    let open = std::rc::Rc::new(open);
    let click = gtk::GestureClick::new();
    click.set_button(gtk::gdk::BUTTON_SECONDARY);
    let on_click = std::rc::Rc::clone(&open);
    click.connect_pressed(move |gesture, _, x, y| {
        gesture.set_state(gtk::EventSequenceState::Claimed);
        if let Some(widget) = gesture.widget() {
            on_click(&widget, x, y);
        }
    });
    widget.add_controller(click);
    let press = gtk::GestureLongPress::new();
    press.set_touch_only(true);
    press.connect_pressed(move |press, x, y| {
        if let Some(widget) = press.widget() {
            open(&widget, x, y);
        }
        press.set_state(gtk::EventSequenceState::Claimed);
    });
    widget.add_controller(press);
}

// CSS class of the popovers opened here. Cleanup removes only its own.
const TOUCH_TOOLTIP: &str = "touch-tooltip";

const TOUCH_TOOLTIP_OWNER: &str = "touch-tooltip-owner";

/// Shows `widget`'s tooltip on a touch long press. GTK shows none for touch.
/// The tooltip text is read at press time.
pub(crate) fn tooltip_on_long_press(widget: &impl IsA<gtk::Widget>) {
    widget.add_css_class(TOUCH_TOOLTIP_OWNER);
    let target = widget.as_ref().downgrade();
    on_long_press(widget, move |x, y| {
        if let Some(target) = target.upgrade() {
            show_tooltip(&target, x, y);
        }
    });
    // Drop the tooltip popover when the widget unmaps. A menu button's own popover stays.
    widget.as_ref().connect_unmap(|widget| {
        let mut child = widget.first_child();
        while let Some(current) = child {
            child = current.next_sibling();
            if current.is::<gtk::Popover>() && current.has_css_class(TOUCH_TOOLTIP) {
                current.unparent();
            }
        }
    });
}

// Opens `widget`'s tooltip as a popover at `(x, y)`, in widget coordinates. `None` without a
// tooltip or out of the tree: a popover on a parent with no root crashes at `popup`.
fn show_tooltip(widget: &gtk::Widget, x: f64, y: f64) -> Option<gtk::Popover> {
    let text = widget.tooltip_text().filter(|text| !text.is_empty())?;
    let label = gtk::Label::builder()
        .label(text.as_str())
        .wrap(true)
        .max_width_chars(40)
        .xalign(0.0)
        .build();
    show_touch_card(widget, &label, x, y)
}

/// Opens `child` in a popover over `widget` at `(x, y)` (widget coordinates), the touch
/// stand-in for a hover. `None` if the widget is out of the tree. The popover goes with it.
pub(crate) fn show_touch_card(
    widget: &gtk::Widget,
    child: &impl IsA<gtk::Widget>,
    x: f64,
    y: f64,
) -> Option<gtk::Popover> {
    widget.root()?;
    let popover = gtk::Popover::builder().child(child).build();
    popover.add_css_class(TOUCH_TOOLTIP);
    popover.set_parent(widget);
    #[expect(clippy::cast_possible_truncation)]
    let point = gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1);
    popover.set_pointing_to(Some(&point));
    crate::support::widgets::unparent_when_closed(&popover);
    popover.popup();
    Some(popover)
}

/// What Flatpak says about this install. `None` outside a Flatpak.
pub(crate) fn flatpak_info() -> Option<String> {
    std::fs::read_to_string("/.flatpak-info").ok()
}

/// Whether the desktop lets Breve post a notification, or `None` if it can't tell.
pub(crate) fn notifications_allowed() -> Option<bool> {
    {
        gnome_app_notifications()
    }
}

// GNOME's `enable` switch for Breve's notifications, if the host schema is installed.
// A sandbox reads its own settings and never the host's, and returns `None`.
fn gnome_app_notifications() -> Option<bool> {
    use gtk::gio;
    use gtk::prelude::*;
    if std::path::Path::new("/.flatpak-info").exists() {
        return None;
    }
    let schema = gio::SettingsSchemaSource::default()?
        .lookup("org.gnome.desktop.notifications.application", true)?;
    if !schema.has_key("enable") {
        return None;
    }
    // GNOME names the path from the desktop ID, with each non-alphanumeric character as
    // a dash.
    let id: String = crate::profile::desktop_entry()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let path = format!("/org/gnome/desktop/notifications/application/{id}/");
    let settings = gio::Settings::new_full(&schema, gio::SettingsBackend::NONE, Some(&path));
    Some(settings.boolean("enable"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn window_fits_screen() {
        use super::fitted_size;
        assert_eq!(fitted_size((1100, 760), (1280, 720)), (1100, 648));
        assert_eq!(fitted_size((960, 720), (1280, 720)), (960, 648));
        assert_eq!(fitted_size((2000, 760), (1280, 720)), (1152, 648));
        assert_eq!(fitted_size((420, 600), (1920, 1080)), (420, 600));
        assert_eq!(fitted_size((-1, -1), (1280, 720)), (-1, -1));
        assert_eq!(fitted_size((960, 720), (0, 0)), (960, 720));
    }

    #[test]
    fn window_takes_screen_else_largest() {
        let (wide, small, tall) = ((2560, 1440), (1280, 720), (1080, 1920));
        assert_eq!(choose_screen(Some(small), &[wide, small]), Some(small));
        assert_eq!(choose_screen(None, &[small, wide]), Some(wide));
        assert_eq!(choose_screen(None, &[wide, small]), Some(wide));
        assert_eq!(choose_screen(None, &[small, tall]), Some(tall));
        assert_eq!(choose_screen(None, &[small]), Some(small));
        assert_eq!(choose_screen(None, &[]), None);
        assert_eq!(choose_screen(Some(small), &[]), Some(small));
    }

    // GTK lists a new window first, and the active window is no sign before it shows.
    #[test]
    fn new_window_takes_visible_screen() {
        skip_without_gtk!();
        let app = crate::test_support::registered_app();
        let shown = gtk::Window::new();
        shown.set_application(Some(&app));
        shown.present();
        assert!(crate::test_support::pump_until(|| shown.is_mapped()));
        let new = gtk::Window::new();
        new.set_application(Some(&app));

        assert_eq!(reference_window(&new), Some(shown.clone()));
        new.destroy();
        shown.destroy();
    }

    #[test]
    fn hidden_parent_yields_visible() {
        skip_without_gtk!();
        let app = crate::test_support::registered_app();
        let shown = gtk::Window::new();
        shown.set_application(Some(&app));
        shown.present();
        let hidden = gtk::Window::new();
        hidden.set_application(Some(&app));
        let child = gtk::Window::new();
        child.set_application(Some(&app));
        child.set_transient_for(Some(&hidden));
        assert!(crate::test_support::pump_until(|| shown.is_mapped()));
        assert!(!hidden.is_mapped());

        assert_eq!(reference_window(&child), Some(shown.clone()));

        let also_shown = gtk::Window::new();
        also_shown.set_application(Some(&app));
        also_shown.present();
        assert!(crate::test_support::pump_until(|| also_shown.is_mapped()));
        child.set_transient_for(Some(&also_shown));
        assert_eq!(reference_window(&child), Some(also_shown.clone()));
        for window in [&child, &hidden, &also_shown, &shown] {
            window.destroy();
        }
    }

    #[test]
    fn realized_window_fits_screen() {
        skip_without_gtk!();
        let window = gtk::Window::new();
        window.set_default_size(9_000, 9_000);
        fit_on_screen(&window);
        let screen =
            choose_screen(None, &screens(&WidgetExt::display(&window))).expect("a monitor");
        WidgetExt::realize(&window);
        assert_eq!(window.default_size(), fitted_size((9_000, 9_000), screen));
        assert!(window.default_size().0 < 9_000, "the cut ran");
        window.destroy();
    }

    #[test]
    fn cut_is_not_user_resize() {
        skip_without_gtk!();
        let window = gtk::Window::new();
        window.set_default_size(1100, 760);
        let seen = std::rc::Rc::new(std::cell::Cell::new(false));
        let flag = seen.clone();
        window.connect_default_height_notify(move |_| flag.set(is_cutting()));
        cut_to(&window, (1280, 720));
        assert!(seen.get(), "notify during cut");
        assert!(!is_cutting(), "and the cut ends");
        assert_eq!(window.default_size(), (1100, 648));
        window.set_default_size(900, 500);
        assert!(!seen.get(), "user size is no cut");
        window.destroy();
    }

    use super::*;

    fn button_on_screen(tooltip: Option<&str>) -> (gtk::Window, gtk::Box, gtk::Button) {
        let button = gtk::Button::with_label("5");
        button.set_tooltip_text(tooltip);
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        column.append(&button);
        let window = gtk::Window::new();
        window.set_child(Some(&column));
        window.present();
        crate::test_support::pump();
        (window, column, button)
    }

    #[test]
    fn long_press_says_tooltip() {
        skip_without_gtk!();
        let (window, _, button) = button_on_screen(Some("Alice, Bob"));

        let popover = show_tooltip(button.upcast_ref(), 4.0, 4.0).expect("a popover");
        assert_eq!(popover.parent().as_ref(), Some(button.upcast_ref()));
        let label = popover
            .child()
            .and_downcast::<gtk::Label>()
            .expect("a label");
        assert_eq!(label.text(), "Alice, Bob");

        popover.popdown();
        crate::test_support::pump();
        assert!(popover.parent().is_none(), "closed popover has no parent");
        window.destroy();
    }

    #[test]
    fn no_tooltip_opens_no_popover() {
        skip_without_gtk!();
        let (window, _, button) = button_on_screen(None);
        assert!(show_tooltip(button.upcast_ref(), 0.0, 0.0).is_none());
        button.set_tooltip_text(Some(""));
        assert!(show_tooltip(button.upcast_ref(), 0.0, 0.0).is_none());
        window.destroy();
    }

    // A popover left on a disposed widget floods critical warnings.
    #[test]
    fn removed_widget_takes_only_tooltip() {
        skip_without_gtk!();
        let (window, column, button) = button_on_screen(Some("Alice"));
        tooltip_on_long_press(&button);
        let own = gtk::Popover::new();
        own.set_parent(&button);
        let tooltip = show_tooltip(button.upcast_ref(), 0.0, 0.0).expect("a popover");

        column.remove(&button);
        crate::test_support::pump();
        assert!(tooltip.parent().is_none(), "the tooltip goes");
        assert_eq!(
            own.parent().as_ref(),
            Some(button.upcast_ref()),
            "the other stays"
        );
        own.unparent();
        window.destroy();
    }

    #[test]
    fn window_joins_parent_application() {
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        let gtk_app = app.clone().upcast::<gtk::Application>();
        let parent = gtk::ApplicationWindow::new(&app);
        let child = gtk::Window::new();
        child.set_transient_for(Some(&parent));
        assert!(child.application().is_none());

        join_application(&child, Some(parent.upcast_ref()));
        assert_eq!(child.application().as_ref(), Some(&gtk_app));
        join_application(&child, Some(parent.upcast_ref()));
        assert_eq!(child.application().as_ref(), Some(&gtk_app));
        child.destroy();
        parent.destroy();
    }
}
