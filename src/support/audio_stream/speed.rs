//! Voice message playback speeds and when a rate change needs a seek.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Speed {
    #[default]
    Normal,
    OneAndHalf,
    Double,
}

impl Speed {
    /// Wraps back to 1x after the last speed.
    pub(crate) fn next(self) -> Self {
        match self {
            Self::Normal => Self::OneAndHalf,
            Self::OneAndHalf => Self::Double,
            Self::Double => Self::Normal,
        }
    }

    pub(crate) fn rate(self) -> f64 {
        match self {
            Self::Normal => 1.0,
            Self::OneAndHalf => 1.5,
            Self::Double => 2.0,
        }
    }

    /// The label stays untranslated: it is a number and a letter.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Normal => "1x",
            Self::OneAndHalf => "1.5x",
            Self::Double => "2x",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RateChange {
    /// Position to seek from, in microseconds.
    SeekNow(i64),
    /// The next play or seek applies the rate.
    Wait,
}

/// A seek applies a new rate. Wait when the stream isn't prepared (no position yet) or has
/// ended (the next seek to 0 applies it). Otherwise redo an unfinished GTK seek at its own target.
pub(crate) fn rate_change(
    prepared: bool,
    ended: bool,
    pending_seek: Option<i64>,
    position: Option<i64>,
) -> RateChange {
    if !prepared || ended {
        return RateChange::Wait;
    }
    match pending_seek.or(position) {
        Some(at) => RateChange::SeekNow(at.max(0)),
        None => RateChange::Wait,
    }
}

pub(crate) fn rate_differs(a: f64, b: f64) -> bool {
    (a - b).abs() > f64::EPSILON
}

pub(crate) fn micros_of(nanoseconds: u64) -> i64 {
    i64::try_from(nanoseconds / 1000).unwrap_or(i64::MAX)
}

/// Negative input gives 0. `u64::MAX` is `GST_CLOCK_TIME_NONE`, which
/// `ClockTime::from_nseconds` refuses, so huge input clamps one below it.
pub(crate) fn nanos_of(microseconds: i64) -> u64 {
    u64::try_from(microseconds)
        .unwrap_or_default()
        .saturating_mul(1000)
        .min(u64::MAX - 1)
}

#[cfg(test)]
mod tests {
    use super::{micros_of, nanos_of, rate_change, rate_differs, RateChange, Speed};

    #[test]
    fn speed_button_cycles_rates() {
        let first = Speed::default();
        assert_eq!(first, Speed::Normal);
        assert_eq!(first.next(), Speed::OneAndHalf);
        assert_eq!(first.next().next(), Speed::Double);
        assert_eq!(first.next().next().next(), Speed::Normal);
    }

    #[test]
    fn speeds_have_rate_label() {
        let all = [Speed::Normal, Speed::OneAndHalf, Speed::Double];
        let rates: Vec<f64> = all.iter().map(|speed| speed.rate()).collect();
        assert_eq!(rates, [1.0, 1.5, 2.0]);
        let labels: Vec<&str> = all.iter().map(|speed| speed.label()).collect();
        assert_eq!(labels, ["1x", "1.5x", "2x"]);
    }

    #[test]
    fn rate_change_seeks_from_position() {
        assert_eq!(
            rate_change(true, false, None, Some(3_000_000)),
            RateChange::SeekNow(3_000_000)
        );
        assert_eq!(
            rate_change(true, false, None, Some(-5)),
            RateChange::SeekNow(0)
        );
    }

    #[test]
    fn rate_change_waits_unprepared() {
        assert_eq!(rate_change(false, false, None, None), RateChange::Wait);
        assert_eq!(
            rate_change(false, false, None, Some(1_000_000)),
            RateChange::Wait
        );
        assert_eq!(
            rate_change(true, true, None, Some(8_000_000)),
            RateChange::Wait
        );
        assert_eq!(
            rate_change(true, false, None, None),
            RateChange::Wait,
            "wait without position"
        );
    }

    #[test]
    fn rate_change_redoes_pending_seek() {
        assert_eq!(
            rate_change(true, false, Some(2_000_000), Some(9_000_000)),
            RateChange::SeekNow(2_000_000)
        );
    }

    #[test]
    fn rate_sent_when_different() {
        assert!(!rate_differs(1.0, 1.0));
        assert!(rate_differs(1.0, 1.5));
        assert!(rate_differs(2.0, 1.0));
    }

    #[test]
    fn time_units_convert() {
        assert_eq!(micros_of(1_500_000_000), 1_500_000);
        assert_eq!(micros_of(999), 0);
        assert_eq!(micros_of(u64::MAX), 18_446_744_073_709_551);
        assert_eq!(nanos_of(2_000_000), 2_000_000_000);
        assert_eq!(nanos_of(-1), 0);
        assert_eq!(nanos_of(i64::MAX), u64::MAX - 1, "stops below NONE");
    }
}
