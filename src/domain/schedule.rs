use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Later {
    HalfHour,
    Hour,
    ThreeHours,
    TomorrowMorning,
}

impl Later {
    pub(crate) const ALL: [Self; 4] = [
        Self::HalfHour,
        Self::Hour,
        Self::ThreeHours,
        Self::TomorrowMorning,
    ];

    pub(crate) fn label(self) -> String {
        match self {
            Self::HalfHour => gettextrs::gettext("In 30 Minutes"),
            Self::Hour => gettextrs::gettext("In 1 Hour"),
            Self::ThreeHours => gettextrs::gettext("In 3 Hours"),
            Self::TomorrowMorning => gettextrs::gettext("Tomorrow at 9:00"),
        }
    }
}

const MORNING_HOUR: i32 = 9;

pub(crate) fn delay(choice: Later, now: &glib::DateTime) -> Duration {
    match choice {
        Later::HalfHour => Duration::from_mins(30),
        Later::Hour => Duration::from_hours(1),
        Later::ThreeHours => Duration::from_hours(3),
        Later::TomorrowMorning => until_tomorrow_morning(now),
    }
}

// Wait until 9:00 the next day, or one day if the clock cannot compute that time.
fn until_tomorrow_morning(now: &glib::DateTime) -> Duration {
    let morning = now.add_days(1).ok().and_then(|tomorrow| {
        glib::DateTime::new(
            &now.timezone(),
            tomorrow.year(),
            tomorrow.month(),
            tomorrow.day_of_month(),
            MORNING_HOUR,
            0,
            0.0,
        )
        .ok()
    });
    morning
        .map(|morning| morning.difference(now).as_seconds())
        .and_then(|seconds| u64::try_from(seconds).ok())
        .map_or(Duration::from_hours(24), Duration::from_secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(hour: i32, minute: i32) -> glib::DateTime {
        glib::DateTime::new(&glib::TimeZone::utc(), 2026, 11, 10, hour, minute, 0.0)
            .expect("a time")
    }

    #[test]
    fn fixed_choices_wait_their_time() {
        let now = at(12, 0);
        assert_eq!(delay(Later::HalfHour, &now), Duration::from_mins(30));
        assert_eq!(delay(Later::ThreeHours, &now), Duration::from_hours(3));
    }

    #[test]
    fn tomorrow_morning_is_nine() {
        assert_eq!(
            delay(Later::TomorrowMorning, &at(21, 30)),
            Duration::from_mins(11 * 60 + 30)
        );
        assert_eq!(
            delay(Later::TomorrowMorning, &at(8, 0)),
            Duration::from_hours(25),
            "before nine: next day"
        );
    }

    #[test]
    fn each_choice_has_own_label() {
        let labels: std::collections::HashSet<String> =
            Later::ALL.into_iter().map(Later::label).collect();
        assert_eq!(labels.len(), Later::ALL.len());
    }
}
