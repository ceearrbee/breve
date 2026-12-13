//! Pure rules of Search and History: scope, filters, date ranges, plan, order and status line.

use crate::domain::message_kind::Kind;
use crate::matrix::{SearchError, SearchOrder};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Scope {
    /// The homeserver: its search, or its history.
    #[default]
    AllHistory,
    ThisDevice,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Chip {
    Today,
    Week,
    Month,
    #[default]
    AnyTime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools)]
pub(crate) struct Kinds {
    pub messages: bool,
    pub media: bool,
    pub files: bool,
    pub links: bool,
    pub room_events: bool,
}

impl Default for Kinds {
    /// Every message, and no room event.
    fn default() -> Self {
        Self {
            messages: true,
            media: true,
            files: true,
            links: true,
            room_events: false,
        }
    }
}

impl Kinds {
    pub(crate) fn admits(self, kind: Kind) -> bool {
        match kind {
            Kind::Message => self.messages,
            Kind::Link => self.links,
            Kind::Media => self.media,
            Kind::File => self.files,
            Kind::RoomEvent => self.room_events,
        }
    }
}

/// A calendar date as the user picked it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[expect(
    clippy::struct_field_names,
    reason = "a date is a year, a month and a day"
)]
pub(crate) struct Day {
    pub year: i32,
    pub month: i32,
    pub day: i32,
}

impl Day {
    /// The day of `time` in its own time zone.
    pub(crate) fn of(time: &glib::DateTime) -> Self {
        Self {
            year: time.year(),
            month: time.month(),
            day: time.day_of_month(),
        }
    }

    // `None` outside GLib's calendar range.
    fn next(self) -> Option<Self> {
        let noon = glib::DateTime::from_utc(self.year, self.month, self.day, 12, 0, 0.0).ok()?;
        Some(Self::of(&noon.add_days(1).ok()?))
    }

    /// Unix ms timestamp of the first moment of the day in `zone`, also on a clock-change day.
    pub(crate) fn start_ms(self, zone: &glib::TimeZone) -> Option<u64> {
        let start = glib::DateTime::new(zone, self.year, self.month, self.day, 0, 0, 0.0).ok()?;
        u64::try_from(start.to_unix()).ok()?.checked_mul(1000)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Filters {
    /// Unix ms timestamp of the first moment that passes.
    pub from_ms: Option<u64>,
    /// The first moment that does not pass.
    pub until_ms: Option<u64>,
    /// The one user whose events pass.
    pub user_id: Option<String>,
    pub kinds: Kinds,
}

impl Filters {
    /// A room event about `subject` passes for that user too, whoever sent it.
    pub(crate) fn admits(
        &self,
        kind: Kind,
        sender: &str,
        subject: &str,
        timestamp_ms: u64,
    ) -> bool {
        self.kinds.admits(kind)
            && self
                .user_id
                .as_deref()
                .is_none_or(|user| user == sender || user == subject)
            && self.from_ms.is_none_or(|from| timestamp_ms >= from)
            && self.until_ms.is_none_or(|until| timestamp_ms < until)
    }

    /// True when any filter differs from the default. Clear Filters shows only then.
    pub(crate) fn is_set(&self) -> bool {
        *self != Self::default()
    }
}

/// Local midnight in the zone of `now`. The range of 7 days starts six days back, to count whole
/// days.
pub(crate) fn chip_start(chip: Chip, now: &glib::DateTime) -> Option<u64> {
    let back = match chip {
        Chip::Today => 0,
        Chip::Week => 6,
        Chip::Month => 29,
        Chip::AnyTime => return None,
    };
    let day = Day::of(&now.add_days(-back).ok()?);
    day.start_ms(&now.timezone())
}

/// Both ends are whole days in `zone`, and the end is the start of the day after `to`. A range in
/// the wrong order is swapped.
pub(crate) fn days_range(
    from: Option<Day>,
    to: Option<Day>,
    zone: &glib::TimeZone,
) -> (Option<u64>, Option<u64>) {
    let (from, to) = match (from, to) {
        (Some(a), Some(b)) if a > b => (Some(b), Some(a)),
        pair => pair,
    };
    (
        from.and_then(|day| day.start_ms(zone)),
        to.and_then(Day::next).and_then(|day| day.start_ms(zone)),
    )
}

/// Hours and minutes: "9:05" or "09:05". An empty text is the start of the day.
pub(crate) fn parse_time(text: &str) -> Option<(i32, i32)> {
    let text = text.trim();
    if text.is_empty() {
        return Some((0, 0));
    }
    let (hours, minutes) = text.split_once(':')?;
    if minutes.len() != 2 || hours.is_empty() || hours.len() > 2 {
        return None;
    }
    let (hours, minutes) = (hours.parse::<i32>().ok()?, minutes.parse::<i32>().ok()?);
    ((0..24).contains(&hours) && (0..60).contains(&minutes)).then_some((hours, minutes))
}

pub(crate) fn moment_ms(day: Day, time: (i32, i32), zone: &glib::TimeZone) -> Option<u64> {
    let moment =
        glib::DateTime::new(zone, day.year, day.month, day.day, time.0, time.1, 0.0).ok()?;
    u64::try_from(moment.to_unix()).ok()?.checked_mul(1000)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Plan {
    /// The homeserver's search, for a word.
    Search,
    /// The homeserver's history, with no word.
    Browse,
    Device,
    /// A word in an encrypted room, which the homeserver can't read.
    EncryptedWords,
}

pub(crate) fn plan(scope: Scope, has_word: bool, encrypted: bool) -> Plan {
    match (scope, has_word) {
        (Scope::ThisDevice, _) => Plan::Device,
        (Scope::AllHistory, false) => Plan::Browse,
        (Scope::AllHistory, true) if encrypted => Plan::EncryptedWords,
        (Scope::AllHistory, true) => Plan::Search,
    }
}

/// From the To date back to the From date. Only All history with no word loads by time.
pub(crate) fn browse_span(plan: Plan, filters: &Filters) -> Option<(Option<u64>, Option<u64>)> {
    (plan == Plan::Browse && (filters.from_ms.is_some() || filters.until_ms.is_some()))
        .then_some((filters.from_ms, filters.until_ms))
}

/// Best match ranks by a word. With no word the order is newest first.
pub(crate) fn effective_order(order: SearchOrder, has_word: bool) -> SearchOrder {
    if order == SearchOrder::BestMatch && !has_word {
        SearchOrder::Newest
    } else {
        order
    }
}

pub(crate) fn failure_text(error: &SearchError) -> String {
    if error.no_answer {
        return gettextrs::gettext("The homeserver didn't answer. Check your network connection.");
    }
    match error.code.as_deref() {
        Some("M_UNRECOGNIZED" | "M_NOT_FOUND") => {
            gettextrs::gettext("This homeserver doesn't support message search.")
        }
        Some("M_LIMIT_EXCEEDED") => {
            gettextrs::gettext("Too many requests to the homeserver. Try again in a minute.")
        }
        // A status page description is markup.
        Some(code) => gettextrs::gettext("The homeserver refused the search ({code}).")
            .replace("{code}", &glib::markup_escape_text(code)),
        None => gettextrs::gettext("The search failed."),
    }
}

/// A history load isn't a search. A missing endpoint doesn't mean "message search is unsupported".
pub(crate) fn browse_failure_text(error: &SearchError) -> String {
    if error.no_answer {
        return failure_text(error);
    }
    match error.code.as_deref() {
        Some("M_LIMIT_EXCEEDED") => failure_text(error),
        Some("M_FORBIDDEN") => {
            gettextrs::gettext("The homeserver doesn't let you read this room's history.")
        }
        Some("M_NOT_FOUND" | "M_UNRECOGNIZED") => {
            gettextrs::gettext("The homeserver couldn't find this room's history.")
        }
        Some(code) => {
            gettextrs::gettext("Couldn't load message history from the homeserver ({code}).")
                .replace("{code}", &glib::markup_escape_text(code))
        }
        None => gettextrs::gettext("The history didn't load."),
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Status {
    pub count: usize,
    /// More results are available from the homeserver or on the next page.
    pub more: bool,
    pub chip: Chip,
    pub custom_dates: bool,
    pub picked_user_name: Option<String>,
    pub scope: Scope,
    /// The homeserver couldn't reach the To date and the load started at the newest message.
    pub from_newest: bool,
    /// As worded by `reach::status_words`.
    pub reach: Option<String>,
}

/// For example "12 results · last 7 days · all history".
pub(crate) fn status_line(status: &Status) -> String {
    let mut parts = vec![if status.more {
        crate::support::i18n::ngettext("{n} result so far", "{n} results so far", status.count)
    } else {
        crate::support::i18n::ngettext("{n} result", "{n} results", status.count)
    }];
    if status.custom_dates {
        parts.push(gettextrs::gettext("in the dates you set"));
    } else {
        match status.chip {
            Chip::Today => parts.push(gettextrs::gettext("today")),
            Chip::Week => parts.push(gettextrs::gettext("last 7 days")),
            Chip::Month => parts.push(gettextrs::gettext("last 30 days")),
            Chip::AnyTime => {}
        }
    }
    if let Some(name) = &status.picked_user_name {
        parts.push(gettextrs::gettext("from {name}").replace("{name}", name));
    }
    parts.push(match status.scope {
        Scope::AllHistory => gettextrs::gettext("all history"),
        Scope::ThisDevice => gettextrs::gettext("this device"),
    });
    if let Some(reach) = &status.reach {
        parts.push(reach.clone());
    }
    let line = parts.join(" · ");
    if status.from_newest {
        let note = gettextrs::gettext(
            "This homeserver can't jump to an end date. Results start from the newest message.",
        );
        return format!("{line}\n{note}");
    }
    line
}

/// Shown instead of an empty list when more results exist and the filters removed every loaded row.
pub(crate) fn older_note(status: &Status) -> Option<String> {
    (status.count == 0 && status.more).then(|| {
        gettextrs::gettext(
            "No loaded messages match these filters. Select Show More Results to load older messages.",
        )
    })
}

/// `needle` is folded by [`crate::support::casefold::key`]. The ranges don't overlap, and each ends
/// at a character boundary.
pub(crate) fn match_ranges(text: &str, needle: &str) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    if needle.is_empty() {
        return ranges;
    }
    let mut at = 0;
    while at < text.len() {
        match match_len(&text[at..], needle) {
            Some(len) => {
                ranges.push((at, at + len));
                at += len;
            }
            None => at += text[at..].chars().next().map_or(1, char::len_utf8),
        }
    }
    ranges
}

// A match that ends inside the fold of one character extends to the whole character.
fn match_len(haystack: &str, needle: &str) -> Option<usize> {
    let mut wanted = needle.chars().peekable();
    for (at, c) in haystack.char_indices() {
        for folded in crate::support::casefold::fold_char(c) {
            match wanted.next() {
                Some(w) if w == folded => {}
                Some(_) => return None,
                None => break,
            }
        }
        if wanted.peek().is_none() {
            return Some(at + c.len_utf8());
        }
    }
    None
}

pub(crate) fn marked(text: &str, needle: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut last = 0;
    for (start, end) in match_ranges(text, needle) {
        out.push_str(&glib::markup_escape_text(&text[last..start]));
        out.push_str("<b><u>");
        out.push_str(&glib::markup_escape_text(&text[start..end]));
        out.push_str("</u></b>");
        last = end;
    }
    out.push_str(&glib::markup_escape_text(&text[last..]));
    out
}

/// `key_of` names the day of a time. Best match has no heading. Its days aren't in order.
pub(crate) fn starts_day(
    before: Option<u64>,
    timestamp_ms: u64,
    order: SearchOrder,
    key_of: impl Fn(u64) -> String,
) -> bool {
    order != SearchOrder::BestMatch
        && before.is_none_or(|before| key_of(before) != key_of(timestamp_ms))
}

#[cfg(test)]
mod tests;
