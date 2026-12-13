//! Toasts for results that arrive after the requesting window went away or out of sight.

use adw::prelude::*;

use super::widgets::{plain_toast, toast_overlay_near};

/// Toast overlay of the first visible window in `windows`. A window the application hides (Run
/// in Background) has no viewer, and a window with no overlay can't show a toast.
pub(crate) fn visible_overlay(
    windows: impl IntoIterator<Item = gtk::Window>,
) -> Option<adw::ToastOverlay> {
    windows
        .into_iter()
        .filter(gtk::prelude::WidgetExt::is_visible)
        .find_map(|window| toast_overlay_near(&window))
}

/// `parent` if it is on screen. A live but unmapped parent (a hidden window or an
/// unselected tab) has no viewer.
pub(crate) fn toast_target(parent: Option<gtk::Widget>) -> Option<gtk::Widget> {
    parent.filter(gtk::prelude::WidgetExt::is_mapped)
}

pub(crate) fn toast_near_or_active(parent: Option<gtk::Widget>, message: &str) {
    match toast_target(parent) {
        Some(parent) => super::widgets::toast_near(&parent, message),
        None => toast_in_active_window(message),
    }
}

/// An on-screen window of the application, the active one first.
pub(crate) fn shown_window() -> Option<gtk::Window> {
    let app = gtk::gio::Application::default().and_downcast::<gtk::Application>()?;
    app.active_window()
        .into_iter()
        .chain(app.windows())
        .find(gtk::prelude::WidgetExt::is_mapped)
}

/// Toasts `message` on the focused window, for a result that arrives after the
/// action (a background write). If that window is hidden, another visible window
/// takes the toast, and without one the toast is dropped.
pub(crate) fn toast_in_active_window(message: &str) {
    let Some(app) = gtk::gio::Application::default().and_downcast::<gtk::Application>() else {
        return;
    };
    let windows = app.active_window().into_iter().chain(app.windows());
    if let Some(overlay) = visible_overlay(windows) {
        overlay.add_toast(plain_toast(message));
    } else {
        // The message can contain a display name, and logs must not contain one.
        tracing::debug!("no visible window can show toast");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offscreen_parent_skips_toast() {
        skip_without_gtk!();
        let window = gtk::Window::new();
        assert!(toast_target(Some(window.clone().upcast())).is_none());
        window.present();
        assert!(crate::test_support::pump_until(|| window.is_mapped()));
        assert!(toast_target(Some(window.clone().upcast())).is_some());
        window.destroy();
    }

    fn window_with_overlay() -> (gtk::Window, adw::ToastOverlay) {
        let overlay = adw::ToastOverlay::new();
        let window = gtk::Window::new();
        window.set_child(Some(&overlay));
        (window, overlay)
    }

    #[test]
    fn hidden_window_skipped() {
        skip_without_gtk!();
        let (hidden, _) = window_with_overlay();
        let (shown, overlay) = window_with_overlay();
        shown.present();
        assert!(!hidden.is_visible());
        let found = visible_overlay([hidden.clone(), shown.clone()]);
        assert_eq!(found.as_ref(), Some(&overlay));
        shown.close();
    }

    #[test]
    fn no_visible_window_no_overlay() {
        skip_without_gtk!();
        let (hidden, _) = window_with_overlay();
        assert!(visible_overlay([hidden]).is_none());
        assert!(visible_overlay(Vec::new()).is_none());
    }

    #[test]
    fn visible_window_without_overlay_skipped() {
        skip_without_gtk!();
        let bare = gtk::Window::new();
        bare.present();
        let (shown, overlay) = window_with_overlay();
        shown.present();
        assert_eq!(
            visible_overlay([bare.clone(), shown.clone()]).as_ref(),
            Some(&overlay)
        );
        bare.close();
        shown.close();
    }
}
