use crate::support::test_users::{ALICE, BOB};
use gtk::prelude::*;
use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk_test::async_test;
use matrix_sdk_test::event_factory::EventFactory;

use super::sdk::timeline_items_in;
use super::{ItemKind, RoomEventChoices, TimelineItemObject, TimelineLog};

// Collapsed as for a room that isn't open. Returns the log with its room event rows.
fn collapsed_log(
    items: Vec<std::sync::Arc<matrix_sdk_ui::timeline::TimelineItem>>,
    choices: RoomEventChoices,
) -> (TimelineLog, Vec<TimelineItemObject>) {
    let log = TimelineLog::new();
    log.apply(vec![matrix_sdk_ui::eyeball_im::VectorDiff::Reset {
        values: items.into(),
    }]);
    log.recompute_tech_groups(false, choices);
    let rows = (0..log.len())
        .filter_map(|i| log.model().item(i).and_downcast::<TimelineItemObject>())
        .filter(|o| o.kind() == ItemKind::Technical)
        .collect();
    (log, rows)
}

// A row whose line already shows, and an unknown event, expand nothing.
#[async_test]
async fn test_jump_expands_collapsed_run() {
    let items = Box::pin(timeline_items_in(false, |b| {
        let f = EventFactory::new();
        b.add_timeline_event(f.custom_message_like_event().sender(*ALICE))
            .add_timeline_event(f.custom_message_like_event().sender(*ALICE))
            .add_timeline_event(f.custom_message_like_event().sender(*ALICE))
    }))
    .await;
    let choices = RoomEventChoices::default();
    let (log, rows) = collapsed_log(items, choices);
    assert_eq!(rows.len(), 3);
    assert!(rows[2].tech_collapsed(), "the third row folds");
    assert!(!log.reveal_event("$unknown:example.org"));

    assert!(log.reveal_event(&rows[2].event_id()));
    log.recompute_tech_groups(false, choices);
    assert!(
        rows.iter().all(|row| !row.tech_collapsed()),
        "the run expands"
    );
    assert!(rows[0].tech_expanded() && !rows[0].tech_open());
    assert!(!log.reveal_event(&rows[2].event_id()), "nothing to expand");
    assert!(
        !log.reveal_event(&rows[0].event_id()),
        "expanded leader shows line"
    );

    log.toggle_run(&rows[0].unique_key().expect("a key"));
    log.recompute_tech_groups(false, choices);
    assert!(rows[2].tech_collapsed());
    log.recompute_tech_groups(true, choices);
    assert!(rows[0].tech_open(), "open room");
}

// The arrow still counts both rows of a user who joined twice.
#[async_test]
async fn test_run_counts_repeat_join_once() {
    let items = Box::pin(timeline_items_in(false, |b| {
        let f = EventFactory::new();
        b.add_timeline_event(f.member(*BOB).membership(MembershipState::Join))
            .add_timeline_event(f.member(*BOB).membership(MembershipState::Join))
    }))
    .await;
    let choices = RoomEventChoices {
        joins: true,
        ..RoomEventChoices::default()
    };
    let (_log, rows) = collapsed_log(items, choices);
    let leader = rows.first().expect("a room event");
    assert_eq!(leader.tech_group_count(), 2);
    assert_eq!(leader.tech_group_summary(), "1 person joined");
}

#[async_test]
async fn test_jump_to_leader_expands_run() {
    let items = Box::pin(timeline_items_in(false, |b| {
        let f = EventFactory::new();
        b.add_timeline_event(f.custom_message_like_event().sender(*ALICE))
            .add_timeline_event(f.custom_message_like_event().sender(*ALICE))
    }))
    .await;
    let choices = RoomEventChoices::default();
    let (log, rows) = collapsed_log(items, choices);
    let leader = rows.first().expect("a room event");
    assert!(leader.tech_group_count() > 0 && !leader.tech_expanded());

    assert!(log.reveal_event(&leader.event_id()));
    log.recompute_tech_groups(false, choices);
    assert!(leader.tech_expanded(), "leader expanded");
    assert!(!rows[1].tech_collapsed());
}

// A kind the filter hides is still in the store. A jump reports it loaded without paginating.
#[async_test]
async fn test_hidden_kind_loads_without_expanding() {
    let items = Box::pin(timeline_items_in(false, |b| {
        let f = EventFactory::new();
        b.add_timeline_event(f.member(*BOB).membership(MembershipState::Join))
            .add_timeline_event(f.member(*BOB).membership(MembershipState::Join))
    }))
    .await;
    let (log, rows) = collapsed_log(items, RoomEventChoices::default());
    let join = rows.first().expect("a room event");
    assert!(!log.reveal_event(&join.event_id()), "no run holds it");
    let (_, found) = log.row_of(&join.event_id()).expect("loaded");
    assert_eq!(found.kind(), ItemKind::Technical);
    assert!(log.row_of("$unknown:example.org").is_none());
}

// Hiding a leader's class leaves the run expanded. Each of its rows is an anchor.
#[async_test]
async fn test_expanded_run_survives_leader_hide() {
    let items = Box::pin(timeline_items_in(false, |b| {
        let f = EventFactory::new();
        b.add_timeline_event(f.member(*BOB).membership(MembershipState::Join))
            .add_timeline_event(f.custom_message_like_event().sender(*ALICE))
            .add_timeline_event(f.custom_message_like_event().sender(*ALICE))
    }))
    .await;
    let joins = RoomEventChoices {
        joins: true,
        ..RoomEventChoices::default()
    };
    let (log, rows) = collapsed_log(items, joins);
    assert_eq!(rows[0].tech_group_count(), 3, "one run of three");
    log.toggle_run(&rows[0].unique_key().expect("a key"));
    log.recompute_tech_groups(false, joins);
    assert!(
        rows.iter().all(|row| !row.tech_collapsed()),
        "the run expands"
    );

    log.recompute_tech_groups(false, RoomEventChoices::default());
    assert_eq!(rows[1].tech_group_count(), 2, "the remaining run");
    assert!(rows[1].tech_expanded(), "run stays expanded");
    assert!(!rows[2].tech_collapsed());
}

// A batch that starts below a room event still marks the long pause since the last message.
#[async_test]
async fn test_pause_mark_after_room_event() {
    // Local noon, so the hour after it never crosses a date divider.
    let noon = gtk::glib::DateTime::from_local(2023, 11, 14, 12, 0, 0.0).expect("a local time");
    let t = u64::try_from(noon.to_unix()).expect("after 1970") * 1000;
    let mut items = Box::pin(timeline_items_in(false, move |b| {
        let f = EventFactory::new();
        b.add_timeline_event(f.text_msg("one").sender(*BOB).server_ts(t))
            .add_timeline_event(
                f.member(*ALICE)
                    .membership(MembershipState::Join)
                    .server_ts(t + 60_000),
            )
            .add_timeline_event(f.text_msg("two").sender(*BOB).server_ts(t + 3_660_000))
    }))
    .await;
    // The SDK places dividers by its own zone lookup, which can disagree with GLib's.
    items.retain(|item| {
        !matches!(
            item.as_virtual(),
            Some(matrix_sdk_ui::timeline::VirtualTimelineItem::DateDivider(_))
        )
    });
    let gap_of_last = |log: &TimelineLog| {
        log.model()
            .item(log.len() - 1)
            .and_downcast::<TimelineItemObject>()
            .expect("a row")
            .gap_before()
    };
    let full = TimelineLog::new();
    full.apply(vec![matrix_sdk_ui::eyeball_im::VectorDiff::Reset {
        values: items.clone().into(),
    }]);
    let mut head = items;
    let last = head.pop().expect("the second message");
    let split = TimelineLog::new();
    split.apply(vec![matrix_sdk_ui::eyeball_im::VectorDiff::Reset {
        values: head.into(),
    }]);
    split.apply(vec![matrix_sdk_ui::eyeball_im::VectorDiff::PushBack {
        value: last,
    }]);
    assert!(!gap_of_last(&full).is_empty(), "pause marked");
    assert_eq!(gap_of_last(&split), gap_of_last(&full));
}
