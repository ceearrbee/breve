//! `/forget`: confirm, send the request, then close the room's tabs.

use adw::subclass::prelude::*;

use super::ChatView;
use crate::models::RoomObject;

impl ChatView {
    /// Closes the room's tabs in every window, even if this view closed during the request.
    pub(super) fn confirm_forget(&self, room_obj: &RoomObject) {
        let room_obj = room_obj.clone();
        let toasts = self.imp().toasts.get();
        let must_leave = room_obj
            .room()
            .is_some_and(|room| crate::matrix::must_leave_first(room.state()));
        let words = crate::shell::leave::forget_words(
            crate::shell::leave::LeaveKind::of(&room_obj),
            must_leave,
        );
        crate::support::widgets::confirm(
            self,
            &words.heading,
            &words.body,
            &words.verb,
            move || {
                let Some(room) = room_obj.room() else {
                    return;
                };
                let room_id = room_obj.room_id();
                let (client, kept) = (room.client(), room.clone());
                let toasts = toasts.clone();
                glib::spawn_future_local(async move {
                    let outcome = crate::support::runtime::spawn_tokio_try(async move {
                        super::commands::forget(room, client).await
                    })
                    .await;
                    // A successful leave followed by a failed forget still closes the tabs;
                    // a left room can't send anything.
                    if outcome.is_ok() || !crate::matrix::must_leave_first(kept.state()) {
                        crate::chat_window::close_room_tabs_everywhere(&room_id);
                    }
                    if let Err(reason) = outcome {
                        tracing::warn!("homeserver refused to forget room");
                        toasts.add_toast(crate::support::widgets::plain_toast(&reason));
                    }
                });
            },
        );
    }
}
