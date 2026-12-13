//! "Jump to first unread" pill. Records the first unread message from the first batches. The "New
//! messages" divider moves once the room is read.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use crate::models::{ItemKind, RoomObject, TimelineItemObject};

// Longest wait for the batches of an open, after which a quiet room with no divider uses
// the fully-read marker.
const CAPTURE_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

/// Diff batches after an open that may carry the divider. If none does, the first unread message is
/// older than the loaded page, so it falls back to the fully-read marker.
pub(super) const CAPTURE_BATCHES: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Above,
    Visible,
    Below,
}

/// Event ID of the first message after the "New messages" divider in `items` (kind and ID,
/// in timeline order). `None` without a divider or a message after it.
pub(super) fn first_after_divider<'a>(
    items: impl IntoIterator<Item = (ItemKind, &'a str)>,
) -> Option<&'a str> {
    let mut seen_divider = false;
    for (kind, event_id) in items {
        if kind == ItemKind::UnreadDivider {
            seen_divider = true;
        } else if seen_divider && !event_id.is_empty() {
            return Some(event_id);
        }
    }
    None
}

/// Falls back to the fully-read marker once no batch is left to show the divider and none showed
/// it. The marker is the last message read, so the pill stops above the first unread.
pub(super) fn older_target(
    capture_left: u8,
    divider_seen: bool,
    fully_read: Option<&str>,
) -> Option<String> {
    (capture_left == 0 && !divider_seen)
        .then_some(fully_read)
        .flatten()
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

pub(super) fn place_of_bounds(top: f32, height: f32, view: f32) -> Place {
    if top + height <= 0.0 {
        Place::Above
    } else if top >= view {
        Place::Below
    } else {
        Place::Visible
    }
}

pub(super) fn place_of_index(index: u32, count: u32, value: f64, upper: f64) -> Place {
    if count == 0 || upper <= 0.0 {
        return Place::Visible;
    }
    if f64::from(index) / f64::from(count) < value / upper {
        Place::Above
    } else {
        Place::Below
    }
}

impl super::ChatView {
    pub(super) fn arm_unread_jump(&self, unread: bool) {
        let imp = self.imp();
        imp.read
            .arm_unread(if unread { CAPTURE_BATCHES } else { 0 });
        self.update_unread_jump();
    }

    /// Notes the open room's fully-read marker before a receipt moves it. Runs once this open's
    /// timeline adopts its command sender.
    pub(super) fn read_fully_read_marker(&self) {
        let Some(room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        let Some(command) = self.imp().command.borrow().clone() else {
            return;
        };
        let (reply, answer) = tokio::sync::oneshot::channel();
        if command
            .send(crate::matrix::TimelineCommand::FullyRead { reply })
            .is_err()
        {
            return;
        }
        let room_id = room.room_id().to_owned();
        let arm = self.imp().read.unread_arm.current();
        let same_room = move |view: &Self| {
            view.imp().read.unread_arm.is_current(arm)
                && view
                    .imp()
                    .room
                    .borrow()
                    .as_ref()
                    .and_then(RoomObject::room)
                    .is_some_and(|open| open.room_id() == room_id)
        };
        crate::support::widgets::on_tokio_ok(
            self,
            async move { answer.await.ok().flatten() },
            move |view, marker| {
                if !same_room(view) {
                    return;
                }
                view.imp().read.fully_read.replace(marker);
                view.adopt_older_unread();
                let weak = view.downgrade();
                glib::timeout_add_local_once(CAPTURE_WAIT, move || {
                    let Some(view) = weak.upgrade() else {
                        return;
                    };
                    if same_room(&view) {
                        view.imp().read.unread_capture.set(0);
                        view.adopt_older_unread();
                    }
                });
            },
        );
    }

    fn adopt_older_unread(&self) {
        let imp = self.imp();
        let target = older_target(
            imp.read.unread_capture.get(),
            imp.read.divider_seen.get(),
            imp.read.fully_read.borrow().as_deref(),
        );
        if let Some(target) = target {
            imp.read.adopt_older(target);
        }
        self.update_unread_jump();
    }

    pub(super) fn capture_first_unread(&self) {
        let imp = self.imp();
        if !imp.read.spend_capture() {
            return;
        }
        let Some(model) = imp.timeline_list.model() else {
            return;
        };
        let items: Vec<(ItemKind, String)> =
            crate::support::list_model::items::<TimelineItemObject>(&model)
                .map(|item| (item.kind(), item.event_id()))
                .collect();
        let found = first_after_divider(items.iter().map(|(k, id)| (*k, id.as_str())));
        if let Some(event_id) = found {
            imp.read.capture_found(event_id);
        }
        self.adopt_older_unread();
    }

    pub(super) fn update_unread_jump(&self) {
        let imp = self.imp();
        let target = imp.read.first_unread.borrow().clone();
        // A target that isn't in the timeline is older than the page.
        let place = target.as_deref().and_then(|id| {
            self.place_of_event(id)
                .or_else(|| (!self.in_log(id)).then_some(Place::Above))
        });
        if place == Some(Place::Visible) {
            imp.read.first_unread.replace(None);
        }
        let new_activity = imp.new_activity_revealer.reveals_child();
        imp.unread_jump_revealer
            .set_reveal_child(place == Some(Place::Above) && !new_activity);
    }

    pub(super) fn jump_to_first_unread(&self) {
        self.stop_walk();
        let target = self.imp().read.first_unread.take();
        // A collapsed run stays collapsed, and a row inside it goes to its leader.
        if let Some(event_id) = target {
            if !self.in_log(&event_id) {
                self.jump_to_event_walking(&event_id);
            } else if !self.scroll_to_shown(&event_id) {
                self.scroll_near_hidden(&event_id, false);
            }
        }
        self.imp().unread_jump_revealer.set_reveal_child(false);
    }

    fn in_log(&self, event_id: &str) -> bool {
        self.imp()
            .log
            .get()
            .is_some_and(|log| log.row_of(event_id).is_some())
    }

    fn place_of_event(&self, event_id: &str) -> Option<Place> {
        let imp = self.imp();
        let (index, _) = self.loaded_event_near(event_id, imp.read.first_unread_at.get())?;
        imp.read.first_unread_at.set(Some(index));
        let scrolled = imp.scrolled.get();
        if let Some(row) = realized_row(imp.timeline_list.upcast_ref(), event_id) {
            let bounds = row.compute_bounds(&scrolled)?;
            #[expect(clippy::cast_precision_loss, reason = "view height fits f32")]
            let view = scrolled.height() as f32;
            return Some(place_of_bounds(bounds.y(), bounds.height(), view));
        }
        let adj = scrolled.vadjustment();
        let count = imp.timeline_list.model().map_or(0, |m| m.n_items());
        Some(place_of_index(index, count, adj.value(), adj.upper()))
    }
}

// The realized row that shows `event_id`. A list builds only the rows near the view.
fn realized_row(widget: &gtk::Widget, event_id: &str) -> Option<gtk::Widget> {
    realized_rows(widget)
        .into_iter()
        .find(|row| {
            row.imp()
                .bound_item
                .borrow()
                .as_ref()
                .is_some_and(|item| item.has_event_id(event_id))
        })
        .map(Cast::upcast)
}

pub(super) fn realized_rows(widget: &gtk::Widget) -> Vec<super::row::ChatRow> {
    let mut rows = Vec::new();
    let mut child = widget.first_child();
    while let Some(current) = child {
        match current.downcast_ref::<super::row::ChatRow>() {
            Some(row) => rows.push(row.clone()),
            None => rows.extend(realized_rows(&current)),
        }
        child = current.next_sibling();
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    const MSG: ItemKind = ItemKind::Message;
    const DIV: ItemKind = ItemKind::UnreadDivider;

    #[test]
    fn first_after_divider_is_target() {
        let items = [(MSG, "$a"), (DIV, ""), (MSG, "$b"), (MSG, "$c")];
        assert_eq!(first_after_divider(items), Some("$b"));
    }

    #[test]
    fn row_without_event_skipped() {
        let items = [(DIV, ""), (ItemKind::DateDivider, ""), (MSG, "$b")];
        assert_eq!(first_after_divider(items), Some("$b"));
    }

    #[test]
    fn no_divider_means_no_target() {
        assert_eq!(first_after_divider([(MSG, "$a")]), None);
        assert_eq!(first_after_divider([(MSG, "$a"), (DIV, "")]), None);
        assert_eq!(first_after_divider(std::iter::empty()), None);
    }

    #[test]
    fn row_above_visible_or_below() {
        assert_eq!(place_of_bounds(-40.0, 30.0, 500.0), Place::Above);
        assert_eq!(place_of_bounds(-10.0, 30.0, 500.0), Place::Visible);
        assert_eq!(place_of_bounds(480.0, 30.0, 500.0), Place::Visible);
        assert_eq!(place_of_bounds(500.0, 30.0, 500.0), Place::Below);
    }

    #[test]
    fn unbuilt_row_placed_by_index() {
        assert_eq!(place_of_index(10, 200, 9_000.0, 10_000.0), Place::Above);
        assert_eq!(place_of_index(190, 200, 0.0, 10_000.0), Place::Below);
        assert_eq!(place_of_index(0, 0, 0.0, 0.0), Place::Visible);
    }

    #[test]
    fn marker_targets_dividerless_batches() {
        assert_eq!(
            older_target(0, false, Some("$read")).as_deref(),
            Some("$read")
        );
        assert_eq!(older_target(2, false, Some("$read")), None, "batches left");
        assert_eq!(older_target(0, true, Some("$read")), None, "divider seen");
        assert_eq!(older_target(0, false, None), None, "no marker");
        assert_eq!(older_target(0, false, Some("")), None, "an empty marker");
    }
}
