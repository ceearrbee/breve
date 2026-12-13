//! Greeting of the hour on Home. It updates each full hour while the page shows.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::HomeView;

pub(super) fn follow(home: &HomeView) {
    home.connect_map(|home| {
        refresh(home);
        schedule(home);
    });
    home.connect_unmap(|home| {
        if let Some(clock) = home.imp().greeting_clock.take() {
            clock.remove();
        }
    });
}

fn refresh(home: &HomeView) {
    let greeting = crate::support::time::local_greeting();
    let label = &home.imp().greeting_label;
    label.set_label(&greeting);
    label.set_visible(!greeting.is_empty());
}

fn schedule(home: &HomeView) {
    let wait = glib::DateTime::now_local().map_or(3600, |now| {
        crate::support::time::seconds_to_next_hour(now.minute(), now.second())
    });
    let clock = glib::timeout_add_seconds_local_once(
        wait,
        weak!(home, move || {
            home.imp().greeting_clock.take();
            refresh(&home);
            schedule(&home);
        }),
    );
    if let Some(old) = home.imp().greeting_clock.replace(Some(clock)) {
        old.remove();
    }
}
