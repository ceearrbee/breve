//! Requests the user sent: a room they asked to join (a knock) and a user they invited.

use adw::prelude::*;
use matrix_sdk::ruma::{OwnedUserId, RoomOrAliasId};
use matrix_sdk::{Client, Room};

use super::context::{fact_row, spaces_label, summary_lines, unavailable_label, unsupported_label};
use super::user_rows::{add_mutual_rooms, user_id_row};
use super::{action_button, expand_once};
use crate::dialogs::sidebar_window::SidebarWindow;
use crate::matrix::{SentInvite, SentKnock, SummaryResult};
use crate::support::widgets::{loading_row, name_control, note_row};

pub(crate) fn add_sent_knocks_page(shell: &SidebarWindow, client: &Client) {
    let text = super::PageText {
        group_title: gettextrs::gettext("You asked to join"),
        description: gettextrs::gettext("Waiting for a room member to approve."),
        page_title: gettextrs::gettext("Asked to Join"),
        icon: "mail-send-symbolic",
    };
    super::add_live_page(shell, client, text, fill_sent_knocks);
}

fn fill_sent_knocks(group: &adw::PreferencesGroup, client: &Client) {
    let knocks = crate::matrix::sent_knocks(client);
    if knocks.is_empty() {
        group.add(&note_row(&gettextrs::gettext(
            "You haven't asked to join any rooms",
        )));
        return;
    }
    for knock in &knocks {
        group.add(&sent_knock_row(client, knock));
    }
}

// Includes a button that takes the request back.
fn sent_knock_row(client: &Client, knock: &SentKnock) -> adw::ExpanderRow {
    let row = adw::ExpanderRow::builder()
        .title(glib::markup_escape_text(&knock.name))
        .subtitle(gettextrs::gettext("Pending"))
        .build();

    let room = crate::matrix::room_by_id(client, &knock.room_id);
    if let Some(room) = room {
        let cancel = action_button(&gettextrs::gettext("Cancel"), true);
        name_control(
            &cancel,
            &gettextrs::gettext("Cancel request to join {room}").replace("{room}", &knock.name),
        );
        row.add_suffix(&cancel);
        super::connect_response_click(
            &cancel,
            &row,
            move || {
                // Leaving a room you knocked on takes the knock back.
                let room = room.clone();
                async move { crate::matrix::leave_room(&room).await }
            },
            |row: &adw::ExpanderRow, ()| {
                row.set_subtitle(&gettextrs::gettext("Request canceled"));
                row.set_sensitive(false);
            },
            "failed to take a knock back",
        );
    }

    let (client, room_id) = (client.clone(), knock.room_id.clone());
    expand_once(&row, move |row| {
        fill_room_context(row, &client, &room_id);
    });
    row
}

// Loads the public summary of a room the user isn't in, plus the spaces that hold it.
fn fill_room_context(row: &adw::ExpanderRow, client: &Client, room_id: &str) {
    let Ok(id) = matrix_sdk::ruma::RoomId::parse(room_id) else {
        return;
    };
    let loading = loading_row();
    row.add_row(&loading);
    let client = client.clone();
    glib::spawn_future_local(weak!(row, async move {
        let summary = {
            let client = client.clone();
            let id = id.clone();
            crate::support::runtime::spawn_tokio(async move {
                let via = crate::matrix::via_for(&id);
                let id_or_alias: &RoomOrAliasId = (*id).into();
                crate::matrix::room_summary(&client, id_or_alias, via).await
            })
            .await
            .unwrap_or(crate::matrix::SummaryResult::Unavailable)
        };
        let spaces = {
            let client = client.clone();
            let id = id.to_string();
            crate::support::runtime::spawn_tokio(async move {
                crate::matrix::containing_spaces(&client, &id).await
            })
            .await
            .unwrap_or_default()
        };
        row.remove(&loading);
        match summary {
            SummaryResult::Summary(summary) => {
                for (title, value) in summary_lines(&summary) {
                    row.add_row(&fact_row(&title, &value));
                }
            }
            SummaryResult::Unsupported => row.add_row(&note_row(&unsupported_label())),
            SummaryResult::Unavailable => row.add_row(&note_row(&unavailable_label())),
        }
        if let Some(line) = spaces_label(&spaces) {
            row.add_row(&fact_row(&gettextrs::gettext("Spaces"), &line));
        }
    }));
}

pub(crate) fn add_sent_invites_page(shell: &SidebarWindow, client: &Client) {
    let text = super::PageText {
        group_title: gettextrs::gettext("People you invited"),
        description: gettextrs::gettext("These people haven't answered your invite."),
        page_title: gettextrs::gettext("You Invited"),
        icon: "contact-new-symbolic",
    };
    super::add_live_page(shell, client, text, fill_sent_invites);
}

fn fill_sent_invites(group: &adw::PreferencesGroup, client: &Client) {
    let loading = loading_row();
    group.add(&loading);
    let client = client.clone();
    glib::spawn_future_local(glib::clone!(
        #[weak]
        group,
        #[strong]
        loading,
        async move {
            let invites = {
                let client = client.clone();
                crate::support::runtime::spawn_tokio(async move {
                    crate::matrix::sent_invites(&client).await
                })
                .await
                .unwrap_or_default()
            };
            group.remove(&loading);
            if invites.is_empty() {
                group.add(&note_row(&gettextrs::gettext("You haven't invited anyone")));
                return;
            }
            crate::support::paged::append_paged(
                &group,
                std::rc::Rc::new(invites),
                &gettextrs::gettext("Show More People"),
                std::rc::Rc::new(move |invite: &SentInvite| {
                    sent_invite_row(&client, invite).upcast()
                }),
            );
        }
    ));
}

// The row opens to the user ID and the rooms the user shares with them.
fn sent_invite_row(client: &Client, invite: &SentInvite) -> adw::ExpanderRow {
    let name = crate::contacts::display_name(invite.user_id.as_str(), &invite.display_name);
    let row = adw::ExpanderRow::builder()
        .title(glib::markup_escape_text(&name))
        .subtitle(glib::markup_escape_text(&invite.room_name))
        .build();

    let room = crate::matrix::room_by_id(client, &invite.room_id);
    match room {
        Some(room) if invite.can_cancel => {
            let cancel = action_button(&gettextrs::gettext("Cancel"), true);
            name_control(
                &cancel,
                &gettextrs::gettext("Withdraw {user}'s invite to {room}")
                    .replace("{user}", &name)
                    .replace("{room}", &invite.room_name),
            );
            row.add_suffix(&cancel);
            connect_cancel(&cancel, &row, &room, &invite.user_id);
        }
        _ => {}
    }
    row.add_row(&user_id_row(
        &gettextrs::gettext("User ID"),
        &invite.user_id,
    ));
    let (client, user_id) = (client.clone(), invite.user_id.clone());
    expand_once(&row, move |row| add_mutual_rooms(row, &client, &user_id));
    row
}

// The spec withdraws an invite with a kick.
fn connect_cancel(
    button: &gtk::Button,
    row: &adw::ExpanderRow,
    room: &Room,
    user_id: &OwnedUserId,
) {
    let (room, user_id) = (room.clone(), user_id.clone());
    super::connect_response_click(
        button,
        row,
        move || {
            let (room, user_id) = (room.clone(), user_id.clone());
            async move { crate::matrix::withdraw(&room, &user_id).await }
        },
        |row: &adw::ExpanderRow, sent: bool| {
            if !sent {
                super::settle_answered(row);
                return;
            }
            row.set_subtitle(&gettextrs::gettext("Invite canceled"));
            row.set_sensitive(false);
        },
        "failed to take an invite back",
    );
}
