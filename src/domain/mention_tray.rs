#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Day {
    Today,
    Yesterday,
    On(String),
}

pub(crate) fn day_of(now: &glib::DateTime, ts: &glib::DateTime) -> Day {
    let day = |at: &glib::DateTime| (at.year(), at.day_of_year());
    if day(now) == day(ts) {
        return Day::Today;
    }
    if now
        .add_days(-1)
        .is_ok_and(|yesterday| day(&yesterday) == day(ts))
    {
        return Day::Yesterday;
    }
    Day::On(crate::support::time::reach_day(now, ts))
}

/// Start index of each day in `times` (newest first), with its heading.
pub(crate) fn headings(now: &glib::DateTime, times: &[glib::DateTime]) -> Vec<(usize, Day)> {
    let mut out: Vec<(usize, Day)> = Vec::new();
    for (at, ts) in times.iter().enumerate() {
        let day = day_of(now, ts);
        if out.last().is_none_or(|(_, last)| *last != day) {
            out.push((at, day));
        }
    }
    out
}

/// Returns Pango markup with each case-insensitive match of `names` in bold.
pub(crate) fn highlight(text: &str, names: &[&str]) -> String {
    let names: Vec<(usize, String)> = names
        .iter()
        .filter(|name| !name.is_empty())
        .map(|name| (name.chars().count(), name.to_lowercase()))
        .collect();
    let mut out = String::new();
    let mut plain = String::new();
    let mut rest = text;
    'scan: while !rest.is_empty() {
        for (count, lower) in &names {
            let end = rest
                .char_indices()
                .nth(*count)
                .map_or(rest.len(), |(at, _)| at);
            let candidate = &rest[..end];
            if candidate.chars().count() == *count && candidate.to_lowercase() == *lower {
                out.push_str(&glib::markup_escape_text(&plain));
                plain.clear();
                out.push_str("<b>");
                out.push_str(&glib::markup_escape_text(candidate));
                out.push_str("</b>");
                rest = &rest[end..];
                continue 'scan;
            }
        }
        let mut chars = rest.chars();
        if let Some(next) = chars.next() {
            plain.push(next);
        }
        rest = chars.as_str();
    }
    out.push_str(&glib::markup_escape_text(&plain));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dt(y: i32, mo: i32, d: i32, h: i32) -> glib::DateTime {
        glib::DateTime::from_local(y, mo, d, h, 0, 0.0).expect("valid datetime")
    }

    #[test]
    fn day_is_today_yesterday_date() {
        let now = dt(2026, 7, 1, 9);
        assert_eq!(day_of(&now, &dt(2026, 7, 1, 0)), Day::Today);
        assert_eq!(day_of(&now, &dt(2026, 6, 30, 23)), Day::Yesterday);
        assert_eq!(
            day_of(&now, &dt(2026, 6, 29, 23)),
            Day::On("Jun 29".to_owned())
        );
        let new_year = dt(2026, 1, 1, 9);
        assert_eq!(day_of(&new_year, &dt(2025, 12, 31, 9)), Day::Yesterday);
        assert_eq!(
            day_of(&new_year, &dt(2025, 12, 30, 9)),
            Day::On("Dec 30, 2025".to_owned())
        );
    }

    #[test]
    fn heading_starts_where_day_changes() {
        let now = dt(2026, 7, 1, 9);
        let days = [
            dt(2026, 7, 1, 8),
            dt(2026, 7, 1, 7),
            dt(2026, 6, 30, 22),
            dt(2026, 6, 2, 22),
        ];
        let heads = headings(&now, &days);
        assert_eq!(
            heads,
            vec![
                (0, Day::Today),
                (2, Day::Yesterday),
                (3, Day::On("Jun 2".to_owned()))
            ]
        );
        assert!(headings(&now, &[]).is_empty());
    }

    #[test]
    fn mention_bolds_name_escapes_rest() {
        assert_eq!(
            highlight("hi <Ana> & ana!", &["Ana"]),
            "hi &lt;<b>Ana</b>&gt; &amp; <b>ana</b>!"
        );
        assert_eq!(highlight("a < b", &[]), "a &lt; b");
        assert_eq!(highlight("a < b", &[""]), "a &lt; b");
        assert_eq!(highlight("x <b> y", &["<b>"]), "x <b>&lt;b&gt;</b> y");
    }

    #[test]
    fn highlight_survives_lowercase_length_change() {
        // "İ" lowercases to two characters. The search must not split a character.
        let out = highlight("İstanbul ana", &["ana"]);
        assert!(out.ends_with("<b>ana</b>"), "{out}");
    }
}
