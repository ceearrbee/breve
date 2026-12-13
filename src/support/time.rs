//! Time labels and recency steps for the roster and timeline.
//! They derive from message timestamps, never from presence.

pub(crate) const HOUR_MS: u64 = 60 * 60 * 1000;
const MINUTE_MS: u64 = 60 * 1000;
/// The recency tint lasts six hours after the last message.
pub(crate) const WARM_AGE_MS: u64 = 6 * HOUR_MS;
const GAP_THRESHOLD_MS: u64 = HOUR_MS;

pub(crate) fn now_ms() -> u64 {
    u64::try_from(glib::DateTime::now_utc().map_or(0, |now| now.to_unix())).unwrap_or(0) * 1000
}

/// Age of the last message; `None` when there is none (`ts == 0`), 0 for a future timestamp.
pub(crate) fn age_ms(now_ms: u64, last_ts_ms: u64) -> Option<u64> {
    (last_ts_ms > 0).then(|| now_ms.saturating_sub(last_ts_ms))
}

/// Age under which a conversation reads as "now". Shorter than the recency tint.
pub(crate) const FRESH_AGE_MS: u64 = 5 * MINUTE_MS;

pub(crate) fn is_fresh(age: Option<u64>) -> bool {
    age.is_some_and(|age| age < FRESH_AGE_MS)
}

/// Length of the arrival animation, the three pulses of `.recency-arrive` in `style/list.css`.
pub(crate) const ARRIVAL_MS: u64 = 7_200;

pub(crate) fn is_arriving(age: Option<u64>) -> bool {
    age.is_some_and(|age| age < ARRIVAL_MS)
}

const _: () = assert!(ARRIVAL_MS < FRESH_AGE_MS);

/// Wait until a row's recency classes next change, at the end of the arrival and of each
/// painted tint step. `None` when no change is ahead.
pub(crate) fn recency_recheck(age: Option<u64>) -> Option<u64> {
    let age = age?;
    std::iter::once(ARRIVAL_MS)
        .chain(STEP_THRESHOLDS_MS)
        .filter(|end| age < *end)
        .min()
        .map(|end| end - age)
}

/// Number of recency steps. Step 0 is the newest. The last has no tint.
pub(crate) const ACTIVITY_STEPS: u8 = 8;

/// Fixed class names of the recency steps, newest first. A fixed name needs no
/// allocation when a recycled row updates.
pub(crate) const ACTIVITY_STEP_CLASSES: [&str; ACTIVITY_STEPS as usize] = [
    "activity-step-0",
    "activity-step-1",
    "activity-step-2",
    "activity-step-3",
    "activity-step-4",
    "activity-step-5",
    "activity-step-6",
    "activity-step-7",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Clock {
    TwentyFour,
    Twelve,
}

impl Clock {
    pub(crate) const fn hour_minute(self) -> &'static str {
        match self {
            Self::TwentyFour => "%H:%M",
            Self::Twelve => "%-l:%M %p",
        }
    }

    /// Hour and minute without AM or PM, such as "21:05" or "9:05".
    pub(crate) const fn short(self) -> &'static str {
        match self {
            Self::TwentyFour => "%H:%M",
            Self::Twelve => "%-l:%M",
        }
    }
}

// True for a 12-hour clock. Atomic: worker threads format times too.
static TWELVE_HOUR: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Fed by `crate::support::desktop_clock`.
pub(crate) fn set_clock(clock: Clock) {
    TWELVE_HOUR.store(clock == Clock::Twelve, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn clock() -> Clock {
    if TWELVE_HOUR.load(std::sync::atomic::Ordering::Relaxed) {
        Clock::Twelve
    } else {
        Clock::TwentyFour
    }
}

pub(crate) fn hour_minute() -> &'static str {
    clock().hour_minute()
}

/// Short time for the gutter of a grouped line, or empty for an unknown time.
pub(crate) fn short_time(ts_ms: u64) -> String {
    format_ms(ts_ms, clock().short())
}

// Accepts IANA-style names (`America/New_York`). GLib opens a path as a zone file, which a
// remote value must never reach. A name with no area must be all letters (`GMT`) or a tzdata
// rule name. `UTC+3` is refused: GLib reads it as a POSIX TZ with a flipped sign.
fn zone_name_ok(zone: &str) -> bool {
    const RULE_NAMES: [&str; 4] = ["CST6CDT", "EST5EDT", "MST7MDT", "PST8PDT"];
    if !zone.contains('/') {
        return RULE_NAMES.contains(&zone)
            || (!zone.is_empty() && zone.chars().all(|c| c.is_ascii_alphabetic()));
    }
    zone.split('/').all(|part| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-'))
    })
}

/// Time now in `zone` (the `m.tz` of MSC4175), on the user's clock. `None` for a zone this
/// system doesn't know, so it never shows a wrong time.
pub(crate) fn time_in_zone(zone: &str) -> Option<String> {
    if !zone_name_ok(zone) {
        return None;
    }
    // An unknown name gives no zone, but an empty one gives the local zone. Compare the
    // identifier as well.
    let resolved = glib::TimeZone::from_identifier(Some(zone))?;
    if resolved.identifier() != zone {
        return None;
    }
    let now = glib::DateTime::now(&resolved).ok()?;
    now.format(hour_minute()).ok().map(Into::into)
}

pub(crate) fn local_zone_name() -> Option<String> {
    let name: String = glib::TimeZone::local().identifier().into();
    // A bare offset ("+01") is not an IANA name.
    (name.contains('/') || name == "UTC").then_some(name)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DateProblem {
    Format,
    NoSuchDay,
    InFuture,
}

impl DateProblem {
    pub(crate) fn message(self) -> String {
        match self {
            Self::Format => gettextrs::gettext("Write the date as YYYY-MM-DD"),
            Self::NoSuchDay => gettextrs::gettext("That day doesn't exist"),
            Self::InFuture => gettextrs::gettext("That date is in the future"),
        }
    }
}

/// Local midnight of the day `input` (`YYYY-MM-DD`) names, as a Unix ms timestamp.
/// `now_ms` bounds dates in the past.
pub(crate) fn local_date_start_ms(input: &str, now_ms: u64) -> Result<u64, DateProblem> {
    let parts: Vec<&str> = input.trim().split('-').collect();
    let [year, month, day] = parts.as_slice() else {
        return Err(DateProblem::Format);
    };
    if year.len() != 4 || month.len() != 2 || day.len() != 2 {
        return Err(DateProblem::Format);
    }
    let (Ok(year), Ok(month), Ok(day)) = (
        year.parse::<i32>(),
        month.parse::<i32>(),
        day.parse::<i32>(),
    ) else {
        return Err(DateProblem::Format);
    };
    // GLib refuses a day that the month doesn't have.
    let start = glib::DateTime::from_local(year, month, day, 0, 0, 0.0)
        .map_err(|_| DateProblem::NoSuchDay)?;
    let ms = u64::try_from(start.to_unix())
        .map(|secs| secs * 1000)
        .map_err(|_| DateProblem::NoSuchDay)?;
    if ms > now_ms {
        return Err(DateProblem::InFuture);
    }
    Ok(ms)
}

/// Local `DateTime` from a Unix ms timestamp; `None` for 0 or overflow.
pub(crate) fn datetime_from_ms(ts_ms: u64) -> Option<glib::DateTime> {
    let secs = i64::try_from(ts_ms / 1000).ok().filter(|&s| s > 0)?;
    glib::DateTime::from_unix_local(secs).ok()
}

// Upper age bound (ms) of each step but the last. The painted steps end at [`WARM_AGE_MS`],
// one shade per step.
const STEP_THRESHOLDS_MS: [u64; (ACTIVITY_STEPS - 1) as usize] = [
    FRESH_AGE_MS,
    15 * MINUTE_MS,
    30 * MINUTE_MS,
    HOUR_MS,
    2 * HOUR_MS,
    4 * HOUR_MS,
    WARM_AGE_MS,
];

/// Recency step of an age, `0` to `ACTIVITY_STEPS - 1`; `None` for no message.
#[expect(clippy::expect_used, reason = "build invariant")]
pub(crate) fn activity_step(age: Option<u64>) -> Option<u8> {
    let age = age?;
    let step = STEP_THRESHOLDS_MS
        .iter()
        .position(|threshold| age < *threshold)
        .unwrap_or(STEP_THRESHOLDS_MS.len());
    Some(
        u8::try_from(step)
            .expect("step <= STEP_THRESHOLDS_MS.len() == ACTIVITY_STEPS - 1, fits u8"),
    )
}

/// Relative label of a message: "now" under a minute, "{n}m" under an hour, then empty.
/// The caller adds the separator, which keeps punctuation out of the translated strings.
pub(crate) fn relative_age(age: Option<u64>) -> String {
    match age {
        Some(age) if age < MINUTE_MS => gettextrs::gettext("now"),
        Some(age) if age < HOUR_MS => {
            let mins = age / MINUTE_MS;
            // Translators: a compact "minutes ago" label, such as "5m".
            gettextrs::gettext("{n}m").replace("{n}", &mins.to_string())
        }
        _ => String::new(),
    }
}

pub(crate) fn time_with_age(full: &str, age: &str) -> Option<String> {
    match (full.is_empty(), age.is_empty()) {
        (true, true) => None,
        (false, true) => Some(full.to_owned()),
        (true, false) => Some(age.to_owned()),
        (false, false) => Some(format!("{full} · {age}")),
    }
}

/// Label of a long pause between two messages: the local time the talk resumes.
/// `None` for a pair out of order or a gap under an hour.
pub(crate) fn gap_label(prev_ms: u64, ts_ms: u64) -> Option<String> {
    ts_ms
        .checked_sub(prev_ms)
        .filter(|gap| *gap >= GAP_THRESHOLD_MS)?;
    datetime_from_ms(ts_ms)
        .and_then(|dt| dt.format(hour_minute()).ok())
        .map(|formatted| formatted.trim().to_string())
}

/// Row stamp: "HH:MM" today, weekday within the week, "Mon D" within the year, else the year.
pub(crate) fn relative_stamp(now: &glib::DateTime, ts: &glib::DateTime) -> String {
    let format = if (now.year(), now.day_of_year()) == (ts.year(), ts.day_of_year()) {
        hour_minute().to_owned()
    } else if now.difference(ts).as_days() < 7 {
        "%a".to_owned()
    } else if now.year() == ts.year() {
        // Translators: the date of a row in this year, in strftime(3) codes:
        // %b is the short month and %-d the day. Put them in your order.
        gettextrs::gettext("%b %-d")
    } else {
        "%Y".to_owned()
    };
    ts.format(&format)
        .map(|formatted| formatted.trim().to_string())
        .unwrap_or_default()
}

pub(crate) const ROW_DATE_AGE_MS: u64 = 12 * HOUR_MS;

/// [`row_stamp`] of a Unix ms timestamp against now. Empty for 0.
pub(crate) fn row_stamp_ms(timestamp_ms: u64) -> String {
    let (Some(time), Ok(now)) = (datetime_from_ms(timestamp_ms), glib::DateTime::now_local())
    else {
        return String::new();
    };
    row_stamp(&now, &time)
}

/// Buddy-list row stamp: the time within [`ROW_DATE_AGE_MS`] (ahead or back), then "Mon D".
/// Past [`ROW_DAY_AGE_DAYS`] in another year, "Mon YYYY", which keeps the row narrow.
pub(crate) fn row_stamp(now: &glib::DateTime, ts: &glib::DateTime) -> String {
    let format = if now.difference(ts).as_milliseconds().unsigned_abs() < ROW_DATE_AGE_MS {
        hour_minute().to_owned()
    } else if now.year() == ts.year() || now.difference(ts).as_days().abs() < ROW_DAY_AGE_DAYS {
        // Translators: the date of a row in this year, in strftime(3) codes:
        // %b is the short month and %-d the day. Put them in your order.
        gettextrs::gettext("%b %-d")
    } else {
        // Translators: the date of a row in another year, in strftime(3)
        // codes: %b is the short month and %Y the year.
        gettextrs::gettext("%b %Y")
    };
    ts.format(&format)
        .map(|formatted| formatted.trim().to_string())
        .unwrap_or_default()
}

// A row of another year keeps its day for this many days.
const ROW_DAY_AGE_DAYS: i64 = 180;

/// Day a search or history load reached: "Mon D", with the year for another year than `now`.
pub(crate) fn reach_day(now: &glib::DateTime, ts: &glib::DateTime) -> String {
    let format = if now.year() == ts.year() {
        gettextrs::gettext("%b %-d")
    } else {
        // Translators: a whole date in strftime(3) codes: %b is the short
        // month, %-d the day and %Y the year. Put them in your order.
        gettextrs::gettext("%b %-d, %Y")
    };
    ts.format(&format)
        .map(|formatted| formatted.trim().to_string())
        .unwrap_or_default()
}

/// Wait until a row stamp turns from a time to a date; `None` after that.
pub(crate) fn row_stamp_recheck(age: Option<u64>) -> Option<u64> {
    age.filter(|age| *age < ROW_DATE_AGE_MS)
        .map(|age| ROW_DATE_AGE_MS - age)
}

pub(crate) fn day_heading(ts_ms: u64) -> String {
    datetime_from_ms(ts_ms)
        // Translators: the heading of one day, in strftime(3) codes: %A is the
        // weekday, %-d the day with no pad, %B the month and %Y the year. Put
        // them in your order.
        .and_then(|time| time.format(&gettextrs::gettext("%A, %-d %B %Y")).ok())
        .map_or_else(|| gettextrs::gettext("No date"), Into::into)
}

/// Local day of `ts_ms` as `YYYY-MM-DD`, to group by, or empty for an unknown time.
pub(crate) fn day_key(ts_ms: u64) -> String {
    datetime_from_ms(ts_ms)
        .and_then(|time| time.format("%Y-%m-%d").ok())
        .map(Into::into)
        .unwrap_or_default()
}

/// Full local time for a tooltip, such as "Wednesday 1 July 2026 · 09:05", or empty for 0.
pub(crate) fn format_full(ts_ms: u64) -> String {
    // Translators: a whole date, in strftime(3) codes: %A is the weekday, %-e
    // the day, %B the month and %Y the year. Put them in your order.
    let date = gettextrs::gettext("%A %-e %B %Y");
    format_ms(ts_ms, &format!("{date} · {}", hour_minute()))
}

/// Local time of `ts_ms` in `strftime` form `format`, or empty for an unknown time (0).
pub(crate) fn format_ms(ts_ms: u64, format: &str) -> String {
    datetime_from_ms(ts_ms)
        .and_then(|time| time.format(format).ok())
        .map(|formatted| formatted.trim().to_string())
        .unwrap_or_default()
}

/// Seconds from `minute`:`second` to the next full hour, at least 1.
pub(crate) fn seconds_to_next_hour(minute: i32, second: i32) -> u32 {
    let elapsed = minute.clamp(0, 59) * 60 + second.clamp(0, 59);
    u32::try_from(3600 - elapsed).unwrap_or(1).max(1)
}

/// Greeting for a local `hour` (0-23). Late night counts as evening.
pub(crate) fn greeting(hour: u32) -> &'static str {
    match hour {
        5..=11 => crate::support::i18n::N_("Good morning"),
        12..=17 => crate::support::i18n::N_("Good afternoon"),
        _ => crate::support::i18n::N_("Good evening"),
    }
}

/// Translated greeting for the local hour now, or empty with no local clock.
pub(crate) fn local_greeting() -> String {
    glib::DateTime::now_local()
        .map(|now| gettextrs::gettext(greeting(u32::try_from(now.hour()).unwrap_or(0))))
        .unwrap_or_default()
}

pub(crate) fn day_line(day: &glib::DateTime) -> String {
    // Translators: the date under your name, in strftime(3) codes: %A is the
    // day of the week, %B the month and %-d the day. Put them in your order.
    day.format(&gettextrs::gettext("%A, %B %-d"))
        .map(Into::into)
        .unwrap_or_default()
}

/// Today's date for the identity card, or empty with no local clock.
pub(crate) fn local_day_line() -> String {
    glib::DateTime::now_local()
        .map(|now| day_line(&now))
        .unwrap_or_default()
}

pub(crate) fn elapsed_label(elapsed: std::time::Duration) -> String {
    let seconds = elapsed.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greeting_follows_hour() {
        assert_eq!(greeting(5), "Good morning");
        assert_eq!(greeting(11), "Good morning");
        assert_eq!(greeting(12), "Good afternoon");
        assert_eq!(greeting(17), "Good afternoon");
        assert_eq!(greeting(18), "Good evening");
        assert_eq!(greeting(23), "Good evening");
        assert_eq!(greeting(2), "Good evening");
        assert_eq!(greeting(4), "Good evening");
    }

    #[test]
    fn time_follows_reader_clock() {
        let time = glib::DateTime::from_utc(2026, 7, 1, 21, 5, 0.0).expect("a time");
        let on = |format: &str| time.format(format).expect("a format").to_string();
        assert_eq!(on(Clock::TwentyFour.hour_minute()), "21:05");
        assert_eq!(on(Clock::Twelve.hour_minute()), "9:05 PM");
        assert_eq!(on(Clock::TwentyFour.short()), "21:05");
        assert_eq!(on(Clock::Twelve.short()), "9:05");
        // A test reads no desktop clock, so the 24-hour start clock stays.
        assert_eq!(clock(), Clock::TwentyFour);
    }

    #[test]
    fn known_zone_time_unknown_none() {
        let utc = time_in_zone("UTC").expect("UTC is a zone every system knows");
        assert_eq!(utc.len(), 5);
        assert_eq!(utc.chars().nth(2), Some(':'));
        assert_eq!(utc.chars().filter(char::is_ascii_digit).count(), 4);

        assert_eq!(time_in_zone("Mars/Olympus_Mons"), None);
        assert_eq!(time_in_zone(""), None);
    }

    #[test]
    fn non_iana_zone_no_time() {
        for zone in ["UTC+3", "XYZ-3", "+03", "UTC-5", "XYZ3", "EST5"] {
            assert!(!zone_name_ok(zone), "{zone}");
            assert_eq!(time_in_zone(zone), None, "{zone}");
        }
        for zone in [
            "UTC",
            "America/New_York",
            "Etc/GMT+5",
            "America/Port-au-Prince",
        ] {
            assert!(zone_name_ok(zone), "{zone}");
        }
    }

    #[test]
    fn zone_without_area_shows_time() {
        for zone in ["GMT", "EST5EDT", "CET", "Japan"] {
            assert!(zone_name_ok(zone), "{zone}");
        }
        // Every system with tzdata knows these two.
        assert!(time_in_zone("GMT").is_some());
        assert!(time_in_zone("EST5EDT").is_some());
        assert_eq!(time_in_zone("Atlantis"), None);
    }

    #[test]
    fn path_zone_refused() {
        for path in [
            "/etc/passwd",
            "../../../etc/passwd",
            "UTC/../x",
            "a//b",
            "/dev/stdin",
        ] {
            assert!(!zone_name_ok(path), "{path}");
        }
        for name in [
            "UTC",
            "America/New_York",
            "Etc/GMT+5",
            "America/Port-au-Prince",
        ] {
            assert!(zone_name_ok(name), "{name}");
        }
    }

    #[test]
    fn date_becomes_day_start_moment() {
        let start = local_date_start_ms("2026-03-04", u64::MAX).expect("a real date");
        let time = datetime_from_ms(start).expect("a local time");
        assert_eq!(
            (time.year(), time.month(), time.day_of_month()),
            (2026, 3, 4)
        );
        assert_eq!((time.hour(), time.minute()), (0, 0));
        assert!(time.seconds() < 1.0);
    }

    #[test]
    fn invalid_date_is_refused() {
        for bad in [
            "",
            "today",
            "2026",
            "2026-03",
            "2026/03/04",
            "20260304",
            "x-y-z",
            "2026-3-4-5",
        ] {
            assert_eq!(
                local_date_start_ms(bad, u64::MAX),
                Err(DateProblem::Format),
                "{bad} must not parse"
            );
        }
        for bad in ["2026-13-01", "2026-00-10", "2026-02-31", "2026-04-00"] {
            assert_eq!(
                local_date_start_ms(bad, u64::MAX),
                Err(DateProblem::NoSuchDay),
                "{bad} is not a day"
            );
        }
    }

    #[test]
    fn date_in_future_is_refused() {
        let start = local_date_start_ms("2026-03-04", u64::MAX).expect("a real date");
        assert_eq!(
            local_date_start_ms("2026-03-04", start - 1000),
            Err(DateProblem::InFuture)
        );
        assert_eq!(local_date_start_ms("2026-03-04", start), Ok(start));
    }

    fn dt(y: i32, mo: i32, d: i32, h: i32, mi: i32) -> glib::DateTime {
        glib::DateTime::from_local(y, mo, d, h, mi, 0.0).expect("valid datetime")
    }

    #[test]
    fn clock_waits_for_next_hour() {
        assert_eq!(seconds_to_next_hour(0, 0), 3600);
        assert_eq!(seconds_to_next_hour(59, 59), 1);
        assert_eq!(seconds_to_next_hour(30, 0), 1800);
        assert_eq!(seconds_to_next_hour(-4, 99), 3541);
    }

    #[test]
    fn day_line_names_date() {
        let day = glib::DateTime::from_utc(2026, 10, 6, 9, 0, 0.0).expect("a date");
        assert_eq!(day_line(&day), "Tuesday, October 6");
    }

    #[test]
    fn zero_stamp_none_future_clamps() {
        assert_eq!(age_ms(1_000, 0), None);
        assert_eq!(age_ms(5_000, 2_000), Some(3_000));
        // A stamp a little in the future (clock skew) is "now".
        assert_eq!(age_ms(2_000, 5_000), Some(0));
    }

    #[test]
    fn fresh_only_first_minutes() {
        assert!(!is_fresh(None)); // never had a message
        assert!(is_fresh(Some(0))); // just now
        assert!(is_fresh(Some(FRESH_AGE_MS - 1)));
        assert!(!is_fresh(Some(FRESH_AGE_MS))); // window closed
        assert!(!is_fresh(Some(HOUR_MS)));
    }

    #[test]
    fn arrival_is_first_pulses_only() {
        assert!(!is_arriving(None));
        assert!(is_arriving(Some(0)));
        assert!(is_arriving(Some(ARRIVAL_MS - 1)));
        assert!(!is_arriving(Some(ARRIVAL_MS)));
    }

    #[test]
    fn row_refresh_on_class_change() {
        // The arrival ends, then the fresh time ends, then each painted step of the tint
        // ends, then nothing changes.
        assert_eq!(recency_recheck(Some(0)), Some(ARRIVAL_MS));
        assert_eq!(recency_recheck(Some(ARRIVAL_MS - 200)), Some(200));
        assert_eq!(
            recency_recheck(Some(ARRIVAL_MS)),
            Some(FRESH_AGE_MS - ARRIVAL_MS)
        );
        assert_eq!(recency_recheck(Some(FRESH_AGE_MS - 1)), Some(1));
        assert_eq!(
            recency_recheck(Some(FRESH_AGE_MS)),
            Some(15 * MINUTE_MS - FRESH_AGE_MS)
        );
        assert_eq!(recency_recheck(Some(HOUR_MS)), Some(HOUR_MS));
        assert_eq!(recency_recheck(Some(WARM_AGE_MS - 1)), Some(1));
        assert_eq!(recency_recheck(Some(WARM_AGE_MS)), None);
        assert_eq!(recency_recheck(None), None);
    }

    #[test]
    fn recheck_lands_on_step_change() {
        let mut age = 0;
        while let Some(wait) = recency_recheck(Some(age)) {
            let before = activity_step(Some(age));
            age += wait;
            let after = activity_step(Some(age));
            assert!(
                before != after || is_fresh(Some(age - 1)) || is_arriving(Some(age - 1)),
                "recheck at {age} changes step"
            );
        }
        assert_eq!(age, WARM_AGE_MS, "last recheck ends tint");
    }

    #[test]
    fn activity_step_grows_with_age() {
        assert_eq!(activity_step(None), None);
        assert_eq!(activity_step(Some(0)), Some(0));
        let ages = [
            20 * MINUTE_MS,
            2 * HOUR_MS,
            5 * HOUR_MS,
            20 * HOUR_MS,
            40 * HOUR_MS,
            100 * HOUR_MS,
            400 * HOUR_MS,
        ];
        let mut prev = 0u8;
        for age in ages {
            let step = activity_step(Some(age)).expect("aged room has a step");
            assert!(step >= prev, "age {age} regressed step {step} < {prev}");
            assert!(step < ACTIVITY_STEPS, "step {step} out of range");
            prev = step;
        }
        assert_eq!(
            activity_step(Some(10_000 * HOUR_MS)),
            Some(ACTIVITY_STEPS - 1)
        );
    }

    #[test]
    fn painted_steps_span_six_hours() {
        assert_eq!(activity_step(Some(FRESH_AGE_MS - 1)), Some(0));
        assert_eq!(activity_step(Some(FRESH_AGE_MS)), Some(1));
        assert_eq!(
            activity_step(Some(WARM_AGE_MS - 1)),
            Some(ACTIVITY_STEPS - 2)
        );
        assert_eq!(activity_step(Some(WARM_AGE_MS)), Some(ACTIVITY_STEPS - 1));
    }

    #[test]
    fn tooltip_joins_age_time() {
        assert_eq!(time_with_age("", ""), None);
        assert_eq!(
            time_with_age("2 Oct 2026, 16:16", "").as_deref(),
            Some("2 Oct 2026, 16:16")
        );
        assert_eq!(
            time_with_age("2 Oct 2026, 16:16", "5m").as_deref(),
            Some("2 Oct 2026, 16:16 · 5m")
        );
        assert_eq!(time_with_age("", "now").as_deref(), Some("now"));
    }

    #[test]
    fn relative_age_decays_to_clock() {
        assert_eq!(relative_age(None), "");
        assert_eq!(relative_age(Some(0)), "now");
        assert_eq!(relative_age(Some(59 * 1000)), "now");
        assert_eq!(relative_age(Some(MINUTE_MS)), "1m");
        assert_eq!(relative_age(Some(59 * MINUTE_MS)), "59m");
        // From one hour, the clock time replaces the label.
        assert_eq!(relative_age(Some(HOUR_MS)), "");
        assert_eq!(relative_age(Some(5 * HOUR_MS)), "");
    }

    #[test]
    fn gap_label_marks_hour_pauses() {
        assert_eq!(gap_label(5_000, 5_000), None); // equal
        assert_eq!(gap_label(5_000, 1_000), None); // out of order
        assert_eq!(gap_label(0, 59 * 60 * 1000), None); // under threshold
        let resumed = dt(2026, 7, 1, 16, 36);
        let ms = u64::try_from(resumed.to_unix()).unwrap_or(0) * 1000;
        assert_eq!(gap_label(ms - 3 * HOUR_MS, ms), Some("16:36".into()));
        assert_eq!(gap_label(ms - HOUR_MS, ms), Some("16:36".into()));
        assert_eq!(gap_label(ms - GAP_THRESHOLD_MS + 1, ms), None);
    }

    #[test]
    fn row_stamp_time_then_date() {
        let now = dt(2026, 7, 1, 9, 0);
        // 11:59 back, across midnight: still the time.
        assert_eq!(row_stamp(&now, &dt(2026, 6, 30, 21, 1)), "21:01");
        // Exactly 12 hours back is a date.
        assert_eq!(row_stamp(&now, &dt(2026, 6, 30, 21, 0)), "Jun 30");
        // Earlier today, but more than 12 hours back, is a date too.
        let late = dt(2026, 7, 1, 23, 0);
        assert_eq!(row_stamp(&late, &dt(2026, 7, 1, 10, 0)), "Jul 1");
        assert_eq!(row_stamp(&now, &dt(2026, 7, 1, 8, 59)), "08:59");
    }

    #[test]
    fn other_year_stamp_names_year() {
        let now = dt(2026, 1, 1, 9, 0);
        // Within 12 hours across the new year: the time.
        assert_eq!(row_stamp(&now, &dt(2025, 12, 31, 22, 0)), "22:00");
        assert_eq!(row_stamp(&now, &dt(2025, 12, 30, 12, 0)), "Dec 30");
        assert_eq!(row_stamp(&now, &dt(2025, 7, 20, 12, 0)), "Jul 20");
        assert_eq!(row_stamp(&now, &dt(2025, 6, 1, 12, 0)), "Jun 2025");
        assert_eq!(row_stamp(&now, &dt(2019, 3, 4, 12, 0)), "Mar 2019");
        let late = dt(2026, 12, 20, 9, 0);
        assert_eq!(row_stamp(&late, &dt(2026, 1, 3, 12, 0)), "Jan 3");
    }

    #[test]
    fn future_stamp_is_time() {
        let now = dt(2026, 7, 1, 9, 0);
        // Clock skew of the sender. A time ahead of now reads as now does.
        assert_eq!(row_stamp(&now, &dt(2026, 7, 1, 9, 30)), "09:30");
        assert_eq!(row_stamp(&now, &dt(2026, 7, 3, 9, 30)), "Jul 3");
        assert_eq!(row_stamp(&now, &dt(2099, 3, 4, 9, 30)), "Mar 2099");
    }

    #[test]
    fn no_message_stamp_empty() {
        assert_eq!(row_stamp_ms(0), "");
    }

    #[test]
    fn stamp_rechecks_at_twelve_hours() {
        assert_eq!(row_stamp_recheck(None), None);
        assert_eq!(row_stamp_recheck(Some(0)), Some(ROW_DATE_AGE_MS));
        assert_eq!(row_stamp_recheck(Some(ROW_DATE_AGE_MS - 5)), Some(5));
        assert_eq!(row_stamp_recheck(Some(ROW_DATE_AGE_MS)), None);
        assert_eq!(row_stamp_recheck(Some(u64::MAX)), None);
        assert_eq!(ROW_DATE_AGE_MS, 12 * HOUR_MS);
    }

    #[test]
    fn reach_day_year_when_differs() {
        let now = dt(2026, 7, 1, 9, 0);
        assert_eq!(reach_day(&now, &dt(2026, 7, 1, 8, 0)), "Jul 1");
        assert_eq!(reach_day(&now, &dt(2026, 5, 3, 8, 0)), "May 3");
        assert_eq!(reach_day(&now, &dt(2025, 12, 30, 8, 0)), "Dec 30, 2025");
    }

    #[test]
    fn relative_stamp_precision_matches_age() {
        let now = dt(2026, 7, 1, 15, 0); // a Wednesday
        assert_eq!(relative_stamp(&now, &dt(2026, 7, 1, 9, 5)), "09:05");
        assert_eq!(relative_stamp(&now, &dt(2026, 6, 29, 12, 0)), "Mon");
        assert_eq!(relative_stamp(&now, &dt(2026, 5, 12, 12, 0)), "May 12");
        assert_eq!(relative_stamp(&now, &dt(2025, 12, 30, 12, 0)), "2025");
    }

    #[test]
    fn format_full_time_or_empty() {
        assert_eq!(format_full(0), "");
        // A stamp from the local calendar holds in every time zone.
        let ms = u64::try_from(dt(2026, 7, 1, 9, 5).to_unix()).unwrap_or(0) * 1000;
        let full = format_full(ms);
        assert!(full.contains("2026"), "got {full:?}");
        assert!(full.contains("09:05"), "got {full:?}");
        assert!(full.contains("July"), "got {full:?}");
    }

    #[test]
    fn datetime_from_ms_zero_none() {
        assert!(datetime_from_ms(0).is_none());
        let ms = u64::try_from(dt(2026, 7, 1, 9, 5).to_unix()).unwrap_or(0) * 1000;
        let parsed = datetime_from_ms(ms).expect("real stamp parses");
        assert_eq!(parsed.year(), 2026);
    }
}
