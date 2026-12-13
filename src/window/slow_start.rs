//! Notice for a slow start. After `SLOW_START` on the loading page, the page says so and offers
//! Try Again. A page that replaces the loading page ends the watch.

use std::time::{Duration, Instant};

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::MatrixClientWindow;

const SLOW_START: Duration = Duration::from_secs(20);

const LOADING: &str = "loading";

fn watch_goes_on(page: Option<&str>) -> bool {
    page == Some(LOADING)
}

fn start_is_slow(page: Option<&str>, waited: Duration) -> bool {
    watch_goes_on(page) && waited >= SLOW_START
}

impl MatrixClientWindow {
    // Shows the notice and announces it to a screen reader, which doesn't speak a label that
    // appears on its own.
    fn reveal_slow_notice(&self) {
        let imp = self.imp();
        imp.loading_slow.set_visible(true);
        crate::support::announce::announce(
            &*imp.loading_slow_label,
            &imp.loading_slow_label.label(),
            gtk::AccessibleAnnouncementPriority::Medium,
        );
    }

    /// A tick each second checks the page and the time. No source needs removing and closing
    /// the window ends the watch.
    pub(super) fn watch_slow_start(&self) {
        let imp = self.imp();
        imp.loading_slow.set_visible(false);
        let watch = imp.slow_watch.get().wrapping_add(1);
        imp.slow_watch.set(watch);
        let started = Instant::now();
        glib::timeout_add_seconds_local(
            1,
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move || {
                    let imp = window.imp();
                    let page = imp.stack.visible_child_name();
                    let page = page.as_deref();
                    if imp.slow_watch.get() != watch || !watch_goes_on(page) {
                        return glib::ControlFlow::Break;
                    }
                    if start_is_slow(page, started.elapsed()) {
                        window.reveal_slow_notice();
                        return glib::ControlFlow::Break;
                    }
                    glib::ControlFlow::Continue
                }
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_after_twenty_seconds() {
        let loading = Some("loading");
        assert!(!start_is_slow(loading, Duration::from_secs(19)));
        assert!(start_is_slow(loading, Duration::from_secs(20)));
        assert!(start_is_slow(loading, Duration::from_secs(90)));
    }

    #[test]
    fn slow_notice_shows_line() {
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        let window = MatrixClientWindow::new(&app);
        let imp = window.imp();
        assert!(!imp.loading_slow.get_visible());
        assert_eq!(
            imp.loading_slow_label.label(),
            "This takes longer than usual."
        );
        window.reveal_slow_notice();
        assert!(imp.loading_slow.get_visible());
    }

    #[test]
    fn other_page_ends_watch() {
        for page in ["login", "restore-failed", "session"] {
            assert!(!watch_goes_on(Some(page)));
            assert!(!start_is_slow(Some(page), Duration::from_secs(60)));
        }
        assert!(!watch_goes_on(None));
        assert!(watch_goes_on(Some("loading")));
    }
}
