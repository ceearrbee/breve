//! Actions of the selected room.
//! A room that a ban list names asks before joining.

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::ruma::{OwnedRoomOrAliasId, OwnedServerName};

use super::RoomDirectoryDialog;
use crate::domain::directory::join_action::Primary;

#[derive(Debug, Clone)]
enum Send {
    Join(OwnedRoomOrAliasId, Vec<OwnedServerName>),
    Knock(OwnedRoomOrAliasId, Vec<OwnedServerName>),
}

/// The join that waits for the ban list scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Waiting {
    Primary,
    OldRoom,
}

impl RoomDirectoryDialog {
    pub(crate) fn run_primary(&self) {
        let Some((data, plan)) = self.plan() else {
            return;
        };
        if !plan.primary.enabled() || data.busy {
            return;
        }
        if plan.primary != Primary::Open && !self.lists_scanned(Waiting::Primary) {
            return;
        }
        let send = match &plan.primary {
            Primary::Open => {
                crate::application::open_room_now_from(self, data.room.room_id.as_str());
                gtk::prelude::GtkWindowExt::close(self);
                return;
            }
            Primary::GoToNewRoom(new_room) => {
                let joined = self.imp().known.borrow().joined.contains(new_room);
                if joined {
                    crate::application::open_room_now_from(self, new_room);
                    gtk::prelude::GtkWindowExt::close(self);
                    return;
                }
                let Ok(target) = OwnedRoomOrAliasId::try_from(new_room.as_str()) else {
                    return;
                };
                Send::Join(target, data.via)
            }
            Primary::AskToJoin => Send::Knock(data.target.clone(), data.via),
            _ => Send::Join(data.target.clone(), data.via),
        };
        self.sheet_then(send, plan.confirm_first);
    }

    // Shows the sheet before a join, on every join path. A ban list asks once more after it.
    fn sheet_then(&self, send: Send, confirm_first: bool) {
        let (Some(client), Some(data)) = (self.client(), self.data()) else {
            return;
        };
        let (target, via, ask) = match &send {
            Send::Join(target, via) => (target.clone(), via.clone(), false),
            Send::Knock(target, via) => (target.clone(), via.clone(), true),
        };
        let sheet = crate::dialogs::join_sheet::Target {
            room_or_alias_id: target,
            via,
            name: data.room.display_name,
            ask,
        };
        crate::dialogs::join_sheet::present(
            self,
            client,
            sheet,
            glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                // The choices go with this join alone. A second sheet can't take them.
                move |choices| {
                    let send = send.clone();
                    if confirm_first {
                        dialog.confirm_then(send, choices);
                    } else {
                        dialog.send(send, choices);
                    }
                }
            ),
        );
    }

    pub(crate) fn join_old_room(&self) {
        let Some((data, plan)) = self.plan() else {
            return;
        };
        if data.busy || !self.lists_scanned(Waiting::OldRoom) {
            return;
        }
        let send = Send::Join(data.target.clone(), data.via);
        self.sheet_then(send, plan.confirm_first);
    }

    /// True when the ban list scan is done. Otherwise `waiting` resumes after the scan, which runs
    /// for this selection, and this returns false. A list can name the room.
    pub(super) fn lists_scanned(&self, waiting: Waiting) -> bool {
        if self.imp().known.borrow().snapshot.is_some() {
            return true;
        }
        if self.imp().scan_stopped.replace(false) {
            self.scan_ban_lists();
        }
        self.imp()
            .pending_join
            .set(Some((self.current_details(), waiting)));
        self.toast(&gettextrs::gettext("Checking your ban lists…"));
        false
    }

    /// Runs the join that waited for the scan, if its selection still shows.
    pub(super) fn resume_after_scan(&self) {
        match self.imp().pending_join.take() {
            Some((details, waiting)) if details == self.current_details() => match waiting {
                Waiting::Primary => self.run_primary(),
                Waiting::OldRoom => self.join_old_room(),
            },
            _ => {}
        }
    }

    fn confirm_then(&self, send: Send, choices: crate::dialogs::join_sheet::Choices) {
        let name = self
            .data()
            .map(|data| data.room.display_name)
            .unwrap_or_default();
        let ask = adw::AlertDialog::builder()
            .heading(gettextrs::gettext("Listed on a Ban List"))
            .body(
                gettextrs::gettext(
                    "A ban list that you joined names {room}. Its moderators think the room contains spam or abuse.",
                )
                .replace("{room}", &name),
            )
            .default_response("cancel")
            .close_response("cancel")
            .build();
        ask.add_responses(&[
            ("cancel", &gettextrs::gettext("Cancel")),
            ("join", &gettextrs::gettext("Continue Anyway")),
        ]);
        ask.set_response_appearance("join", adw::ResponseAppearance::Destructive);
        ask.connect_response(
            None,
            weak!(self as dialog, move |_, response| {
                if response == "join" {
                    dialog.send(send.clone(), choices.clone());
                }
            }),
        );
        crate::support::dialog::close_on_ctrl_w(&ask);
        ask.present(Some(self));
    }

    fn send(&self, send: Send, choices: crate::dialogs::join_sheet::Choices) {
        let Some(client) = self.client() else {
            return;
        };
        let generation = self.current_details();
        if !self.update(generation, |data| {
            data.busy = true;
            data.failure = None;
        }) {
            return;
        }
        self.rerender(super::details::Section::after(super::details::Cause::Join));
        let stamp = crate::support::generation::start_open();
        let knock = matches!(send, Send::Knock(..));
        let is_space = self.data().is_some_and(|data| data.room.is_space);
        // The room of this join, before the selection can change.
        let asked_room = self.data().map(|data| data.room.room_id.to_string());
        let held_client = client.clone();
        let reason = choices.reason.clone();
        crate::support::widgets::on_tokio_try(
            self,
            async move {
                match send {
                    Send::Join(target, via) => {
                        crate::matrix::join_public_room(&client, &target, &via)
                            .await
                            .map(Some)
                    }
                    Send::Knock(target, via) => {
                        crate::matrix::knock_public_room(&client, &target, via, reason)
                            .await
                            .map(|_| None)
                    }
                }
            },
            move |dialog, result| match result {
                Ok(Some(room_id)) => {
                    crate::application::open_room_when_done(room_id.as_str(), stamp);
                    if let Some(room) = held_client.get_room(&room_id) {
                        crate::dialogs::join_sheet::apply_after_join(room, &choices);
                    }
                    // A space then offers its suggested rooms, each unchecked.
                    let space = is_space.then(|| held_client.get_room(&room_id)).flatten();
                    let parent = dialog.transient_for();
                    gtk::prelude::GtkWindowExt::close(dialog);
                    if let (Some(space), Some(parent)) = (space, parent) {
                        crate::dialogs::suggested_rooms::present_after_join(&parent, space);
                    }
                }
                Ok(None) => {
                    if let Some(room_id) = asked_room.as_deref() {
                        crate::dialogs::join_sheet::apply_after_ask(room_id, &choices);
                    }
                    dialog.update(generation, |data| {
                        data.busy = false;
                        data.knocked = true;
                    });
                    dialog.toast(&gettextrs::gettext("Request to join sent."));
                    dialog.rerender(super::details::Section::after(super::details::Cause::Join));
                }
                Err(error) => {
                    tracing::warn!(%error, knock, "join from Join a Room failed");
                    let words = crate::matrix::join_failure_message(error.join_failure());
                    dialog.update(generation, |data| {
                        data.busy = false;
                        data.failure = Some(words.clone());
                    });
                    dialog.rerender(super::details::Section::after(super::details::Cause::Join));
                    dialog.announce(&words);
                }
            },
        );
    }

    pub(crate) fn copy_link(&self) {
        let Some(data) = self.data() else {
            return;
        };
        let link = crate::domain::matrix_uri::invite_link(
            data.room.alias.as_deref(),
            &data.room.room_id,
            &data.via,
        );
        self.clipboard().set_text(&link);
        self.toast(&gettextrs::gettext("Link copied"));
    }

    pub(super) fn install_details_actions(&self, holder: &gtk::Box) {
        let group = gtk::gio::SimpleActionGroup::new();
        let copy = gtk::gio::SimpleAction::new("copy-id", None);
        copy.connect_activate(weak!(self as dialog, move |_, _| {
            if let Some(data) = dialog.data() {
                dialog.clipboard().set_text(data.room.room_id.as_str());
                dialog.toast(&gettextrs::gettext("Room ID copied"));
            }
        }));
        group.add_action(&copy);
        let report = gtk::gio::SimpleAction::new("report", None);
        report.connect_activate(weak!(self as dialog, move |_, _| dialog.report_room()));
        group.add_action(&report);
        holder.insert_action_group("room-details", Some(&group));
    }

    /// Reports to the moderators of the user's homeserver.
    pub(crate) fn report_room(&self) {
        let (Some(client), Some(data)) = (self.client(), self.data()) else {
            return;
        };
        crate::moderation::report::report(
            self,
            crate::moderation::report::Target::RoomId {
                client,
                room_id: data.room.room_id.clone(),
            },
            &data.room.display_name,
        );
    }

    pub(crate) fn message_user(&self, user_id: &str) {
        let ask = adw::AlertDialog::builder()
            .heading(gettextrs::gettext("Send a Direct Message?"))
            .body(
                gettextrs::gettext("Open or start a direct message with {person}?")
                    .replace("{person}", user_id),
            )
            .default_response("message")
            .close_response("cancel")
            .build();
        ask.add_responses(&[
            ("cancel", &gettextrs::gettext("Cancel")),
            ("message", &gettextrs::gettext("Message")),
        ]);
        ask.set_response_appearance("message", adw::ResponseAppearance::Suggested);
        let user_id = user_id.to_owned();
        ask.connect_response(
            None,
            weak!(self as dialog, move |_, response| {
                if response == "message" {
                    dialog.open_direct_message(user_id.clone());
                }
            }),
        );
        crate::support::dialog::close_on_ctrl_w(&ask);
        ask.present(Some(self));
    }

    fn open_direct_message(&self, user_id: String) {
        let Some(client) = self.client() else {
            return;
        };
        let stamp = crate::support::generation::start_open();
        crate::support::widgets::on_tokio_try(
            self,
            async move {
                crate::matrix::open_or_create_dm(&client, &user_id)
                    .await
                    .map(|room| room.room_id().to_string())
            },
            move |dialog, result| match result {
                Ok(room_id) => {
                    crate::application::open_room_when_done(&room_id, stamp);
                    gtk::prelude::GtkWindowExt::close(dialog);
                }
                Err(error) => {
                    tracing::warn!(%error, "direct message from Join a Room failed");
                    dialog.toast(&gettextrs::gettext(
                        "Breve couldn't open the direct message.",
                    ));
                }
            },
        );
    }
}
