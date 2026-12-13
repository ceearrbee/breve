//! Mark as Read and Mark as Unread for a buddy-list row. The row changes
//! immediately, and if the homeserver refuses, the earlier state is restored.

use super::super::row::RoomRow;
use super::super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct ReadState {
    pub(super) has_unread: bool,
    pub(super) unread_count: u32,
    pub(super) has_mention: bool,
    pub(super) marked_unread: bool,
}

impl ReadState {
    /// Under sliding sync your own read doesn't always emit a `Set`. The row changes at once.
    /// `unread` is the earlier state.
    pub(super) fn after_the_ask(self, unread: bool) -> Self {
        if unread {
            Self {
                has_unread: false,
                unread_count: 0,
                has_mention: false,
                marked_unread: false,
            }
        } else {
            Self {
                has_unread: true,
                marked_unread: true,
                ..self
            }
        }
    }
}

pub(super) fn read_state_of(room: &RoomObject) -> ReadState {
    ReadState {
        has_unread: room.has_unread(),
        unread_count: room.unread_count(),
        has_mention: room.has_mention(),
        marked_unread: room.is_marked_unread(),
    }
}

pub(super) fn show_read_state(room: &RoomObject, state: ReadState) {
    room.set_has_unread(state.has_unread);
    room.set_unread_count(state.unread_count);
    room.set_has_mention(state.has_mention);
    room.set_is_marked_unread(state.marked_unread);
}

/// Marks an `unread` room as read, otherwise sets the manual unread flag. The row changes
/// before the homeserver answers. A failure restores the earlier state.
pub(super) fn mark_room_read_state(row: &RoomRow, room: &RoomObject, unread: bool) {
    let Some(sdk_room) = room.room() else {
        return;
    };
    let held = read_state_of(room);
    show_read_state(room, held.after_the_ask(unread));
    let public = crate::settings::public_receipts_in(&room.room_id());
    let session = crate::matrix::current_session_generation();
    let (row, room) = (row.downgrade(), room.downgrade());
    glib::spawn_future_local(async move {
        let result = crate::support::runtime::spawn_tokio_try(async move {
            if unread {
                mark_read(&sdk_room, public).await
            } else {
                mark_unread(&sdk_room).await
            }
        })
        .await;
        // After a sign-out the room belongs to no list, and the toast to no one.
        if !crate::matrix::session_is(session) {
            return;
        }
        if let Err(error) = result {
            tracing::warn!(%error, "failed to update room read state");
            if let Some(room) = room.upgrade() {
                show_read_state(&room, held);
            }
            if let Some(row) = row.upgrade() {
                crate::support::widgets::toast_near(
                    &row,
                    &gettextrs::gettext("The read state didn't change"),
                );
            }
        }
    });
}
