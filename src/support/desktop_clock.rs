//! Follows the user's GNOME 12- or 24-hour clock setting through `desktop_setting`. A change
//! emits `Signal::Clock`, and each open timeline rewrites its times.

use crate::support::time::Clock;

const SCHEMA: &str = "org.gnome.desktop.interface";
const KEY: &str = "clock-format";

/// Reads the clock once and follows it. Stays off the window start path: the bus
/// answers later. No answer keeps the 24-hour clock. Later calls return at once.
pub(crate) fn read() {
    static READ: std::sync::Once = std::sync::Once::new();
    READ.call_once(|| {
        crate::support::desktop_setting::follow(SCHEMA, KEY, |value| {
            value.str().is_some_and(|format| {
                adopt(format);
                true
            })
        });
        watch_sleep();
    });
}

const SLEEP_CHECK_SECS: u32 = 60;
const SLEEP_GAP_US: i64 = 60_000_000;

// A wall clock ahead of the awake clock means a sleep. GLib timers count awake time only;
// a timestamp aged by a timer runs late after a sleep.
fn woke_from_sleep(wall_delta_us: i64, awake_delta_us: i64) -> bool {
    wall_delta_us.saturating_sub(awake_delta_us) > SLEEP_GAP_US
}

// Treats a sleep like a clock change, which tells the windows to recompute every stamp and age.
fn watch_sleep() {
    let last = std::cell::Cell::new((glib::real_time(), glib::monotonic_time()));
    glib::timeout_add_seconds_local(SLEEP_CHECK_SECS, move || {
        let now = (glib::real_time(), glib::monotonic_time());
        let (wall, awake) = last.replace(now);
        if woke_from_sleep(now.0 - wall, now.1 - awake) {
            crate::application::emit(crate::application::Signal::Clock);
        }
        glib::ControlFlow::Continue
    });
}

// Applies `value` and notifies the windows only if the clock changed.
fn adopt(value: &str) {
    let Some(clock) = clock_of(value) else {
        return;
    };
    if crate::support::time::clock() != clock {
        crate::support::time::set_clock(clock);
        crate::application::emit(crate::application::Signal::Clock);
    }
}

fn clock_of(value: &str) -> Option<Clock> {
    match value {
        "12h" => Some(Clock::Twelve),
        "24h" => Some(Clock::TwentyFour),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{clock_of, woke_from_sleep};
    use crate::support::time::Clock;

    const MINUTE_US: i64 = 60_000_000;

    #[test]
    fn wall_clock_ahead_means_sleep() {
        // One minute awake, but eight hours on the wall.
        assert!(woke_from_sleep(480 * MINUTE_US, MINUTE_US));
        assert!(!woke_from_sleep(MINUTE_US, MINUTE_US));
        assert!(!woke_from_sleep(MINUTE_US + 5_000_000, MINUTE_US));
        assert!(!woke_from_sleep(-480 * MINUTE_US, MINUTE_US));
    }

    #[test]
    fn gnome_value_names_its_clock() {
        assert_eq!(clock_of("12h"), Some(Clock::Twelve));
        assert_eq!(clock_of("24h"), Some(Clock::TwentyFour));
        assert_eq!(clock_of(""), None);
    }
}
