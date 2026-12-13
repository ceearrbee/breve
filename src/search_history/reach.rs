//! Text for how far a read has gone: "searched back to May 3 · 240 events".

use crate::matrix::search_progress::Reach;
use crate::support::i18n::fill;

pub(super) fn status_words(reach: &Reach, now: Option<&glib::DateTime>) -> String {
    let count = crate::support::i18n::ngettext("{n} event", "{n} events", reach.events);
    // The homeserver gives no older event. The history this account can read ends there, which
    // isn't always the start of the room.
    if reach.at_start {
        // Translators: part of the Search and History status line.
        return fill(
            &gettextrs::gettext("searched back to the earliest visible message · {count}"),
            &[("{count}", &count)],
        );
    }
    match day(reach, now) {
        // Translators: part of the Search and History status line.
        Some(day) => fill(
            &gettextrs::gettext("searched back to {day} · {count}"),
            &[("{day}", &day), ("{count}", &count)],
        ),
        None => fill(
            &gettextrs::gettext("searched {count}"),
            &[("{count}", &count)],
        ),
    }
}

pub(super) fn loading_words(reach: Option<&Reach>, now: Option<&glib::DateTime>) -> String {
    let Some(reach) = reach else {
        return gettextrs::gettext("Searching…");
    };
    let count = crate::support::i18n::ngettext("{n} event", "{n} events", reach.events);
    match day(reach, now) {
        Some(day) => fill(
            &gettextrs::gettext("Searching… back to {day} · {count}"),
            &[("{day}", &day), ("{count}", &count)],
        ),
        None => fill(
            &gettextrs::gettext("Searching… {count}"),
            &[("{count}", &count)],
        ),
    }
}

/// Markup for a status page description. The name another user chose is escaped.
pub(super) fn no_membership_words(
    name: &str,
    reach: Option<&Reach>,
    now: Option<&glib::DateTime>,
) -> String {
    let name = glib::markup_escape_text(name);
    let name = name.as_str();
    let template = match reach {
        Some(reach) if reach.at_start => {
            gettextrs::gettext("No join or leave events for {name} in readable history")
        }
        Some(reach) => match day(reach, now) {
            Some(day) => {
                return fill(
                    &gettextrs::gettext("No join or leave events for {name} since {day}"),
                    &[("{name}", name), ("{day}", &day)],
                )
            }
            None => gettextrs::gettext("No join or leave events for {name} in loaded history"),
        },
        None => gettextrs::gettext("No join or leave events for {name} in loaded history"),
    };
    fill(&template, &[("{name}", name)])
}

fn day(reach: &Reach, now: Option<&glib::DateTime>) -> Option<String> {
    let oldest = crate::support::time::datetime_from_ms(reach.oldest_ms)?;
    Some(crate::support::time::reach_day(now?, &oldest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_name_escaped() {
        let words = no_membership_words("<a href='x'>Ana</a>", None, None);
        assert!(words.contains("&lt;a href="));
        assert!(!words.contains("<a"));
    }

    fn dt(y: i32, mo: i32, d: i32) -> glib::DateTime {
        glib::DateTime::from_local(y, mo, d, 12, 0, 0.0).expect("valid datetime")
    }

    fn ms(at: &glib::DateTime) -> u64 {
        u64::try_from(at.to_unix()).unwrap_or(0) * 1000
    }

    fn reach(oldest: u64, events: usize, at_start: bool) -> Reach {
        Reach {
            oldest_ms: oldest,
            events,
            at_start,
        }
    }

    #[test]
    fn status_names_day_and_count() {
        let now = dt(2026, 7, 1);
        assert_eq!(
            status_words(&reach(ms(&dt(2026, 5, 3)), 240, false), Some(&now)),
            "searched back to May 3 · 240 events"
        );
        assert_eq!(
            status_words(&reach(ms(&dt(2025, 5, 3)), 1, false), Some(&now)),
            "searched back to May 3, 2025 · 1 event"
        );
    }

    #[test]
    fn status_says_start_of_room() {
        let now = dt(2026, 7, 1);
        assert_eq!(
            status_words(&reach(ms(&dt(2026, 5, 3)), 12, true), Some(&now)),
            "searched back to the earliest visible message · 12 events"
        );
    }

    #[test]
    fn reach_without_time_counts_events() {
        assert_eq!(status_words(&reach(0, 3, false), None), "searched 3 events");
        let now = dt(2026, 7, 1);
        assert_eq!(
            status_words(&reach(0, 3, false), Some(&now)),
            "searched 3 events"
        );
    }

    #[test]
    fn empty_member_search_states_reach() {
        let now = dt(2026, 7, 1);
        assert_eq!(
            no_membership_words(
                "Ana",
                Some(&reach(ms(&dt(2025, 1, 4)), 900, false)),
                Some(&now)
            ),
            "No join or leave events for Ana since Jan 4, 2025"
        );
        assert_eq!(
            no_membership_words(
                "Ana",
                Some(&reach(ms(&dt(2025, 1, 4)), 900, true)),
                Some(&now)
            ),
            "No join or leave events for Ana in readable history"
        );
        assert_eq!(
            no_membership_words("Ana", None, Some(&now)),
            "No join or leave events for Ana in loaded history"
        );
        // A name that looks like a placeholder stays as is.
        assert_eq!(
            no_membership_words("{day}", None, Some(&now)),
            "No join or leave events for {day} in loaded history"
        );
    }

    #[test]
    fn loading_line_follows_read() {
        let now = dt(2026, 7, 1);
        assert_eq!(loading_words(None, Some(&now)), "Searching…");
        assert_eq!(
            loading_words(Some(&reach(ms(&dt(2026, 5, 3)), 300, false)), Some(&now)),
            "Searching… back to May 3 · 300 events"
        );
    }
}
