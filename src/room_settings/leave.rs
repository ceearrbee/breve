//! Leave the room or forget it, each after a confirmation. A homeserver refusal shows a toast.
//! Leaving goes through `shell::leave`.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::{RoomObject, RoomSettingsWindow};

impl RoomSettingsWindow {
    pub(super) fn forget(&self) {
        let Some((room, kind)) = self.imp().room.borrow().as_ref().and_then(|object| {
            object
                .room()
                .map(|room| (room, crate::shell::leave::LeaveKind::of(object)))
        }) else {
            return;
        };
        let words =
            crate::shell::leave::forget_words(kind, crate::matrix::must_leave_first(room.state()));
        crate::support::widgets::confirm(
            self,
            &words.heading,
            &words.body,
            &words.verb,
            weak!(self as settings, move || {
                let room = room.clone();
                settings.remove_the_room(
                    async move { crate::matrix::forget_room(&room).await },
                    gettextrs::gettext("Breve can't forget the room. Try again."),
                );
            }),
        );
    }

    pub(super) fn confirm_leave(&self) {
        let Some(room) = self.imp().room.borrow().clone() else {
            return;
        };
        let settings = self.downgrade();
        crate::shell::leave::confirm_then(self, &room, move || {
            if let Some(settings) = settings.upgrade() {
                gtk::prelude::GtkWindowExt::close(&settings);
            }
        });
    }

    // The tabs close even if this window closed during the request.
    fn remove_the_room<E>(
        &self,
        request: impl std::future::Future<Output = Result<(), E>> + Send + 'static,
        refusal: String,
    ) where
        E: std::fmt::Display + Send + 'static,
    {
        let room_id = self
            .imp()
            .room
            .borrow()
            .as_ref()
            .map(RoomObject::room_id)
            .unwrap_or_default();
        let sdk_room = self.imp().room.borrow().as_ref().and_then(RoomObject::room);
        let settings = self.downgrade();
        glib::spawn_future_local(async move {
            let result = crate::support::runtime::spawn_tokio(request)
                .await
                .map_err(|panicked| panicked.to_string())
                .and_then(|done| done.map_err(|error| error.to_string()));
            // If the leave worked but the forget failed, the tabs still close. A left room can't
            // send anything.
            let left = sdk_room.is_some_and(|room| !crate::matrix::must_leave_first(room.state()));
            if result.is_err() && left {
                crate::chat_window::close_room_tabs_everywhere(&room_id);
            }
            let settings = settings.upgrade();
            match result {
                Ok(()) => {
                    if let Some(settings) = &settings {
                        gtk::prelude::GtkWindowExt::close(settings);
                    }
                    crate::chat_window::close_room_tabs_everywhere(&room_id);
                }
                Err(error) => {
                    tracing::warn!(%error, "homeserver refused to remove room");
                    if let Some(settings) = settings {
                        settings
                            .imp()
                            .toasts
                            .add_toast(crate::support::widgets::plain_toast(&refusal));
                    }
                }
            }
        });
    }
}
