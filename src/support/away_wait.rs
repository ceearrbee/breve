//! Delay before a window that goes inactive closes its popups. Compositors such as `WSLg`
//! make a popup its own window and briefly focus it. The click on the popup arrives first.

use std::time::Duration;

use glib::prelude::*;

pub(crate) const AWAY_WAIT: Duration = Duration::from_millis(300);

/// Runs `then` after [`AWAY_WAIT`] if `object` is alive and `still_away()` is true by then.
pub(crate) fn after_wait<T: ObjectType>(
    object: &T,
    still_away: impl Fn() -> bool + 'static,
    then: impl FnOnce(T) + 'static,
) {
    let weak = object.downgrade();
    glib::timeout_add_local_once(AWAY_WAIT, move || {
        if let Some(object) = weak.upgrade().filter(|_| still_away()) {
            then(object);
        }
    });
}
