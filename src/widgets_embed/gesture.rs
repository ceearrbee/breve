//! Which user gesture a widget window's navigation has, and how often that window can open the
//! browser. No GTK here.

use std::time::{Duration, Instant};

/// Shortest time between two pages that one widget window opens in the browser. A script that
/// clicks a link in a loop opens only one page.
pub(super) const OPEN_GAP: Duration = Duration::from_secs(1);

/// The gesture of a navigation. A redirect has the `kept` answer of the load it redirects;
/// another navigation has its `own`.
pub(super) fn gesture_of(is_redirect: bool, own: bool, kept: bool) -> bool {
    if is_redirect {
        kept
    } else {
        own
    }
}

#[derive(Debug, Default)]
pub(super) struct Opens {
    kept: std::cell::Cell<bool>,
    last: std::cell::Cell<Option<Instant>>,
}

impl Opens {
    pub(super) fn note(&self, own: bool) {
        self.kept.set(own);
    }

    pub(super) fn kept(&self) -> bool {
        self.kept.get()
    }

    /// True when the window can open the browser at `now`. A true result uses up the kept gesture.
    /// One click then opens one page, even through a redirect that two paths see.
    pub(super) fn take(&self, now: Instant) -> bool {
        let rested = self
            .last
            .get()
            .is_none_or(|last| now.saturating_duration_since(last) >= OPEN_GAP);
        if rested {
            self.last.set(Some(now));
            self.kept.set(false);
        }
        rested
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirect_inherits_load_gesture() {
        assert!(gesture_of(true, false, true));
        assert!(!gesture_of(true, true, false));
        assert!(gesture_of(false, true, false));
        assert!(!gesture_of(false, false, true));
    }

    #[test]
    fn open_uses_up_kept_gesture() {
        let opens = Opens::default();
        opens.note(true);
        assert!(opens.kept());
        assert!(opens.take(Instant::now()));
        assert!(!opens.kept());
    }

    #[test]
    fn loop_opens_only_one_page() {
        let opens = Opens::default();
        let start = Instant::now();
        assert!(opens.take(start));
        for step in 1..10 {
            assert!(!opens.take(start + Duration::from_millis(step * 50)));
        }
        assert!(opens.take(start + OPEN_GAP));
    }
}
