//! Alt+Up and Alt+Down open the conversation above or below the current one
//! in the buddy list. With Shift, they skip to the next unread conversation.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use crate::models::RoomObject;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Stop {
    pub(super) current: bool,
    pub(super) unread: bool,
}

/// Index of the row to open: the next one after the current row in direction `forward`.
/// `unread_only` skips read rows. With no current row, the first match from that end. No wrap.
pub(super) fn step(rows: &[Stop], forward: bool, unread_only: bool) -> Option<usize> {
    let current = rows.iter().position(|row| row.current);
    let fits = |index: &usize| !unread_only || rows[*index].unread;
    if forward {
        let start = current.map_or(0, |at| at + 1);
        (start..rows.len()).find(fits)
    } else {
        let end = current.unwrap_or(rows.len());
        (0..end).rev().find(fits)
    }
}

/// Like [`step`] over every row, but wraps at the ends. The only row, if current, isn't
/// reopened.
pub(super) fn cycle(rows: &[Stop], forward: bool) -> Option<usize> {
    let current = rows.iter().position(|row| row.current);
    step(rows, forward, false).or_else(|| {
        let other_end = if forward {
            0
        } else {
            rows.len().checked_sub(1)?
        };
        (!rows.is_empty() && Some(other_end) != current).then_some(other_end)
    })
}

impl super::RosterView {
    pub(crate) fn step_conversation(&self, forward: bool, unread_only: bool) {
        self.open_row(|rows| step(rows, forward, unread_only));
    }

    /// Ctrl+Tab with no tab strip: next row, wrapping at the ends.
    pub(crate) fn cycle_conversation(&self, forward: bool) {
        self.open_row(|rows| cycle(rows, forward));
    }

    fn open_row(&self, pick: impl Fn(&[Stop]) -> Option<usize>) {
        let Some(model) = self.imp().unified_list.model() else {
            return;
        };
        let rooms: Vec<RoomObject> = (0..model.n_items())
            .filter_map(|index| model.item(index))
            .filter_map(|item| match item.downcast::<gtk::TreeListRow>() {
                Ok(row) => row.item(),
                Err(item) => Some(item),
            })
            .filter_map(|item| item.downcast::<RoomObject>().ok())
            .collect();
        let rows: Vec<Stop> = rooms
            .iter()
            .map(|room| Stop {
                current: room.is_current(),
                unread: room.has_unread(),
            })
            .collect();
        let Some(index) = pick(&rows) else {
            return;
        };
        if let Some(callback) = self.imp().on_room_activated.borrow().as_ref() {
            callback(rooms[index].clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{cycle, step, Stop};

    const fn row(current: bool, unread: bool) -> Stop {
        Stop { current, unread }
    }

    #[test]
    fn cycle_wraps_never_reopens_current() {
        let last = [row(false, false), row(false, false), row(true, false)];
        assert_eq!(cycle(&last, true), Some(0));
        assert_eq!(cycle(&last, false), Some(1));
        let first = [row(true, false), row(false, false), row(false, false)];
        assert_eq!(cycle(&first, false), Some(2));
        assert_eq!(cycle(&[row(true, false)], true), None);
        assert_eq!(cycle(&[row(false, false)], true), Some(0));
        assert_eq!(cycle(&[], true), None);
    }

    #[test]
    fn step_moves_one_row() {
        let rows = [row(false, false), row(true, false), row(false, false)];
        assert_eq!(step(&rows, true, false), Some(2));
        assert_eq!(step(&rows, false, false), Some(0));
    }

    #[test]
    fn step_stops_at_list_ends() {
        let rows = [row(true, false), row(false, false)];
        assert_eq!(step(&rows, false, false), None);
        let rows = [row(false, false), row(true, false)];
        assert_eq!(step(&rows, true, false), None);
        assert_eq!(step(&[], true, false), None);
    }

    #[test]
    fn step_without_current_starts_edge() {
        let rows = [row(false, false), row(false, true), row(false, false)];
        assert_eq!(step(&rows, true, false), Some(0));
        assert_eq!(step(&rows, false, false), Some(2));
        assert_eq!(step(&rows, true, true), Some(1));
        assert_eq!(step(&rows, false, true), Some(1));
    }

    #[test]
    fn unread_step_skips_read_rows() {
        let rows = [
            row(false, true),
            row(false, false),
            row(true, true),
            row(false, false),
            row(false, true),
        ];
        assert_eq!(step(&rows, true, true), Some(4));
        assert_eq!(step(&rows, false, true), Some(0));
        let read = [row(false, false), row(true, false), row(false, false)];
        assert_eq!(step(&read, true, true), None);
    }
}
