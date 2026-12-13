use super::*;

fn walk(view: &ChatView, event_id: &str, landing: Landing) -> u64 {
    walk_with_pages(view, event_id, landing, 5)
}

fn walk_with_pages(view: &ChatView, event_id: &str, landing: Landing, remaining: u8) -> u64 {
    let serial = view.imp().scroll.walk_serial.bump();
    view.imp().scroll.event_walk.replace(Some(Walk {
        event_id: event_id.to_owned(),
        landing,
        serial,
        stamp: crate::support::generation::latest_open(),
        remaining,
    }));
    serial
}

#[test]
fn walk_for_event_starts_once() {
    skip_without_gtk!();
    let (view, mut rx) = crate::chat::tests::view_with_command();
    let stamp = crate::support::generation::start_open();
    view.walk_back_to_event("$a:example.org".to_owned(), 5, Landing::Message, stamp);
    assert!(matches!(rx.try_recv(), Ok(TimelineCommand::Paginate)));
    let serial = view.imp().scroll.walk_serial.current();
    view.walk_back_to_event("$a:example.org".to_owned(), 5, Landing::Message, stamp);
    assert!(rx.try_recv().is_err(), "no second walk");
    assert_eq!(view.imp().scroll.walk_serial.current(), serial);
    view.walk_back_to_event("$b:example.org".to_owned(), 5, Landing::Message, stamp);
    assert_eq!(view.walking_to().as_deref(), Some("$b:example.org"));
    assert!(matches!(rx.try_recv(), Ok(TimelineCommand::Paginate)));
}

#[test]
fn second_walk_request_takes_landing() {
    skip_without_gtk!();
    let (view, _rx) = crate::chat::tests::view_with_command();
    let stamp = crate::support::generation::start_open();
    let landing = |view: &ChatView| {
        view.imp()
            .scroll
            .event_walk
            .borrow()
            .as_ref()
            .map(|walk| walk.landing.clone())
    };
    view.walk_back_to_event("$m:example.org".to_owned(), 5, Landing::Message, stamp);
    view.walk_back_to_event(
        "$m:example.org".to_owned(),
        5,
        Landing::Date("9 March".into()),
        stamp,
    );
    assert_eq!(landing(&view), Some(Landing::Date("9 March".to_owned())));
    let pin = crate::support::generation::start_open();
    view.walk_back_to_event("$m:example.org".to_owned(), 5, Landing::Message, pin);
    assert_eq!(landing(&view), Some(Landing::Message));
    let running = view
        .imp()
        .scroll
        .event_walk
        .borrow()
        .clone()
        .expect("a walk");
    assert_eq!(running.stamp, pin, "pin stamp");
}

#[test]
fn walk_budget_never_shrinks() {
    skip_without_gtk!();
    let (view, _rx) = crate::chat::tests::view_with_command();
    let stamp = crate::support::generation::start_open();
    let pages = |view: &ChatView| {
        view.imp()
            .scroll
            .event_walk
            .borrow()
            .as_ref()
            .map(|walk| walk.remaining)
    };
    view.walk_back_to_event(
        "$m:example.org".to_owned(),
        12,
        Landing::Date(String::new()),
        stamp,
    );
    assert_eq!(pages(&view), Some(11), "first step");
    view.walk_back_to_event("$m:example.org".to_owned(), 40, Landing::Message, stamp);
    assert_eq!(pages(&view), Some(40), "larger request");
    view.walk_back_to_event(
        "$m:example.org".to_owned(),
        12,
        Landing::Date(String::new()),
        stamp,
    );
    assert_eq!(pages(&view), Some(40), "smaller request");
}

#[test]
fn old_timeline_walk_stops() {
    skip_without_gtk!();
    let (view, _first) = crate::chat::tests::view_with_command();
    let walking = view.imp().timeline_generation.current();
    let serial = walk(&view, "$far:example.org", Landing::Message);
    // `drop_log` closes the first channel, so install a live one for the checks.
    view.drop_log();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    view.imp().command.replace(Some(tx));
    assert!(view.walking_to().is_none(), "the walk stayed");
    assert_ne!(view.imp().timeline_generation.current(), walking);
    // The old walk's step does nothing. A new walk to the same event, with no pages left,
    // stops with a notice and asks for no page either.
    let new = walk_with_pages(&view, "$far:example.org", Landing::Message, 0);

    view.walk_back_step(serial);
    view.walk_back_step(new);
    assert!(rx.try_recv().is_err(), "old walk silent");
}

#[test]
fn open_timeline_walk_asks_page() {
    skip_without_gtk!();
    let (view, mut rx) = crate::chat::tests::view_with_command();
    let serial = walk(&view, "$far:example.org", Landing::Message);
    view.walk_back_step(serial);
    assert!(matches!(rx.try_recv(), Ok(TimelineCommand::Paginate)));
}

#[test]
fn replaced_walk_stops_next_step() {
    skip_without_gtk!();
    let (view, mut rx) = crate::chat::tests::view_with_command();
    let old = walk(&view, "$old:example.org", Landing::Message);
    walk(&view, "$new:example.org", Landing::Message);
    view.walk_back_step(old);
    assert!(rx.try_recv().is_err(), "old walk silent");
    assert_eq!(
        view.walking_to().as_deref(),
        Some("$new:example.org"),
        "new walk kept"
    );
    let stamp = crate::support::generation::latest_open();
    view.walk_back_to_event(
        "$day:example.org".to_owned(),
        5,
        Landing::Date(String::new()),
        stamp,
    );
    assert_eq!(view.walking_to().as_deref(), Some("$day:example.org"));
    assert!(matches!(rx.try_recv(), Ok(TimelineCommand::Paginate)));
}

// The old step must not request a page or end the new walk with its own count.
#[test]
fn restarted_walk_replaces_old() {
    skip_without_gtk!();
    let (view, mut rx) = crate::chat::tests::view_with_command();
    let old = walk(&view, "$m:example.org", Landing::Message);
    view.stop_walk();
    let new = walk(&view, "$m:example.org", Landing::Message);
    view.walk_back_step(old);
    assert!(rx.try_recv().is_err(), "old walk silent");
    assert_eq!(
        view.walking_to().as_deref(),
        Some("$m:example.org"),
        "new walk kept"
    );
    view.walk_back_step(new);
    assert!(matches!(rx.try_recv(), Ok(TimelineCommand::Paginate)));
}

#[test]
fn new_open_abandons_pending_walk() {
    skip_without_gtk!();
    let (view, mut rx) = crate::chat::tests::view_with_command();
    crate::support::generation::start_open();
    let serial = walk(&view, "$far:example.org", Landing::Message);
    crate::support::generation::start_open();
    view.walk_back_step(serial);
    assert!(rx.try_recv().is_err(), "no page request");
    assert!(view.walking_to().is_none(), "the walk stayed");
}

#[test]
fn stale_date_answer_is_ignored() {
    skip_without_gtk!();
    let (view, _first) = crate::chat::tests::view_with_command();
    let event = || JumpResult::Event("$day:example.org".to_owned());
    let stamp = crate::support::generation::start_open();
    let generation = view.imp().timeline_generation.current();
    view.drop_log();
    // The drop closes the first channel, and the checks below need a live one.
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    view.imp().command.replace(Some(tx));
    assert!(!view.date_found(event(), String::new(), generation, stamp));

    let generation = view.imp().timeline_generation.current();
    crate::support::generation::start_open();
    assert!(!view.date_found(event(), String::new(), generation, stamp));
    assert!(view.walking_to().is_none());
    assert!(rx.try_recv().is_err(), "stale answer");

    let stamp = crate::support::generation::start_open();
    assert!(view.date_found(event(), String::new(), generation, stamp));
    assert_eq!(view.walking_to().as_deref(), Some("$day:example.org"));
}

#[test]
fn date_walk_settles_message_trip() {
    skip_without_gtk!();
    let (view, _rx) = crate::chat::tests::view_with_command();
    view.imp()
        .scroll
        .return_trip
        .borrow_mut()
        .start("$m:example.org", None);
    let stamp = crate::support::generation::start_open();
    view.walk_back_to_event("$m:example.org".to_owned(), 5, Landing::Message, stamp);
    view.walk_back_to_event(
        "$day:example.org".to_owned(),
        5,
        Landing::Date(String::new()),
        stamp,
    );
    let trip = view.imp().scroll.return_trip.borrow().clone();
    assert!(!trip.is_open() || trip.should_end(true), "trip can end");
    assert!(replaces_trip(
        &Landing::Message,
        &Landing::Date(String::new())
    ));
    assert!(!replaces_trip(
        &Landing::Place,
        &Landing::Date(String::new())
    ));
    assert!(!replaces_trip(&Landing::Message, &Landing::Message));
}

#[test]
fn reader_moves_cancel_walk() {
    skip_without_gtk!();
    let (view, mut rx) = crate::chat::tests::view_with_command();
    let moves: [fn(&crate::chat::ChatView); 4] = [
        |view| view.go_to_newest(),
        |view| view.go_back_to_place(),
        |view| view.jump_to_first_unread(),
        |view| view.animate_jump_to_latest(),
    ];
    for (at, reader_move) in moves.into_iter().enumerate() {
        let serial = walk(&view, "$old:example.org", Landing::Message);
        reader_move(&view);
        assert!(view.walking_to().is_none(), "move {at} kept the walk");
        view.walk_back_step(serial);
        assert!(rx.try_recv().is_err(), "move {at}: no page request");
    }
}

#[test]
fn return_or_quote_cancels_open() {
    skip_without_gtk!();
    let (view, _rx) = crate::chat::tests::view_with_command();
    let moves: [fn(&crate::chat::ChatView); 3] = [
        |view| view.go_to_newest(),
        |view| view.go_back_to_place(),
        |view| view.handle_row_action(crate::chat::RowAction::JumpToEvent("$q:example.org".into())),
    ];
    for (at, reader_move) in moves.into_iter().enumerate() {
        let pending = crate::support::generation::start_open();
        reader_move(&view);
        assert!(
            !crate::support::generation::is_latest_open(pending),
            "move {at}: open stale"
        );
    }
    let walk = view
        .imp()
        .scroll
        .event_walk
        .borrow()
        .clone()
        .expect("the quote walks");
    assert!(crate::support::generation::is_latest_open(walk.stamp));
}

#[test]
fn date_uses_locale_format() {
    let expected = glib::DateTime::from_local(2026, 3, 9, 0, 0, 0.0)
        .and_then(|time| time.format("%x"))
        .expect("a date")
        .to_string();
    assert_eq!(shown_date("2026-03-09"), expected);
    assert_eq!(shown_date("not a date"), "not a date");
    assert_eq!(shown_date("2026-13-40"), "2026-13-40");
}

#[test]
fn step_reports_hidden_kind() {
    assert_eq!(step_for(true, None, false), Step::Land);
    assert_eq!(step_for(true, Some(ItemKind::Technical), false), Step::Land);
    assert_eq!(
        step_for(false, Some(ItemKind::Technical), false),
        Step::Hidden(ItemKind::Technical)
    );
    assert_eq!(
        step_for(false, Some(ItemKind::Other), false),
        Step::Hidden(ItemKind::Other)
    );
    assert_eq!(step_for(false, None, false), Step::Walk);
}

#[test]
fn walk_stops_at_timeline_start() {
    assert_eq!(step_for(false, None, true), Step::Missing);
    assert_eq!(step_for(true, None, true), Step::Land);
    assert_eq!(
        step_for(false, Some(ItemKind::Technical), true),
        Step::Hidden(ItemKind::Technical)
    );
}

#[test]
fn hidden_row_says_why() {
    assert!(kind_hidden_notice(ItemKind::Technical).contains("Room Settings"));
    let other = kind_hidden_notice(ItemKind::Other);
    assert!(!other.contains("changed nothing") && !other.contains("Settings"));
}

#[test]
fn hidden_date_says_date() {
    let date = Landing::Date("9 March".to_owned());
    let notice = date.not_shown_notice(ItemKind::Technical);
    assert!(notice.contains("9 March") && !notice.contains("Room Settings"));
    assert!(Landing::Message
        .not_shown_notice(ItemKind::Technical)
        .contains("Room Settings"));
}

#[test]
fn only_explicit_jump_expands_leader() {
    assert!(Landing::Message.expands_leader());
    assert!(!Landing::Date(String::new()).expands_leader());
    assert!(!Landing::Place.expands_leader());
}

#[test]
fn hidden_row_lands_near_it() {
    let shown = [0, 3, 6];
    assert_eq!(landing_in(&shown, 4, Some(3), false), Some(1), "the leader");
    assert_eq!(landing_in(&shown, 4, None, false), Some(2), "the next row");
    assert_eq!(landing_in(&shown, 7, None, false), None, "no row after it");
    assert_eq!(landing_in(&shown, 4, None, true), Some(1), "the row before");
    assert_eq!(
        landing_in(&[5, 6], 2, None, true),
        Some(0),
        "no row before it"
    );
    assert_eq!(landing_in(&[], 2, None, true), None);
}

// The jump applies a parked filter answer first, and a row it hides stops the walk with no pill
// left.
#[test]
fn jump_uses_current_settings() {
    skip_without_gtk!();
    let (view, mut rx) = crate::chat::tests::view_with_command();
    let room: crate::models::RoomObject = glib::Object::new();
    view.imp().room.replace(Some(room));
    view.imp()
        .event_choices
        .set(crate::models::RoomEventChoices {
            joins: true,
            ..crate::models::RoomEventChoices::default()
        });
    let join: crate::models::TimelineItemObject = glib::Object::new();
    join.set_kind(ItemKind::Technical);
    join.set_room_event_class(1);
    join.set_event_id("$join:example.org");
    view.imp().log.get().expect("a log").model().append(&join);
    view.after_log_updated(crate::models::BatchShape::full());
    assert!(
        view.loaded_event("$join:example.org").is_some(),
        "join visible"
    );

    view.imp()
        .pending_updates
        .set(crate::settings::ChatUpdates {
            filter: true,
            rows: true,
            ..crate::settings::ChatUpdates::default()
        });
    view.imp()
        .scroll
        .return_trip
        .borrow_mut()
        .start("$join:example.org", None);
    let serial = walk(&view, "$join:example.org", Landing::Message);
    view.walk_back_step(serial);

    assert!(rx.try_recv().is_err(), "no page request");
    assert_eq!(
        view.hidden_kind("$join:example.org"),
        Some(ItemKind::Technical)
    );
    let left = view.imp().pending_updates.get();
    assert!(!left.filter, "the filter answer ran");
    assert!(left.rows, "rows wait for map");
    assert!(
        !view.imp().scroll.return_trip.borrow().is_open(),
        "the trip stayed"
    );
}

// `rows` are (event ID, kind, class).
fn view_with_rows(
    rows: &[(&str, ItemKind, u8)],
    joins: bool,
) -> (
    ChatView,
    tokio::sync::mpsc::UnboundedReceiver<TimelineCommand>,
) {
    let (view, rx) = crate::chat::tests::view_with_command();
    let room: crate::models::RoomObject = glib::Object::new();
    view.imp().room.replace(Some(room));
    view.imp()
        .event_choices
        .set(crate::models::RoomEventChoices {
            joins,
            ..crate::models::RoomEventChoices::default()
        });
    for (event_id, kind, class) in rows {
        let item: crate::models::TimelineItemObject = glib::Object::new();
        item.set_kind(*kind);
        item.set_room_event_class(*class);
        item.set_event_id(*event_id);
        view.imp().log.get().expect("a log").model().append(&item);
    }
    view.after_log_updated(crate::models::BatchShape::full());
    (view, rx)
}

#[test]
fn unread_pill_leaves_run_collapsed() {
    skip_without_gtk!();
    let rows = [
        ("$msg:example.org", ItemKind::Message, 0),
        ("$a:example.org", ItemKind::Technical, 1),
        ("$b:example.org", ItemKind::Technical, 1),
    ];
    let (view, _rx) = view_with_rows(&rows, true);
    assert!(
        view.loaded_event("$a:example.org").is_some(),
        "the leader shows"
    );
    assert!(
        view.loaded_event("$b:example.org").is_none(),
        "run starts collapsed"
    );
    view.imp()
        .read
        .first_unread
        .replace(Some("$b:example.org".to_owned()));
    view.set_sticky(true);
    view.jump_to_first_unread();
    assert!(
        view.loaded_event("$b:example.org").is_none(),
        "run stays collapsed"
    );
    assert!(!view.imp().scroll.stick_bottom.get(), "log stays put");
}

#[test]
fn hidden_place_lands_row_before() {
    skip_without_gtk!();
    let rows = [
        ("$msg:example.org", ItemKind::Message, 0),
        ("$join:example.org", ItemKind::Technical, 1),
    ];
    let (view, mut rx) = view_with_rows(&rows, true);
    assert!(
        view.loaded_event("$join:example.org").is_some(),
        "join visible"
    );
    view.imp()
        .pending_updates
        .set(crate::settings::ChatUpdates {
            filter: true,
            ..crate::settings::ChatUpdates::default()
        });
    view.imp()
        .event_choices
        .set(crate::models::RoomEventChoices::default());
    view.set_sticky(true);
    let serial = walk(&view, "$join:example.org", Landing::Place);
    view.walk_back_step(serial);
    assert!(rx.try_recv().is_err(), "no page request");
    assert!(
        view.loaded_event("$join:example.org").is_none(),
        "the join shows"
    );
    assert!(!view.imp().scroll.stick_bottom.get(), "log stays put");
}

#[test]
fn hidden_target_ends_without_paging() {
    skip_without_gtk!();
    let (view, mut rx) = crate::chat::tests::view_with_command();
    let join: crate::models::TimelineItemObject = glib::Object::new();
    join.set_kind(ItemKind::Technical);
    join.set_room_event_class(1);
    join.set_event_id("$join:example.org");
    view.imp().log.get().expect("a log").model().append(&join);
    assert_eq!(
        view.hidden_kind("$join:example.org"),
        Some(ItemKind::Technical)
    );
    assert_eq!(view.hidden_kind("$far:example.org"), None, "not loaded");

    let serial = walk(&view, "$join:example.org", Landing::Message);
    view.walk_back_step(serial);
    assert!(rx.try_recv().is_err(), "no page request");
    assert!(view.walking_to().is_none(), "walk ended");
}

#[test]
fn start_row_ends_walk() {
    skip_without_gtk!();
    let (view, mut rx) = crate::chat::tests::view_with_command();
    let model = view.imp().log.get().expect("a log").model();
    let start: crate::models::TimelineItemObject = glib::Object::new();
    start.set_kind(ItemKind::TimelineStart);
    model.append(&start);
    let message: crate::models::TimelineItemObject = glib::Object::new();
    message.set_event_id("$here:example.org");
    model.append(&message);

    let serial = walk(&view, "$gone:example.org", Landing::Message);
    view.walk_back_step(serial);
    assert!(rx.try_recv().is_err(), "no page request");
    assert!(view.walking_to().is_none(), "walk ended");
}

#[test]
fn landing_says_what_ended_short() {
    assert!(Landing::Message.not_found().contains("find"));
    assert!(Landing::Date(String::new()).not_found().contains("date"));
    assert!(Landing::Date(String::new()).too_old().contains("date"));
    assert!(Landing::Message.too_old().contains("message"));
    assert!(Landing::Place.too_old().contains("message"));
}
