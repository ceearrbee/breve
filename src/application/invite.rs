//! Routes a request to open a room to a chat, a space page or an invite prompt. Notification
//! clicks, links and the directory all open by room ID, but an invite or a space isn't a chat.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Destination {
    Chat,
    Space,
    Invite,
}

/// An invite takes priority, including an invite to a space.
pub(super) fn destination(invited: bool, is_space: bool) -> Destination {
    if invited {
        Destination::Invite
    } else if is_space {
        Destination::Space
    } else {
        Destination::Chat
    }
}

pub(super) fn membership_of(state: matrix_sdk::RoomState) -> crate::domain::directory::Membership {
    use crate::domain::directory::Membership;
    match state {
        matrix_sdk::RoomState::Joined => Membership::Join,
        matrix_sdk::RoomState::Invited => Membership::Invite,
        matrix_sdk::RoomState::Knocked => Membership::Knock,
        matrix_sdk::RoomState::Left => Membership::Leave,
        matrix_sdk::RoomState::Banned => Membership::Ban,
    }
}

/// Left, banned and knock-pending rooms aren't conversations, though the SDK still lists them.
pub(super) fn openable(state: matrix_sdk::RoomState) -> bool {
    crate::domain::join_route::route(Some(membership_of(state)))
        == crate::domain::join_route::Route::Open
}

pub(super) fn invite_heading(inviter: Option<&str>, room: &str) -> String {
    match inviter {
        Some(name) => gettextrs::gettext("{name} invited you to {room}")
            .replace("{name}", name)
            .replace("{room}", room),
        None => gettextrs::gettext("You are invited to {room}").replace("{room}", room),
    }
}

impl MatrixClientApplication {
    /// Registers `app.open-new-room` (room ID plus the Create click's stamp). A later open wins,
    /// so neither the room nor the invite offer overrides the user's choice.
    pub(super) fn setup_open_new_room(&self) {
        let action = gio::SimpleAction::new(
            "open-new-room",
            Some(&*<(String, u64) as glib::variant::StaticVariantType>::static_variant_type()),
        );
        action.connect_activate(weak!(self as app, move |_, param| {
            let Some((room_id, stamp)) = param
                .and_then(glib::Variant::get::<(String, u64)>)
                .and_then(|(id, stamp)| Some((matrix_sdk::ruma::RoomId::parse(id).ok()?, stamp)))
            else {
                return;
            };
            crate::onboarding::checklist_card::record(
                crate::onboarding::checklist::Item::Conversation,
            );
            // Offer the invite dialog once the tab opens and the room type is known, but never
            // for a space or after a later open.
            let _ = app.open_room_after(
                &room_id,
                stamp,
                Some(Box::new(super::MatrixClientApplication::offer_first_invite)),
            );
        }));
        self.add_action(&action);
    }

    fn offer_first_invite(&self, room: &matrix_sdk::Room) {
        if room.is_space() {
            return;
        }
        let room_id = room.room_id();
        let chat = self.windows().into_iter().find(|window| {
            window
                .downcast_ref::<ChatWindow>()
                .and_then(ChatWindow::selected_room_id)
                .is_some_and(|id| id == room_id.as_str())
        });
        let Some(parent) = chat.or_else(|| self.roster_window().map(Cast::upcast)) else {
            return;
        };
        crate::dialogs::invite_users::present(&parent, room.clone());
    }

    pub(super) fn offer_invite(&self, room: matrix_sdk::Room) {
        if self.roster_window().is_none() {
            return;
        }
        self.present_roster();
        let session = crate::matrix::current_session_generation();
        let lookup = room.clone();
        crate::support::widgets::when_ready(
            self,
            crate::support::runtime::spawn_tokio(async move {
                crate::matrix::inviter_name(&lookup).await
            }),
            move |app, inviter| {
                app.present_invite(room, inviter.unwrap_or_default().as_deref(), session);
            },
        );
    }

    /// Asks to join or decline `room`. Returns `false` if the session of `session` has ended or
    /// the roster is gone.
    pub(super) fn present_invite(
        &self,
        room: matrix_sdk::Room,
        inviter: Option<&str>,
        session: u64,
    ) -> bool {
        if !crate::matrix::session_is(session) {
            return false;
        }
        let Some(window) = self.roster_window() else {
            return false;
        };
        let name = crate::matrix::room_label(&room);
        let dialog = crate::support::widgets::alert(
            Some(&invite_heading(inviter, &name)),
            Some(&gettextrs::gettext(
                "If you join, other members will see that you joined.",
            )),
            &[
                ("later", &gettextrs::gettext("Later")),
                ("decline", &gettextrs::gettext("Decline")),
                ("join", &gettextrs::gettext("Join")),
            ],
        );
        dialog.set_response_appearance("decline", adw::ResponseAppearance::Destructive);
        dialog.set_response_appearance("join", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("join"));
        let anchor = window.clone();
        dialog.connect_response(
            None,
            weak!(self as app, move |_, response| match response {
                "decline" => app.respond_to_invite(room.clone(), false, None),
                // Every join path shows the join sheet first.
                "join" => app.sheet_then_accept(&anchor, room.clone()),
                _ => {}
            }),
        );
        dialog.present(Some(&window));
        true
    }

    fn sheet_then_accept(&self, anchor: &impl IsA<gtk::Widget>, room: matrix_sdk::Room) {
        let held = room.clone();
        crate::dialogs::join_sheet::present_for_invite(
            anchor,
            &held,
            weak!(self as app, move |choices| app.respond_to_invite(
                room.clone(),
                true,
                Some(choices)
            )),
        );
    }

    fn respond_to_invite(
        &self,
        room: matrix_sdk::Room,
        accept: bool,
        choices: Option<crate::dialogs::join_sheet::Choices>,
    ) {
        let reply = crate::shell::invite::Reply::of_click(accept);
        let session = crate::matrix::current_session_generation();
        glib::spawn_future_local(weak!(self as app, async move {
            let result = crate::shell::invite::respond(room.clone(), reply).await;
            if !crate::matrix::session_is(session) {
                return;
            }
            if result.is_err() {
                if let Some(window) = app.roster_window() {
                    window.toast(&crate::shell::invite::failure(accept));
                }
                return;
            }
            if let Some(choices) = choices {
                crate::dialogs::join_sheet::apply_after_join(room, &choices);
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::{destination, invite_heading, openable, Destination};
    use matrix_sdk::RoomState;

    #[test]
    fn left_or_banned_room_not_openable() {
        assert!(openable(RoomState::Joined));
        assert!(openable(RoomState::Invited));
        assert!(!openable(RoomState::Left));
        assert!(!openable(RoomState::Banned));
    }

    #[test]
    fn each_room_gets_its_destination() {
        assert_eq!(destination(false, false), Destination::Chat);
        assert_eq!(destination(false, true), Destination::Space);
        assert_eq!(destination(true, false), Destination::Invite);
        assert_eq!(destination(true, true), Destination::Invite);
    }

    #[test]
    fn heading_names_inviter_when_known() {
        assert_eq!(
            invite_heading(Some("Bob"), "Lounge"),
            "Bob invited you to Lounge"
        );
        assert_eq!(invite_heading(None, "Lounge"), "You are invited to Lounge");
    }
}
