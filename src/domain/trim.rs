use std::time::Duration;

pub(crate) const SHORTEST: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Trim {
    pub length: Duration,
    pub start: Duration,
    pub end: Duration,
}

impl Trim {
    pub(crate) fn whole(length: Duration) -> Self {
        Self {
            length,
            start: Duration::ZERO,
            end: length,
        }
    }

    fn shortest(self) -> Duration {
        SHORTEST.min(self.length)
    }

    /// Clamped inside the sound, at least the shortest part before the end.
    pub(crate) fn set_start(&mut self, at: Duration) {
        let latest = self.end.saturating_sub(self.shortest());
        self.start = at.min(latest);
    }

    /// Clamped inside the sound, at least the shortest part after the start.
    pub(crate) fn set_end(&mut self, at: Duration) {
        let earliest = self.start + self.shortest();
        self.end = at.clamp(earliest.min(self.length), self.length);
    }

    pub(crate) fn kept(self) -> Duration {
        self.end.saturating_sub(self.start)
    }

    pub(crate) fn is_whole(self) -> bool {
        self.start.is_zero() && self.end >= self.length
    }
}

/// Formats a time as `m:ss.t`, for example `1:05.3`.
pub(crate) fn clock(at: Duration) -> String {
    let tenths = at.as_millis() / 100;
    let (minutes, rest) = (tenths / 600, tenths % 600);
    format!("{minutes}:{:02}.{}", rest / 10, rest % 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(value: f64) -> Duration {
        Duration::from_secs_f64(value)
    }

    #[test]
    fn new_trim_spans_whole_sound() {
        let trim = Trim::whole(secs(10.0));
        assert!(trim.is_whole());
        assert_eq!(trim.kept(), secs(10.0));
    }

    #[test]
    fn trim_start_end_stay_apart() {
        let mut trim = Trim::whole(secs(10.0));
        trim.set_start(secs(4.0));
        trim.set_end(secs(3.0));
        assert_eq!(trim.end, secs(4.5), "end keeps minimum span");
        trim.set_start(secs(9.9));
        assert_eq!(trim.start, secs(4.0), "start keeps minimum span");
        trim.set_end(secs(99.0));
        assert_eq!(trim.end, secs(10.0));
        assert!(!trim.is_whole());
        assert_eq!(trim.kept(), secs(6.0));
    }

    #[test]
    fn short_sound_ignores_trim_edits() {
        let mut trim = Trim::whole(secs(0.3));
        trim.set_start(secs(0.2));
        trim.set_end(secs(0.1));
        assert_eq!(trim.start, Duration::ZERO);
        assert_eq!(trim.end, secs(0.3));
        assert!(trim.is_whole());
    }

    #[test]
    fn zero_length_sound_no_panic() {
        let mut trim = Trim::whole(Duration::ZERO);
        trim.set_start(secs(1.0));
        trim.set_end(secs(1.0));
        assert_eq!(trim.kept(), Duration::ZERO);
    }

    #[test]
    fn clock_shows_minutes_seconds_tenths() {
        assert_eq!(clock(Duration::ZERO), "0:00.0");
        assert_eq!(clock(secs(65.34)), "1:05.3");
        assert_eq!(clock(secs(600.0)), "10:00.0");
    }
}
