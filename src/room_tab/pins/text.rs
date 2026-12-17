//! Text for the Pins tab (title, pin timestamp, thread or file note). It has no GTK widgets.

use crate::matrix::{PinFile, PinnedMessage};
use crate::support::i18n::ngettext;

pub(crate) fn title(count: Option<usize>) -> String {
    match count {
        Some(count) if count > 0 => {
            gettextrs::gettext("Pins · {n}").replace("{n}", &count.to_string())
        }
        _ => gettextrs::gettext("Pins"),
    }
}

/// Formatted like the timeline: time today, "Yesterday", weekday within a week, else the date.
pub(crate) fn stamp(now: &glib::DateTime, ts: &glib::DateTime) -> String {
    let time = format(ts, crate::support::time::hour_minute());
    let day = |time: &glib::DateTime| (time.year(), time.day_of_year());
    if day(now) == day(ts) {
        return time;
    }
    let yesterday = now.add_days(-1).ok();
    if yesterday.as_ref().map(day) == Some(day(ts)) {
        return gettextrs::gettext("Yesterday, {time}").replace("{time}", &time);
    }
    let days = now.difference(ts).as_days();
    let date = if (0..7).contains(&days) {
        // Translators: the date of a pin in the last week, in strftime(3) codes:
        // %a is the short weekday, %-d the day and %b the short month.
        format(ts, &gettextrs::gettext("%a %-d %b"))
    } else {
        // Translators: the date of an older pin, in strftime(3) codes: %-d is
        // the day, %b the short month and %Y the year.
        format(ts, &gettextrs::gettext("%-d %b %Y"))
    };
    gettextrs::gettext("{date}, {time}")
        .replace("{date}", &date)
        .replace("{time}", &time)
}

pub(crate) fn stamp_ms(ts_ms: u64) -> String {
    let (Some(ts), Ok(now)) = (
        crate::support::time::datetime_from_ms(ts_ms),
        glib::DateTime::now_local(),
    ) else {
        return String::new();
    };
    stamp(&now, &ts)
}

fn format(time: &glib::DateTime, format: &str) -> String {
    time.format(format)
        .map(|text| text.trim().to_owned())
        .unwrap_or_default()
}

pub(crate) fn thread_of(pin: &PinnedMessage) -> Option<String> {
    pin.thread_root
        .clone()
        .or_else(|| (pin.replies > 0).then(|| pin.event_id.clone()))
}

pub(crate) fn earlier_note(pin: &PinnedMessage) -> Option<String> {
    let earlier = pin.earlier_room.is_some();
    earlier.then(|| gettextrs::gettext("In the earlier room"))
}

pub(crate) fn note(pin: &PinnedMessage) -> Option<String> {
    let thread = if pin.thread_root.is_some() {
        Some(gettextrs::gettext("Reply in a thread"))
    } else if pin.replies > 0 {
        Some(ngettext(
            "Thread with {n} reply",
            "Thread with {n} replies",
            pin.replies,
        ))
    } else {
        None
    };
    let file = pin
        .file
        .as_ref()
        .map(|(name, kind)| format!("{name} · {}", file_kind(*kind)));
    let notes: Vec<String> = [earlier_note(pin), thread, file]
        .into_iter()
        .flatten()
        .collect();
    (!notes.is_empty()).then(|| notes.join(" · "))
}

fn file_kind(kind: PinFile) -> String {
    match kind {
        PinFile::Picture => gettextrs::gettext("picture"),
        PinFile::Video => gettextrs::gettext("video"),
        PinFile::Audio => gettextrs::gettext("audio"),
        PinFile::File => gettextrs::gettext("file"),
    }
}

pub(crate) fn spoken(pin: &PinnedMessage, stamp: &str) -> String {
    let mut said = format!("{}, {stamp}: {}", pin.sender, pin.body);
    if let Some(note) = note(pin) {
        said.push_str(". ");
        said.push_str(&note);
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: i32, mo: i32, d: i32, h: i32, mi: i32) -> glib::DateTime {
        glib::DateTime::from_local(y, mo, d, h, mi, 0.0).expect("a date")
    }

    fn pin() -> PinnedMessage {
        PinnedMessage {
            event_id: "$a".to_owned(),
            sender: "Mira".to_owned(),
            body: "the rules".to_owned(),
            has_words: true,
            ..PinnedMessage::default()
        }
    }

    #[test]
    fn title_counts_pins_when_any() {
        assert_eq!(title(None), "Pins");
        assert_eq!(title(Some(0)), "Pins");
        assert_eq!(title(Some(3)), "Pins · 3");
    }

    #[test]
    fn today_pin_shows_time_alone() {
        crate::support::time::set_clock(crate::support::time::Clock::TwentyFour);
        let now = at(2026, 11, 1, 18, 0);
        assert_eq!(stamp(&now, &at(2026, 11, 1, 9, 15)), "09:15");
    }

    #[test]
    fn yesterday_stamp_across_month_year() {
        crate::support::time::set_clock(crate::support::time::Clock::TwentyFour);
        assert_eq!(
            stamp(&at(2026, 11, 1, 0, 5), &at(2026, 10, 31, 23, 50)),
            "Yesterday, 23:50"
        );
        assert_eq!(
            stamp(&at(2027, 1, 1, 8, 0), &at(2026, 12, 31, 9, 15)),
            "Yesterday, 09:15"
        );
    }

    #[test]
    fn stamp_names_weekday_or_year() {
        crate::support::time::set_clock(crate::support::time::Clock::TwentyFour);
        let now = at(2026, 11, 1, 18, 0);
        assert_eq!(stamp(&now, &at(2026, 10, 30, 18, 4)), "Fri 30 Oct, 18:04");
        assert_eq!(stamp(&now, &at(2026, 9, 12, 14, 20)), "12 Sep 2026, 14:20");
    }

    #[test]
    fn future_pin_shows_date() {
        crate::support::time::set_clock(crate::support::time::Clock::TwentyFour);
        let now = at(2026, 11, 1, 18, 0);
        assert_eq!(stamp(&now, &at(2026, 11, 3, 8, 0)), "3 Nov 2026, 08:00");
    }

    #[test]
    fn unknown_time_has_no_stamp() {
        assert_eq!(stamp_ms(0), "");
    }

    #[test]
    fn plain_pin_no_note_thread() {
        assert_eq!(note(&pin()), None);
        assert_eq!(thread_of(&pin()), None);
    }

    #[test]
    fn thread_pins_open_their_root() {
        let reply = PinnedMessage {
            thread_root: Some("$root".to_owned()),
            ..pin()
        };
        assert_eq!(note(&reply).as_deref(), Some("Reply in a thread"));
        assert_eq!(thread_of(&reply).as_deref(), Some("$root"));
        let root = PinnedMessage {
            replies: 4,
            ..pin()
        };
        assert_eq!(note(&root).as_deref(), Some("Thread with 4 replies"));
        assert_eq!(thread_of(&root).as_deref(), Some("$a"));
    }

    #[test]
    fn file_names_kind_beside_thread() {
        let file = PinnedMessage {
            file: Some(("photo.jpg".to_owned(), PinFile::Picture)),
            ..pin()
        };
        assert_eq!(note(&file).as_deref(), Some("photo.jpg · picture"));
        let both = PinnedMessage {
            thread_root: Some("$root".to_owned()),
            ..file
        };
        assert_eq!(
            note(&both).as_deref(),
            Some("Reply in a thread · photo.jpg · picture")
        );
        let old = PinnedMessage {
            earlier_room: Some("!old:example.org".to_owned()),
            ..both
        };
        assert_eq!(
            note(&old).as_deref(),
            Some("In the earlier room · Reply in a thread · photo.jpg · picture")
        );
    }

    #[test]
    fn pin_speech_sender_date_note() {
        let root = PinnedMessage {
            replies: 1,
            ..pin()
        };
        assert_eq!(
            spoken(&root, "09:15"),
            "Mira, 09:15: the rules. Thread with 1 reply"
        );
    }
}
