//! Reads GNOME Do Not Disturb (`show-banners` off in `org.gnome.desktop.notifications`)
//! through `desktop_setting`.

use std::sync::atomic::{AtomicBool, Ordering};

const SCHEMA: &str = "org.gnome.desktop.notifications";
const KEY: &str = "show-banners";

static ON: AtomicBool = AtomicBool::new(false);

pub(crate) fn is_on() -> bool {
    ON.load(Ordering::Relaxed)
}

fn on_of(show_banners: bool) -> bool {
    !show_banners
}

/// Later calls do nothing.
pub(crate) fn watch() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        crate::support::desktop_setting::follow(SCHEMA, KEY, |value| {
            let Some(shown) = value.get::<bool>() else {
                return false;
            };
            ON.store(on_of(shown), Ordering::Relaxed);
            true
        });
    });
}

#[cfg(test)]
mod tests {
    use super::on_of;

    #[test]
    fn no_banners_means_dnd() {
        assert!(on_of(false));
        assert!(!on_of(true));
    }
}
