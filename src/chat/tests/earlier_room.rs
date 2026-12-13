//! Timeline of an upgraded room with the earlier room above it. A reset, a clear, a removal of the
//! start row or a failure of the earlier timeline ends the join.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::*;
use crate::chat::earlier_room::EarlierRoom;
use crate::matrix::TimelineCommand;
use crate::models::{ItemKind, TimelineItemObject};

fn row(kind: ItemKind, event_id: &str) -> TimelineItemObject {
    let item = item_of(kind);
    item.set_event_id(event_id);
    item
}

fn joined_above() -> (
    super::super::ChatView,
    tokio::sync::mpsc::UnboundedReceiver<TimelineCommand>,
    tokio::sync::mpsc::UnboundedReceiver<TimelineCommand>,
) {
    let (view, own) = view_with_command();
    let imp = view.imp();
    let earlier = imp.earlier.log.get().expect("an earlier log");
    for (kind, id) in [
        (ItemKind::Message, "$old1:example.org"),
        (ItemKind::UnreadDivider, ""),
        (ItemKind::Message, "$old2:example.org"),
    ] {
        let item = row(kind, id);
        item.set_earlier(true);
        earlier.model().append(&item);
    }
    let log = imp.log.get().expect("a log");
    log.model().append(&row(ItemKind::TimelineStart, ""));
    log.model()
        .append(&row(ItemKind::Message, "$new1:example.org"));
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    imp.earlier.command.replace(Some(tx));
    imp.earlier.state.set(EarlierRoom::Shown);
    view.after_log_updated(crate::models::BatchShape::full());
    (view, own, rx)
}

fn shown_ids(view: &super::super::ChatView) -> Vec<(ItemKind, String)> {
    let model = view.imp().timeline_list.model().expect("a model");
    crate::support::list_model::items::<TimelineItemObject>(&model)
        .map(|item| (item.kind(), item.event_id()))
        .collect()
}

#[test]
fn earlier_rows_no_read_marker() {
    skip_without_gtk!();
    let (view, _own, _earlier) = joined_above();
    assert_eq!(
        shown_ids(&view),
        [
            (ItemKind::Message, "$old1:example.org".to_owned()),
            (ItemKind::Message, "$old2:example.org".to_owned()),
            (ItemKind::TimelineStart, String::new()),
            (ItemKind::Message, "$new1:example.org".to_owned()),
        ]
    );
    assert!(view.loaded_event("$old2:example.org").is_some());
}

#[test]
fn older_request_pages_earlier_room() {
    skip_without_gtk!();
    let (view, mut own, mut earlier) = joined_above();
    view.request_older();
    assert!(matches!(earlier.try_recv(), Ok(TimelineCommand::Paginate)));
    assert!(own.try_recv().is_err(), "new room at start");
    assert!(!view.history_reached_start(), "more history remains");

    view.imp()
        .earlier
        .log
        .get()
        .expect("an earlier log")
        .model()
        .insert(0, &row(ItemKind::TimelineStart, ""));
    assert!(view.history_reached_start());
}

#[test]
fn single_room_pages_itself() {
    skip_without_gtk!();
    let (view, mut own) = view_with_command();
    view.request_older();
    assert!(matches!(own.try_recv(), Ok(TimelineCommand::Paginate)));
}

#[test]
fn dropped_log_resets_earlier_room() {
    skip_without_gtk!();
    let (view, _own, mut earlier) = joined_above();
    view.drop_log();
    let imp = view.imp();
    assert_eq!(imp.earlier.state.get(), EarlierRoom::Waiting);
    assert!(imp.earlier.command.borrow().is_none());
    assert!(imp.earlier.room.borrow().is_none());
    assert_eq!(imp.earlier.log.get().expect("an earlier log").len(), 0);
    assert!(earlier.try_recv().is_err());
}

fn start_row(view: &super::super::ChatView) -> Option<TimelineItemObject> {
    let log = view.imp().log.get().expect("a log");
    log.model()
        .item(0)
        .and_downcast::<TimelineItemObject>()
        .filter(|item| item.kind() == ItemKind::TimelineStart)
}

fn assert_no_earlier_room(view: &super::super::ChatView, state: EarlierRoom) {
    let imp = view.imp();
    assert_eq!(imp.earlier.state.get(), state);
    assert!(imp.earlier.command.borrow().is_none());
    assert_eq!(imp.earlier.log.get().expect("an earlier log").len(), 0);
    assert!(
        shown_ids(view)
            .iter()
            .all(|(_, id)| !id.starts_with("$old")),
        "no earlier row: {:?}",
        shown_ids(view)
    );
}

#[test]
fn timeline_clear_drops_earlier_rows() {
    use matrix_sdk_ui::eyeball_im::VectorDiff;
    skip_without_gtk!();
    let (view, _own, _earlier) = joined_above();
    view.apply_batch(vec![VectorDiff::Clear]);
    assert_no_earlier_room(&view, EarlierRoom::Waiting);
}

#[test]
fn start_removal_keeps_only_new_row() {
    use matrix_sdk_ui::eyeball_im::VectorDiff;
    skip_without_gtk!();
    let (view, _own, _earlier) = joined_above();
    view.apply_batch(vec![VectorDiff::Remove { index: 0 }]);
    assert_no_earlier_room(&view, EarlierRoom::Waiting);
    assert_eq!(
        shown_ids(&view),
        [(ItemKind::Message, "$new1:example.org".to_owned())]
    );
}

fn earlier_status(view: &super::super::ChatView, status: crate::matrix::TimelineStatus) {
    view.imp().log.get().expect("a log").set_divider(true);
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    view.watch_earlier_status(rx);
    tx.send(status).expect("the view listens");
    super::settle_until(|| view.imp().earlier.state.get() != EarlierRoom::Shown);
}

#[test]
fn failed_earlier_restores_start_button() {
    skip_without_gtk!();
    let (view, _own, _earlier) = joined_above();
    earlier_status(&view, crate::matrix::TimelineStatus::Failed);
    assert_no_earlier_room(&view, EarlierRoom::Refused);
    assert!(!start_row(&view).expect("a start row").upgrade_divider());
}

#[test]
fn earlier_restart_refuses_join() {
    skip_without_gtk!();
    let (view, _own, _earlier) = joined_above();
    earlier_status(&view, crate::matrix::TimelineStatus::Restarted);
    assert_no_earlier_room(&view, EarlierRoom::Refused);
    assert!(view.imp().earlier.room.borrow().is_none());
    assert!(!start_row(&view).expect("a start row").upgrade_divider());
}

fn two_room_events() -> Vec<std::sync::Arc<matrix_sdk_ui::timeline::TimelineItem>> {
    use crate::support::test_users::ALICE;
    use matrix_sdk_test::event_factory::EventFactory;

    glib::MainContext::new().block_on(crate::test_support::on_runtime(async move {
        let f = EventFactory::new();
        let (_server, _client, timeline) = crate::test_support::synced_timeline(false, |b| {
            b.add_timeline_event(f.custom_message_like_event().sender(*ALICE))
                .add_timeline_event(f.custom_message_like_event().sender(*ALICE))
        })
        .await;
        crate::test_support::items_with_events(&timeline, 2).await
    }))
}

#[test]
fn earlier_run_arrow_expands() {
    use matrix_sdk_ui::eyeball_im::VectorDiff;
    skip_without_gtk!();
    let (view, _own, _earlier) = joined_above();
    let log = view.imp().earlier.log.get().expect("an earlier log");
    log.clear();
    log.apply(vec![VectorDiff::Reset {
        values: two_room_events().into(),
    }]);
    view.after_log_updated(crate::models::BatchShape::full());
    let rows: Vec<TimelineItemObject> = (0..log.len())
        .filter_map(|i| log.model().item(i).and_downcast::<TimelineItemObject>())
        .filter(|item| item.kind() == ItemKind::Technical)
        .collect();
    assert_eq!(rows.len(), 2);
    assert!(rows[1].tech_collapsed(), "second event folds");
    let technical = |view: &super::super::ChatView| {
        shown_ids(view)
            .iter()
            .filter(|(kind, _)| *kind == ItemKind::Technical)
            .count()
    };
    assert_eq!(technical(&view), 1);

    view.handle_row_action(crate::chat::RowAction::ToggleRoomEvents(
        rows[0].unique_key().expect("a key"),
    ));
    assert!(!rows[1].tech_collapsed(), "the run expands");
    assert_eq!(technical(&view), 2);
}
