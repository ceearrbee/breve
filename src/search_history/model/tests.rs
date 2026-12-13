use super::*;

// Summer time ends on 1 November 2026. A POSIX rule stands in for a tz database name. A
// database can change a place's rules (Alberta keeps summer time from 2026).
fn edmonton() -> glib::TimeZone {
    const RULE: &str = "MST7MDT,M3.2.0,M11.1.0";
    let zone =
        glib::TimeZone::from_identifier(Some(RULE)).expect("GLib 2.68 and later read a POSIX rule");
    assert_eq!(zone.identifier(), RULE);
    zone
}

// A UTC fallback would let the zone tests pass without testing the rule.
#[test]
fn posix_rule_makes_zone() {
    assert_eq!(edmonton().identifier(), "MST7MDT,M3.2.0,M11.1.0");
}

fn utc_ms(year: i32, month: i32, day: i32, hour: i32) -> u64 {
    let time = glib::DateTime::from_utc(year, month, day, hour, 0, 0.0).expect("a time");
    u64::try_from(time.to_unix()).expect("after 1970") * 1000
}

fn at(zone: &glib::TimeZone, year: i32, month: i32, day: i32, hour: i32) -> glib::DateTime {
    glib::DateTime::new(zone, year, month, day, hour, 0, 0.0).expect("a time")
}

#[test]
fn today_starts_at_local_midnight() {
    let zone = edmonton();
    let now = at(&zone, 2026, 11, 1, 15);
    // Midnight of 1 November is still summer time: UTC-6.
    assert_eq!(chip_start(Chip::Today, &now), Some(utc_ms(2026, 11, 1, 6)));
    let (from, until) = days_range(
        Some(Day {
            year: 2026,
            month: 11,
            day: 1,
        }),
        Some(Day {
            year: 2026,
            month: 11,
            day: 1,
        }),
        &zone,
    );
    assert_eq!(from, Some(utc_ms(2026, 11, 1, 6)));
    // The next midnight is winter time: UTC-7. The day has 25 hours.
    assert_eq!(until, Some(utc_ms(2026, 11, 2, 7)));
}

#[test]
fn week_starts_six_midnights_back() {
    let zone = edmonton();
    let now = at(&zone, 2026, 11, 3, 12);
    assert_eq!(chip_start(Chip::Week, &now), Some(utc_ms(2026, 10, 28, 6)));
    assert_eq!(chip_start(Chip::Month, &now), Some(utc_ms(2026, 10, 5, 6)));
    assert_eq!(chip_start(Chip::AnyTime, &now), None);
}

#[test]
fn day_boundary_is_local_midnight() {
    let zone = glib::TimeZone::utc();
    let now = at(&zone, 2026, 3, 4, 23);
    let today = chip_start(Chip::Today, &now).expect("a start");
    let filters = Filters {
        from_ms: Some(today),
        ..Filters::default()
    };
    assert!(filters.admits(
        Kind::Message,
        "@carol:example.org",
        "",
        utc_ms(2026, 3, 4, 0)
    ));
    assert!(!filters.admits(
        Kind::Message,
        "@carol:example.org",
        "",
        utc_ms(2026, 3, 4, 0) - 1
    ));
}

#[test]
fn reversed_range_turns_round() {
    let zone = glib::TimeZone::utc();
    let early = Day {
        year: 2026,
        month: 1,
        day: 2,
    };
    let late = Day {
        year: 2026,
        month: 1,
        day: 5,
    };
    assert_eq!(
        days_range(Some(late), Some(early), &zone),
        days_range(Some(early), Some(late), &zone)
    );
    assert_eq!(
        days_range(Some(early), Some(late), &zone),
        (Some(utc_ms(2026, 1, 2, 0)), Some(utc_ms(2026, 1, 6, 0)))
    );
    assert_eq!(days_range(None, None, &zone), (None, None));
    let eve = Day {
        year: 2026,
        month: 12,
        day: 31,
    };
    assert_eq!(
        days_range(None, Some(eve), &zone).1,
        Some(utc_ms(2027, 1, 1, 0))
    );
}

// A removal or ban names the user as its subject. The event passes whoever sent it.
#[test]
fn member_event_passes_any_sender() {
    let filters = Filters {
        user_id: Some("@alice:example.org".to_owned()),
        kinds: Kinds {
            room_events: true,
            ..Kinds::default()
        },
        ..Filters::default()
    };
    assert!(filters.admits(
        Kind::RoomEvent,
        "@alice:example.org",
        "@alice:example.org",
        1
    ));
    assert!(filters.admits(Kind::RoomEvent, "@mod:example.org", "@alice:example.org", 1));
    assert!(filters.admits(Kind::RoomEvent, "@alice:example.org", "@bob:example.org", 1));
    assert!(!filters.admits(Kind::RoomEvent, "@bob:example.org", "@bob:example.org", 1));
    assert!(!filters.admits(Kind::Message, "@bob:example.org", "", 1));
}

#[test]
fn filter_reads_kind_person_dates() {
    let filters = Filters {
        from_ms: Some(100),
        until_ms: Some(200),
        user_id: Some("@alice:example.org".to_owned()),
        kinds: Kinds::default(),
    };
    assert!(filters.admits(Kind::Message, "@alice:example.org", "", 100));
    assert!(
        !filters.admits(Kind::Message, "@alice:example.org", "", 200),
        "end excluded"
    );
    assert!(!filters.admits(Kind::Message, "@bob:example.org", "", 150));
    assert!(!filters.admits(Kind::RoomEvent, "@alice:example.org", "", 150));
    assert!(filters.is_set());
    assert!(!Filters::default().is_set());
    let none = Kinds {
        messages: false,
        media: false,
        files: false,
        links: false,
        room_events: false,
    };
    for kind in [Kind::Message, Kind::Link, Kind::Media, Kind::File] {
        assert!(Kinds::default().admits(kind), "{kind:?}");
        assert!(!none.admits(kind), "{kind:?}");
    }
}

#[test]
fn time_is_hours_and_minutes() {
    assert_eq!(parse_time("09:00"), Some((9, 0)));
    assert_eq!(parse_time(" 9:05 "), Some((9, 5)));
    assert_eq!(parse_time(""), Some((0, 0)), "empty time is midnight");
    assert_eq!(parse_time("23:59"), Some((23, 59)));
    for wrong in [
        "24:00", "12:60", "9", "9:5", "nine", "-1:00", "123:00", "12:5x",
    ] {
        assert_eq!(parse_time(wrong), None, "{wrong}");
    }
}

#[test]
fn moment_is_local_time() {
    let zone = edmonton();
    let day = Day {
        year: 2026,
        month: 10,
        day: 23,
    };
    assert_eq!(
        moment_ms(day, (9, 0), &zone),
        Some(utc_ms(2026, 10, 23, 15))
    );
}

// In an encrypted room the homeserver can't match a word, but the history browser still works.
#[test]
fn scope_asks_for_own_list() {
    assert_eq!(plan(Scope::ThisDevice, true, true), Plan::Device);
    assert_eq!(plan(Scope::ThisDevice, false, false), Plan::Device);
    assert_eq!(plan(Scope::AllHistory, false, true), Plan::Browse);
    assert_eq!(plan(Scope::AllHistory, true, true), Plan::EncryptedWords);
    assert_eq!(plan(Scope::AllHistory, true, false), Plan::Search);
}

#[test]
fn best_match_needs_word() {
    assert_eq!(
        effective_order(SearchOrder::BestMatch, false),
        SearchOrder::Newest
    );
    assert_eq!(
        effective_order(SearchOrder::BestMatch, true),
        SearchOrder::BestMatch
    );
    assert_eq!(
        effective_order(SearchOrder::Oldest, false),
        SearchOrder::Oldest
    );
}

#[test]
fn failure_states_its_reason() {
    let no_answer = SearchError {
        no_answer: true,
        code: None,
    };
    assert!(failure_text(&no_answer).contains("didn't answer"));
    let missing = SearchError {
        no_answer: false,
        code: Some("M_UNRECOGNIZED".to_owned()),
    };
    assert!(failure_text(&missing).contains("doesn't support message search"));
    let refused = SearchError {
        no_answer: false,
        code: Some("M_FORBIDDEN".to_owned()),
    };
    assert!(failure_text(&refused).contains("M_FORBIDDEN"));
    // A status page description is markup. A homeserver code is escaped as text.
    let hostile = SearchError {
        no_answer: false,
        code: Some("<a href=\"https://x\">M_X</a>".to_owned()),
    };
    assert!(failure_text(&hostile).contains("&lt;a href="));
}

#[test]
fn failed_history_has_own_words() {
    let error = |code: &str| SearchError {
        no_answer: false,
        code: Some(code.to_owned()),
    };
    for code in ["M_NOT_FOUND", "M_UNRECOGNIZED", "M_FORBIDDEN", "M_UNKNOWN"] {
        let text = browse_failure_text(&error(code));
        assert!(!text.contains("search"), "{code}: {text}");
    }
    assert!(browse_failure_text(&error("M_UNKNOWN")).contains("M_UNKNOWN"));
    assert!(browse_failure_text(&error("<b>")).contains("&lt;b&gt;"));
    let no_answer = SearchError {
        no_answer: true,
        code: None,
    };
    assert!(browse_failure_text(&no_answer).contains("didn't answer"));
    let unknown = SearchError {
        no_answer: false,
        code: None,
    };
    assert_eq!(browse_failure_text(&unknown), "The history didn't load.");
}

#[test]
fn status_line_count_filters_scope() {
    let status = Status {
        count: 12,
        chip: Chip::Week,
        ..Status::default()
    };
    assert_eq!(
        status_line(&status),
        "12 results · last 7 days · all history"
    );
    let one = Status {
        count: 1,
        picked_user_name: Some("Mira".to_owned()),
        scope: Scope::ThisDevice,
        ..Status::default()
    };
    assert_eq!(status_line(&one), "1 result · from Mira · this device");
    let more = Status {
        count: 50,
        more: true,
        custom_dates: true,
        chip: Chip::Today,
        ..Status::default()
    };
    assert_eq!(
        status_line(&more),
        "50 results so far · in the dates you set · all history"
    );
    let far = Status {
        count: 3,
        reach: Some("searched back to May 3 · 240 events".to_owned()),
        ..Status::default()
    };
    assert_eq!(
        status_line(&far),
        "3 results · all history · searched back to May 3 · 240 events"
    );
}

#[test]
fn match_found_ignoring_case() {
    assert_eq!(match_ranges("Beta and BETA", "beta"), [(0, 4), (9, 13)]);
    assert!(match_ranges("alpha", "beta").is_empty());
    assert!(match_ranges("alpha", "").is_empty());
    assert_eq!(match_ranges("aaa", "aa"), [(0, 2)], "no overlap");
}

// A letter whose lowercase form is longer, and a multi-byte letter, keep each range on a boundary.
#[test]
fn match_ends_on_character_boundary() {
    let text = "Straße İstanbul";
    for (start, end) in match_ranges(text, "straße") {
        assert!(text.is_char_boundary(start) && text.is_char_boundary(end));
    }
    assert_eq!(match_ranges(text, "straße"), [(0, 7)]);
    let ranges = match_ranges(text, "i");
    assert!(ranges
        .iter()
        .all(|(s, e)| text.is_char_boundary(*s) && text.is_char_boundary(*e)));
}

#[test]
fn mark_escapes_text() {
    assert_eq!(
        marked("a <b> beta", "beta"),
        "a &lt;b&gt; <b><u>beta</u></b>"
    );
    // A final sigma of the text matches a query in capitals.
    assert_eq!(
        marked("ο δρόμος", &crate::support::casefold::key("ΔΡΌΜΟΣ")),
        "ο <b><u>δρόμος</u></b>"
    );
    assert_eq!(marked("x & y", ""), "x &amp; y");
}

#[test]
fn day_heads_not_best_match() {
    let key = |ts: u64| format!("day-{}", ts / 100);
    assert!(starts_day(None, 250, SearchOrder::Newest, key));
    assert!(!starts_day(Some(250), 210, SearchOrder::Newest, key));
    assert!(starts_day(Some(210), 120, SearchOrder::Newest, key));
    assert!(starts_day(Some(120), 210, SearchOrder::Oldest, key));
    assert!(!starts_day(None, 250, SearchOrder::BestMatch, key));
    assert!(!starts_day(Some(120), 210, SearchOrder::BestMatch, key));
}

#[test]
fn local_midnight_starts_day() {
    let midnight = crate::test_support::local_midnight_after(1_772_582_400_000);
    let day = crate::support::time::day_key;
    assert!(starts_day(
        Some(midnight - 60_000),
        midnight,
        SearchOrder::Oldest,
        day
    ));
    assert!(!starts_day(
        Some(midnight),
        midnight + 60_000,
        SearchOrder::Oldest,
        day
    ));
}

#[test]
fn only_history_loads_by_dates() {
    let dated = Filters {
        from_ms: Some(100),
        until_ms: Some(200),
        ..Filters::default()
    };
    assert_eq!(
        browse_span(Plan::Browse, &dated),
        Some((Some(100), Some(200)))
    );
    let to_only = Filters {
        until_ms: Some(200),
        ..Filters::default()
    };
    assert_eq!(browse_span(Plan::Browse, &to_only), Some((None, Some(200))));
    assert_eq!(browse_span(Plan::Browse, &Filters::default()), None);
    for other in [Plan::Device, Plan::Search, Plan::EncryptedWords] {
        assert_eq!(browse_span(other, &dated), None);
    }
}

#[test]
fn newest_start_noted_in_status() {
    let status = Status {
        count: 3,
        from_newest: true,
        ..Status::default()
    };
    assert_eq!(
        status_line(&status),
        "3 results · all history\nThis homeserver can't jump to an end date. \
         Results start from the newest message."
    );
    assert!(!status_line(&Status::default()).contains('\n'));
}

#[test]
fn empty_with_more_shows_note() {
    let waiting = Status {
        count: 0,
        more: true,
        custom_dates: true,
        ..Status::default()
    };
    assert!(older_note(&waiting).is_some_and(|note| note.contains("Show More Results")));
    let rows = Status {
        count: 2,
        ..waiting.clone()
    };
    assert_eq!(older_note(&rows), None, "a row shows");
    let done = Status {
        more: false,
        ..waiting
    };
    assert_eq!(older_note(&done), None, "nothing more is waiting");
}
