//! Message box note for a changed identity in an encrypted room, one user at a time.
//! The button asks first, then accepts or opens the profile. The link opens it to verify.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::ChatView;
use crate::domain::identity_change::ChangeList;
use crate::models::RoomObject;

impl ChatView {
    pub(super) fn watch_identity_changes(&self, room: matrix_sdk::Room) {
        self.imp()
            .notices
            .identity_changes
            .replace(ChangeList::default());
        self.show_identity_change();
        let weak = self.downgrade();
        let handle = glib::spawn_future_local(async move {
            let Ok(mut receiver) = crate::support::runtime::spawn_tokio(async move {
                crate::matrix::watch_identity_changes(room)
            })
            .await
            else {
                return;
            };
            while let Some(list) = receiver.recv().await {
                let Some(view) = weak.upgrade() else {
                    break;
                };
                view.imp().notices.identity_changes.replace(list);
                view.show_identity_change();
            }
        });
        super::imp::rewatch(&self.imp().notices.identity_watch, handle);
    }

    pub(super) fn show_identity_change(&self) {
        let imp = self.imp();
        let note = imp.identity_note.get();
        let first = imp.notices.shown_change(std::time::Instant::now());
        if let Some(change) = &first {
            note.set_icon_name(Some("security-medium-symbolic"));
            note.set_title(&change.title());
            note.set_button_label(Some(&change.button()));
            note.set_link_label(Some(&gettextrs::gettext("Open Profile")));
        }
        note.set_revealed(first.is_some());
    }

    pub(super) fn open_first_changed_profile(&self) {
        let first = self
            .imp()
            .notices
            .identity_changes
            .borrow()
            .first()
            .cloned();
        if let Some(change) = first {
            self.open_changed_profile(&change.user_id);
        }
    }

    /// Explains what the change can mean and offers the profile, to verify the user.
    pub(super) fn accept_identity_change(&self) {
        let changed_at = self.imp().notices.identity_changed_at.get();
        if !crate::domain::identity_change::click_is_safe(changed_at, std::time::Instant::now()) {
            return;
        }
        let Some(change) = self
            .imp()
            .notices
            .identity_changes
            .borrow()
            .first()
            .cloned()
        else {
            return;
        };
        let dialog = crate::support::widgets::alert(
            Some(&change.title()),
            Some(&change.consequence()),
            &[
                ("cancel", &gettextrs::gettext("Cancel")),
                ("profile", &gettextrs::gettext("Open Profile")),
                ("accept", &change.button()),
            ],
        );
        dialog.set_response_appearance("profile", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("cancel"));
        // Changing rooms while the question shows dismisses it.
        let stamp = self.imp().compose_generation.current();
        dialog.connect_response(
            None,
            weak!(self as view, move |_, response| {
                if !view.imp().compose_generation.is_current(stamp) {
                    return;
                }
                match response {
                    "accept" => view.apply_identity_change(change.clone()),
                    "profile" => view.open_changed_profile(&change.user_id),
                    _ => {}
                }
            }),
        );
        dialog.present(Some(self));
    }

    fn open_changed_profile(&self, user_id: &str) {
        let Some(room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        crate::new_conversation::present_profile(self, &room.client(), user_id, Some(room));
    }

    fn apply_identity_change(&self, change: crate::domain::identity_change::IdentityChange) {
        let Some(room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        let Ok(user_id) = matrix_sdk::ruma::OwnedUserId::try_from(change.user_id.as_str()) else {
            return;
        };
        let client = room.client();
        self.imp().identity_note.set_sensitive(false);
        crate::support::widgets::on_tokio_try(
            self,
            async move { crate::matrix::accept_identity_change(&client, &user_id, change.kind).await },
            move |view, result| {
                view.imp().identity_note.set_sensitive(true);
                match result {
                    Ok(()) => {
                        view.imp()
                            .notices
                            .identity_changes
                            .borrow_mut()
                            .remove(&change.user_id);
                        view.show_identity_change();
                    }
                    Err(error) => {
                        tracing::warn!(%error, "failed to accept new identity");
                        crate::support::widgets::toast_near(
                            view,
                            &gettextrs::gettext("Breve couldn't accept the new identity"),
                        );
                    }
                }
            },
        );
    }
}
