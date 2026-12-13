//! The chat view: loading, scrolling, the pump, closing and cache repair.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::*;

#[test]
fn at_bottom_is_exact() {
    use crate::chat::timeline::at_bottom_value;

    assert!(at_bottom_value(900.0, 100.0, 1000.0));
    // Anything less isn't at the bottom. A tolerance would let a follow scroll stop with the
    // newest message partly out of view.
    assert!(!at_bottom_value(899.0, 100.0, 1000.0));
    assert!(!at_bottom_value(892.0, 100.0, 1000.0));
    // Content that fits: GTK keeps `upper` at the page size or more, with the value at 0.
    assert!(at_bottom_value(0.0, 400.0, 400.0));
    assert!(at_bottom_value(899.99999, 100.0, 1000.0));
}

// Each `upper` change during a scroll to the bottom gets one more push to the end, but
// must not start another scroll, which would loop on the main loop.
#[test]
fn own_scroll_pushes_to_end() {
    use crate::chat::timeline::{sticky_next, StickyAction};

    assert_eq!(sticky_next(true, false), StickyAction::PushToEnd);
    assert_eq!(sticky_next(true, true), StickyAction::Settle);
    assert_eq!(sticky_next(false, false), StickyAction::Settle);
    assert_eq!(sticky_next(false, true), StickyAction::Settle);
}

// A scroll that moves nothing emits no `value-changed`. The guard would stay set and
// the timeline would ignore every later growth.
#[test]
fn stalled_scroll_drops_guard() {
    use crate::chat::timeline::scroll_stalled;

    assert!(scroll_stalled(true, 1200.0, 1200.0), "nothing moved");
    assert!(scroll_stalled(true, 1200.0, 1200.2), "under a pixel");
    assert!(!scroll_stalled(true, 1200.0, 1400.0), "the scroll runs");
    assert!(!scroll_stalled(false, 1200.0, 1200.0), "the guard is down");
}

#[test]
fn media_keep_range_adds_margin() {
    use crate::chat::timeline::{media_keep_range, MEDIA_KEEP_MARGIN};

    let margin = MEDIA_KEEP_MARGIN;
    assert_eq!(media_keep_range(2000, 400, 420), 400 - margin..420 + margin);
    assert_eq!(media_keep_range(2000, 10, 20), 0..20 + margin);
    assert_eq!(media_keep_range(1000, 950, 990), 950 - margin..1000);
    assert_eq!(media_keep_range(100, 0, 99), 0..100);
}

// The sweep takes positions in the shown list, which a filter makes shorter than the
// timeline. A margin counted in timeline rows released visible images in a busy room.
#[test]
fn media_sweep_spares_filtered_images() {
    use crate::chat::timeline::media_keep_items;
    use crate::models::{ItemKind, TimelineItemObject, TimelineLog};

    skip_without_gtk!();
    let log = TimelineLog::new();
    let store = log.model();
    // One row in two is a room event that the filter hides.
    for index in 0..1000 {
        let item = item_of(if index % 2 == 0 {
            ItemKind::Message
        } else {
            ItemKind::Other
        });
        item.set_media_image(Some(gtk::gdk::Paintable::new_empty(4, 4)));
        store.append(&item);
    }
    let filter = gtk::CustomFilter::new(|object| {
        object
            .downcast_ref::<TimelineItemObject>()
            .is_some_and(|item| item.kind() != ItemKind::Other)
    });
    let shown = gtk::FilterListModel::new(Some(store), Some(filter));
    assert_eq!(shown.n_items(), 500);

    let keep = media_keep_items(shown.upcast_ref(), 480, 490).expect("a long list");
    let released = log.release_media_except(&keep);

    assert!(released > 0, "far rows released");
    let item_at = |position| {
        shown
            .item(position)
            .and_downcast::<TimelineItemObject>()
            .expect("a row")
    };
    for position in 480..490 {
        assert!(
            item_at(position).media_image().is_some(),
            "row {position} keeps picture"
        );
    }
    assert!(item_at(0).media_image().is_none(), "far row drops picture");
}

#[test]
fn batch_counts_pushed_back_rows() {
    use crate::chat::timeline::pushed_back;
    use matrix_sdk_ui::eyeball_im::VectorDiff;

    let diffs: Vec<VectorDiff<u8>> = vec![
        VectorDiff::PushBack { value: 1 },
        VectorDiff::Append {
            values: vec![2, 3, 4].into(),
        },
        VectorDiff::PushFront { value: 5 },
        VectorDiff::Set { index: 0, value: 6 },
        VectorDiff::Remove { index: 1 },
    ];
    assert_eq!(pushed_back(&diffs), 4);
    assert_eq!(pushed_back::<u8>(&[]), 0);
    assert_eq!(pushed_back(&[VectorDiff::PopBack::<u8>]), 0);
}

// A cache reset (a `Clear`, a `Reset`, or removals that delete the start marker) leaves less
// history, so the view requests older pages again. A plain append or edit doesn't.
#[test]
fn history_drop_returns_autofill_budget() {
    use crate::chat::pump::{clears_log, drops_history};
    use matrix_sdk_ui::eyeball_im::VectorDiff;

    assert!(clears_log(&[VectorDiff::Clear::<u8>]));
    assert!(clears_log(&[
        VectorDiff::PushBack { value: 1u8 },
        VectorDiff::Reset {
            values: vec![1u8].into()
        },
    ]));
    assert!(!clears_log(&[
        VectorDiff::PushBack { value: 1u8 },
        VectorDiff::Remove { index: 0 },
        VectorDiff::Truncate { length: 0 },
    ]));
    assert!(!clears_log::<u8>(&[]));

    assert!(drops_history(true, false, false));
    assert!(drops_history(true, true, true));
    assert!(drops_history(false, true, false), "marker drops history");
    assert!(!drops_history(false, true, true));
    assert!(!drops_history(false, false, false));
    assert!(!drops_history(false, false, true), "keeps history at start");
}

#[test]
fn only_visible_message_is_new() {
    use crate::chat::timeline::has_new_content;
    use crate::models::ItemKind;

    assert!(!has_new_content([]));
    assert!(!has_new_content([(ItemKind::Technical, false)]));
    assert!(!has_new_content([
        (ItemKind::DateDivider, true),
        (ItemKind::UnreadDivider, true),
        (ItemKind::TimelineStart, true),
        (ItemKind::Other, false),
    ]));
    assert!(has_new_content([
        (ItemKind::DateDivider, true),
        (ItemKind::Message, true),
    ]));
    assert!(has_new_content([(ItemKind::State, true)]));
    assert!(!has_new_content([(ItemKind::Message, false)]));
}

#[test]
fn media_sweep_skips_short_list() {
    use crate::chat::timeline::{media_keep_items, MEDIA_KEEP_MARGIN};

    skip_without_gtk!();
    let store = gtk::gio::ListStore::new::<crate::models::TimelineItemObject>();
    for _ in 0..MEDIA_KEEP_MARGIN * 2 {
        store.append(&item_of(crate::models::ItemKind::Message));
    }
    assert!(media_keep_items(store.upcast_ref(), 0, 10).is_none());
}

#[test]
fn pagination_needs_scroll_near_top() {
    use crate::chat::timeline::should_paginate;

    assert!(should_paginate(false, 10.0, 1000.0, 100.0));
    assert!(!should_paginate(true, 10.0, 1000.0, 100.0));
    assert!(!should_paginate(false, 500.0, 1000.0, 100.0));
    assert!(!should_paginate(false, 0.0, 100.0, 400.0));
}

#[test]
fn jump_target_clamps_at_zero() {
    assert!((crate::chat::timeline::jump_target(1000.0, 200.0) - 800.0).abs() < f64::EPSILON);
    assert!((crate::chat::timeline::jump_target(100.0, 200.0)).abs() < f64::EPSILON);
    assert!((crate::chat::timeline::jump_target(0.0, 0.0)).abs() < f64::EPSILON);
}

#[test]
fn pending_receipts_escalate_only() {
    use crate::chat::receipt::Queued;

    assert_eq!(Queued::Nothing.merge(false), Queued::Public);
    assert_eq!(Queued::Nothing.merge(true), Queued::FullyRead);
    assert_eq!(Queued::FullyRead.merge(false), Queued::FullyRead);
    assert_eq!(Queued::Public.merge(true), Queued::FullyRead);
    assert_eq!(Queued::Public.merge(false), Queued::Public);
}

// Screen reader text for a message that arrives at the bottom. An image with no caption
// gets no colon, and a sender with no name keeps the words.
#[test]
fn arrival_announces_sender_and_text() {
    use crate::chat::timeline::arrival_wording;

    assert_eq!(
        arrival_wording("Ada", "good morning", false),
        "Ada: good morning"
    );
    assert_eq!(arrival_wording("Ada", "   ", false), "Ada");
    assert_eq!(arrival_wording("", "good morning", false), "good morning");
    assert!(arrival_wording("  ", "", false).is_empty());
    assert_eq!(arrival_wording("  Ada  ", "  hello  ", false), "Ada: hello");
}

#[test]
fn action_arrival_announced_as_action() {
    use crate::chat::timeline::arrival_wording;

    assert_eq!(arrival_wording("Ada", "waves", true), "* Ada waves");
    assert_eq!(arrival_wording("  Ada  ", "  waves  ", true), "* Ada waves");
    assert_eq!(arrival_wording("", "waves", true), "waves");
    assert_eq!(arrival_wording("Ada", "  ", true), "* Ada");
    assert!(arrival_wording("  ", "", true).is_empty());
}

#[test]
fn refused_date_jump_retains_lookup() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let before = crate::support::generation::start_open();
    view.jump_to_date("2020-01-01");
    view.jump_to_date("not a date");
    assert!(crate::support::generation::is_latest_open(before));
}

#[test]
fn date_jump_retires_lookup() {
    skip_without_gtk!();
    let (_server, rooms) = mock_rooms(&["!jump:localhost"]);
    let view = crate::chat::ChatView::default();
    view.imp().room.replace(Some(rooms[0].clone()));
    let before = crate::support::generation::start_open();
    view.jump_to_date("not a date");
    assert!(crate::support::generation::is_latest_open(before));
    view.jump_to_date("2020-01-01");
    assert!(!crate::support::generation::is_latest_open(before));
}

#[test]
fn chat_view_starts_empty() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    assert_eq!(
        view.imp().stack.visible_child_name().as_deref(),
        Some("empty")
    );
}

// The composer shows on the "no-content" page too, and stays hidden while no room is open
// or the room loads.
#[test]
fn composer_visible_for_opened_room() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let composer = view.imp().composer_column.get();
    assert!(!composer.is_visible(), "no room");

    view.imp().stack.set_visible_child_name("loading");
    assert!(!composer.is_visible(), "loading");

    view.imp().opened.set(true);
    view.update_page();
    assert!(composer.is_visible(), "no-content");

    view.imp().load_failed.set(true);
    view.update_page();
    assert!(!composer.is_visible(), "load-failed");
}

#[test]
fn failed_timeline_shows_failed_page() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    view.imp().opened.set(true);
    view.update_page();
    assert_eq!(
        view.imp().stack.visible_child_name().as_deref(),
        Some("no-content")
    );

    view.imp().load_failed.set(true);
    view.update_page();
    assert_eq!(
        view.imp().stack.visible_child_name().as_deref(),
        Some("load-failed")
    );

    view.imp().load_failed.set(false);
    view.update_page();
    assert_eq!(
        view.imp().stack.visible_child_name().as_deref(),
        Some("no-content")
    );
}

// The empty page has no scroll to trigger pagination, so the view requests older history itself,
// within a budget.
#[test]
fn empty_room_asks_older_history() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let (sender, mut commands) = tokio::sync::mpsc::unbounded_channel();
    view.imp().command.replace(Some(sender));
    view.imp().opened.set(true);
    view.imp().scroll.autofill_budget.set(2);

    view.update_page();
    assert!(matches!(
        commands.try_recv(),
        Ok(crate::matrix::TimelineCommand::Paginate)
    ));
    view.update_page();
    view.update_page();
    assert!(commands.try_recv().is_ok());
    assert!(commands.try_recv().is_err(), "budget ends asks");
}

#[test]
fn opening_room_asks_no_history() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let (sender, mut commands) = tokio::sync::mpsc::unbounded_channel();
    view.imp().command.replace(Some(sender));
    view.imp().scroll.autofill_budget.set(2);

    view.update_page();
    assert!(commands.try_recv().is_err());
}

#[test]
fn empty_view_scroll_no_guard() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();

    view.scroll_to_bottom();
    crate::test_support::pump();
    assert!(!view.imp().scroll.auto_scrolling.get(), "guard disarmed");
}

// The view's scroll makes `GtkListView` move `upper` again, and reacting would spin the main loop.
#[test]
fn own_scroll_ignores_upper_changes() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let adj = view.imp().scrolled.vadjustment();
    adj.set_upper(4000.0);
    adj.set_page_size(500.0);
    view.set_sticky(true);

    view.imp().scroll.auto_scrolling.set(true);
    for upper in [3997.0, 3994.0, 3991.0] {
        adj.set_upper(upper);
    }
    assert!(
        view.imp().scroll.auto_scrolling.get(),
        "scroll still in flight"
    );
    assert!(view.is_pinned(), "sticky unchanged");
}

// The diff pump holds a weak reference. Dropping the last strong reference drops the view
// and closes the command channel.
#[test]
fn closing_view_stops_pump() {
    skip_without_gtk!();
    let (diff_tx, diff_rx) = tokio::sync::mpsc::unbounded_channel();
    let (command_tx, mut command_rx) = tokio::sync::mpsc::unbounded_channel();
    let (status_tx, status_rx) = tokio::sync::mpsc::unbounded_channel();

    let view = crate::chat::ChatView::default();
    let weak = view.downgrade();
    view.drive_timeline(async move { Ok((diff_rx, command_tx, status_rx)) });
    assert!(
        settle_until(|| view.imp().opened.get()),
        "timeline pump started"
    );

    drop(view);
    assert!(
        settle_until(|| weak.upgrade().is_none()),
        "diff pump releases view"
    );
    assert!(
        matches!(
            command_rx.try_recv(),
            Err(tokio::sync::mpsc::error::TryRecvError::Disconnected)
        ),
        "timeline task stopped"
    );
    drop((diff_tx, status_tx));
}

// The typing and send-error watchers must hold the view weakly, or it never reaches
// dispose and the `abort` that ends each loop never runs.
#[test]
fn closed_view_stops_its_watchers() {
    skip_without_gtk!();
    let (typing_tx, typing_rx) = tokio::sync::mpsc::unbounded_channel();
    let (errors_tx, errors_rx) = tokio::sync::mpsc::unbounded_channel();

    let view = crate::chat::ChatView::default();
    let weak = view.downgrade();
    view.drive_typing(async move { typing_rx });
    view.drive_send_errors(async move { errors_rx });
    // Let both loops reach their first await, where each holds its reference.
    assert!(
        settle_until(|| {
            typing_tx
                .send(vec![crate::matrix::Typist {
                    user_id: "@someone:example.org".to_owned(),
                    name: "someone".to_owned(),
                }])
                .is_ok()
        }),
        "typing watcher not started"
    );

    drop(view);
    assert!(
        settle_until(|| weak.upgrade().is_none()),
        "watcher releases view"
    );
    drop((typing_tx, errors_tx));
}

// A reset empties the list store and the previous pump must stop. Its diff indices are wrong
// for the new store, and an out-of-range insert corrupts `GtkListItemManager`. The
// generation stamp stops it.
#[test]
fn view_reset_retires_old_pump() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let before = view.imp().timeline_generation.current();

    view.shutdown();
    let after = view.imp().timeline_generation.current();
    assert_ne!(before, after, "reset retires pumps");

    view.shutdown();
    assert_ne!(after, view.imp().timeline_generation.current());
}

// A repair forgets the room and the open timeline reads a cache nothing writes. The view reopens
// once per conversation, so a store that stays broken doesn't loop.
#[test]
fn repaired_cache_reopens_conversation_once() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    assert!(!view.imp().cache_repaired.get());

    view.reopen_after_repair();
    assert!(view.imp().cache_repaired.get(), "first repair reopens");
    view.reopen_after_repair();
    assert!(view.imp().cache_repaired.get(), "repeat repair no-op");

    view.note_conversation("!other:example.org");
    assert!(
        !view.imp().cache_repaired.get(),
        "next conversation not repaired"
    );
}

// Three loads serve only the composer: `@` members, `#` rooms, and sticker and emoticon
// packs. An unmapped view defers them: a session restore opens every conversation.
#[test]
fn hidden_conversation_parks_composer_loads() {
    use crate::models::RoomObject;

    skip_without_gtk!();

    let view = crate::chat::ChatView::default();
    let room: RoomObject = glib::Object::builder()
        .property("display-name", "Design")
        .build();
    assert!(!view.is_mapped(), "background tab");

    view.start_composer_loads(&room);
    assert!(
        view.imp().composer.pending_loads.borrow().is_some(),
        "hidden conversation parks loads"
    );

    view.flush_pending_composer_loads();
    assert!(
        view.imp().composer.pending_loads.borrow().is_none(),
        "the flush keeps nothing"
    );

    view.flush_pending_composer_loads();
    assert!(view.imp().composer.pending_loads.borrow().is_none());

    view.start_composer_loads(&room);
    view.shutdown();
    assert!(
        view.imp().composer.pending_loads.borrow().is_none(),
        "closed view drops load"
    );
}

#[test]
fn loaded_event_found_with_hint() {
    skip_without_gtk!();
    let view = super::super::ChatView::default();
    let store = view.imp().log.get().expect("the log is built").model();
    for id in ["$a", "$b", "$c"] {
        let item = glib::Object::new::<crate::models::TimelineItemObject>();
        item.set_event_id(id);
        store.append(&item);
    }
    crate::test_support::pump();

    let found = |hint| view.loaded_event_near("$c", hint).map(|(at, _)| at);
    assert_eq!(found(None), Some(2), "a walk finds it");
    assert_eq!(found(Some(2)), Some(2), "the hint finds it");
    assert_eq!(found(Some(0)), Some(2), "stale hint found");
    assert_eq!(found(Some(9)), Some(2), "hint past end found");
    assert!(view.loaded_event_near("$z", Some(1)).is_none());
}

// The line width sets where text wraps, but the timeline still spans the pane.
#[test]
fn timeline_spans_pane() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    view.imp().stack.set_visible_child_name("chat");
    let window = gtk::Window::builder()
        .default_width(2400)
        .default_height(480)
        .child(&view)
        .build();
    window.present();
    assert!(crate::test_support::pump_until(|| view.width() > 0));
    crate::test_support::pump();
    let imp = view.imp();
    assert_eq!(
        imp.timeline_list.width(),
        view.width(),
        "log fills pane width"
    );
    for (name, widget) in [
        ("log", imp.timeline_list.upcast_ref::<gtk::Widget>()),
        ("composer", imp.composer_bar.upcast_ref()),
        ("new activity", imp.new_activity_revealer.upcast_ref()),
    ] {
        assert_eq!(widget.margin_end(), 0, "the {name} keeps an end margin");
    }
    assert_eq!(imp.jump_revealer.margin_end(), 12);
    window.destroy();
}

// The first open requests the encryption state on the tokio runtime. On the main loop the
// request had no reactor. The task panicked, the hook recorded a crash and the
// encryption tip never showed.
#[test]
fn first_open_encryption_on_tokio() {
    skip_without_gtk!();
    let context = glib::MainContext::new();
    let (server, room) = context.block_on(crate::test_support::on_runtime(async {
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        let room = crate::test_support::mock_plain_room(
            &server,
            matrix_sdk::ruma::room_id!("!tips:localhost"),
        )
        .await;
        (server, room)
    }));
    // A panic in a main-loop task doesn't fail the test by itself.
    let panicked = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let inherited = std::panic::take_hook();
    std::panic::set_hook(Box::new({
        let panicked = std::sync::Arc::clone(&panicked);
        move |_| panicked.store(true, std::sync::atomic::Ordering::SeqCst)
    }));
    let view = crate::chat::ChatView::default();
    view.show_first_room_tips(&crate::models::RoomObject::new(&room));
    for _ in 0..100 {
        crate::test_support::pump();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    std::panic::set_hook(inherited);
    drop(server);
    assert!(
        !panicked.load(std::sync::atomic::Ordering::SeqCst),
        "no panic in tips"
    );
}

// A row that grows after a jump, such as a loading image, must not pull the timeline back.
#[test]
fn jump_to_message_stops_follow() {
    skip_without_gtk!();
    let view = super::super::ChatView::default();
    let store = view.imp().log.get().expect("the log is built").model();
    for id in ["$a", "$b", "$c"] {
        let item = glib::Object::new::<crate::models::TimelineItemObject>();
        item.set_event_id(id);
        store.append(&item);
    }
    crate::test_support::pump();
    view.set_sticky(true);
    view.imp().scroll.auto_scrolling.set(true);

    assert!(view.scroll_to_event("$a", true));
    assert!(!view.is_pinned(), "jump unpins");
    assert!(!view.imp().scroll.auto_scrolling.get(), "no scroll armed");

    view.on_scroll_max_changed();
    assert!(!view.is_pinned(), "no refollow after growth");
}

// A hidden tab reads a stale adjustment that says "at the end", and a follow scrolls
// nothing. It must wait for the next map.
#[test]
fn hidden_follow_waits_for_map() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let adj = view.imp().scrolled.vadjustment();
    adj.set_upper(4000.0);
    adj.set_page_size(500.0);
    adj.set_value(3500.0);

    view.scroll_to_bottom();
    assert!(view.is_pinned());
    assert!(view.imp().scroll.follow.repin_on_map.get(), "repin on map");
    assert!(!view.imp().scroll.auto_scrolling.get(), "no guard set");
}

#[test]
fn hidden_move_leaves_view_pinned() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let adj = view.imp().scrolled.vadjustment();
    adj.set_upper(4000.0);
    adj.set_page_size(500.0);
    adj.set_value(3500.0);
    view.set_sticky(true);

    adj.set_upper(4400.0);
    adj.set_value(3600.0);
    assert!(view.is_pinned(), "stale place keeps pin");
}

#[test]
fn scroll_of_reader_releases_pin() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let adj = view.imp().scrolled.vadjustment();
    adj.set_upper(4000.0);
    adj.set_page_size(500.0);
    adj.set_value(3500.0);
    view.set_sticky(true);

    view.imp().scroll.follow.note_input();
    adj.set_upper(4100.0);
    adj.set_value(1200.0);
    assert!(!view.is_pinned());
}

#[test]
fn reset_removes_slow_history_pill() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let pill = view.imp().backfill_revealer.get();
    assert!(!pill.reveals_child());
    assert!(pill.parent().and_downcast::<gtk::Overlay>().is_some());
    assert!(!pill.can_target());
    view.note_backfill(true, false);
    assert!(!pill.reveals_child(), "fresh load: no pill");
    assert!(crate::test_support::pump_until(|| pill.reveals_child()));
    assert!(view
        .imp()
        .backfill_label
        .label()
        .starts_with("Getting earlier messages"));
    view.reset_backfill();
    assert!(!pill.reveals_child());
}

#[test]
fn history_pill_under_top_pill() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let pill = view.imp().backfill_revealer.get();
    view.note_backfill(true, false);
    assert!(crate::test_support::pump_until(|| pill.reveals_child()));
    let top = pill.margin_top();
    view.imp().new_activity_revealer.set_reveal_child(true);
    assert!(pill.margin_top() > top, "the pill moves under New Messages");
    view.imp().new_activity_revealer.set_reveal_child(false);
    assert_eq!(pill.margin_top(), top);
    view.reset_backfill();
}
