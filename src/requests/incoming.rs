//! Requests that come to the user, which are invites and knocks on a room they are in.
//! Each row is an expander that loads its summary, rooms in common and spaces on expand.

use adw::prelude::*;
use matrix_sdk::ruma::RoomOrAliasId;
use matrix_sdk::{Client, Room};

use super::context::{fact_row, spaces_label, summary_lines};
use super::user_rows::{add_mutual_rooms, user_id_row};
use super::{action_button, expand_once};
use crate::dialogs::sidebar_window::SidebarWindow;
use crate::matrix::{Knock, SummaryResult};
use crate::support::widgets::{loading_row, name_control, note_row};

pub(crate) fn add_invitations_page(shell: &SidebarWindow, client: &Client) {
    let text = super::PageText {
        group_title: gettextrs::gettext("Pending invites"),
        description: String::new(),
        page_title: gettextrs::gettext("Invites"),
        icon: "mail-unread-symbolic",
    };
    super::add_live_page(shell, client, text, fill_invitations);
}

// Invites from a possible spammer go last, in one collapsed row.
fn fill_invitations(group: &adw::PreferencesGroup, client: &Client) {
    let mut invites = client.invited_rooms();
    invites.retain(|room| !crate::matrix::invite_dropped(room.room_id().as_str()));
    if invites.is_empty() {
        group.add(&note_row(&gettextrs::gettext("No invites")));
        return;
    }
    let loading = loading_row();
    group.add(&loading);
    // One store read per invite, with no request, feeds the split. A slow store is waited on
    // for at most [`SPLIT_WAIT`], then the split uses what is known.
    let reads: Vec<_> = invites
        .iter()
        .map(|room| crate::models::invite_risk::stored(room, crate::shell::invite_risk::list_rooms))
        .collect();
    let client = client.clone();
    let group = group.downgrade();
    glib::spawn_future_local(async move {
        let all = futures_util::future::join_all(reads);
        let _ = glib::future_with_timeout(SPLIT_WAIT, all).await;
        // A refill replaced the group, so this fill is stale.
        let Some(group) = group.upgrade().filter(|group| group.parent().is_some()) else {
            return;
        };
        {
            group.remove(&loading);
            let (suspects, plain): (Vec<Room>, Vec<Room>) = invites
                .into_iter()
                .partition(|room| crate::models::invite_risk::is_suspect(room.room_id().as_str()));
            // Invites can come from anyone, so they show a page at a time.
            let make: std::rc::Rc<dyn Fn(&Room) -> gtk::Widget> = {
                let client = client.clone();
                std::rc::Rc::new(move |room: &Room| invitation_row(&client, room).upcast())
            };
            crate::support::paged::append_paged(
                &group,
                std::rc::Rc::new(plain),
                &gettextrs::gettext("Show More Invites"),
                make,
            );
            if !suspects.is_empty() {
                group.add(&suspects_row(client, &suspects));
            }
        }
    });
}

// Longest the Invites page waits for the store reads of its split.
const SPLIT_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

fn suspects_row(client: Client, suspects: &[Room]) -> adw::ExpanderRow {
    let count = u32::try_from(suspects.len()).unwrap_or(u32::MAX);
    let row = adw::ExpanderRow::builder()
        .title(glib::markup_escape_text(&gettextrs::gettext(
            "Possible Spam",
        )))
        .subtitle(glib::markup_escape_text(
            &gettextrs::ngettext(
                "{n} invite from someone who is banned in one of your rooms or on a ban list",
                "{n} invites from people who are banned in one of your rooms or on a ban list",
                count,
            )
            .replace("{n}", &count.to_string()),
        ))
        .build();
    let icon = gtk::Image::from_icon_name("dialog-warning-symbolic");
    icon.add_css_class("warning");
    icon.set_accessible_role(gtk::AccessibleRole::Presentation);
    row.add_prefix(&icon);
    super::spam_bulk::attach(&row, &client, suspects);
    // A flood of spam invites builds one page of rows at a time.
    let make: std::rc::Rc<dyn Fn(&Room) -> gtk::Widget> =
        std::rc::Rc::new(move |room: &Room| invitation_row(&client, room).upcast());
    crate::support::paged::append_paged(
        &row,
        std::rc::Rc::new(suspects.to_vec()),
        &gettextrs::gettext("Show More Invites"),
        make,
    );
    row
}

#[derive(Clone)]
struct RiskParts {
    mark: gtk::Image,
    line: gtk::MenuButton,
}

impl RiskParts {
    fn new(row: &adw::ExpanderRow) -> Self {
        let mark = gtk::Image::builder()
            .icon_name("dialog-warning-symbolic")
            .css_classes(["warning"])
            .visible(false)
            .build();
        row.add_prefix(&mark);
        let line = crate::shell::invite_risk::line();
        let holder = gtk::ListBoxRow::builder()
            .child(&line)
            .activatable(false)
            .build();
        line.bind_property("visible", &holder, "visible")
            .sync_create()
            .build();
        row.add_row(&holder);
        Self { mark, line }
    }

    // Only a ban or a rule adds a mark to the name.
    fn show(&self, risk: &crate::domain::invite_risk::Risk) {
        crate::shell::invite_risk::show(&self.line, risk);
        let words = risk.line().filter(|_| risk.folds());
        self.mark.set_tooltip_text(words.as_deref());
        if let Some(words) = &words {
            self.mark
                .update_property(&[gtk::accessible::Property::Label(words)]);
        }
        self.mark.set_visible(words.is_some());
    }
}

pub(crate) fn invitation_row(client: &Client, room: &Room) -> adw::ExpanderRow {
    let name = crate::matrix::room_label(room);
    let row = adw::ExpanderRow::builder()
        .title(glib::markup_escape_text(&name))
        .subtitle(glib::markup_escape_text(room.room_id().as_str()))
        .build();

    let join = action_button(&gettextrs::gettext("Join"), false);
    let decline = action_button(&gettextrs::gettext("Decline"), true);
    name_control(
        &join,
        &gettextrs::gettext("Join {room}").replace("{room}", &name),
    );
    name_control(
        &decline,
        &gettextrs::gettext("Decline {room}").replace("{room}", &name),
    );
    let button_box = super::response_box();
    button_box.append(&join);
    button_box.append(&decline);
    row.add_suffix(&button_box);
    connect_invite_response(&join, &decline, &row, room, true);
    connect_invite_response(&decline, &join, &row, room, false);

    // Who invited the user, which needs no request the SDK hasn't already made.
    {
        let sdk = room.clone();
        crate::support::widgets::on_tokio_ok(
            &row,
            async move { crate::matrix::inviter_name(&sdk).await },
            move |row, inviter| {
                if let Some(inviter) = inviter {
                    row.set_subtitle(&glib::markup_escape_text(
                        &gettextrs::gettext("Invited by {user}").replace("{user}", &inviter),
                    ));
                }
            },
        );
    }

    // The warning comes from the store immediately, and from the homeserver on expand.
    let parts = RiskParts::new(&row);
    {
        let stored =
            crate::models::invite_risk::stored(room, crate::shell::invite_risk::list_rooms);
        let parts = parts.clone();
        glib::spawn_future_local(async move {
            if let Some(stored) = stored.await {
                parts.show(&stored.risk);
            }
        });
    }

    expand_once(&row, {
        let (client, room) = (client.clone(), room.clone());
        move |row| {
            ask_risk(&parts, &room);
            fill_invitation_context(row, &client, &room);
        }
    });
    row
}

fn ask_risk(parts: &RiskParts, room: &Room) {
    let asked = crate::models::invite_risk::asked(room, crate::shell::invite_risk::list_rooms);
    let parts = parts.clone();
    glib::spawn_future_local(async move {
        let Some(asked) = asked.await else {
            return;
        };
        parts.show(&asked.risk);
        // A check that didn't finish says so, as a note if nothing was found and as the
        // line's tooltip otherwise.
        if asked.unanswered > 0 {
            let words = unanswered_words(asked.unanswered);
            if asked.risk.line().is_none() {
                crate::shell::invite_risk::show_note(&parts.line, &words);
            } else {
                parts.line.set_tooltip_text(Some(&words));
            }
        }
    });
}

pub(crate) fn unanswered_words(rooms: usize) -> String {
    let n = u32::try_from(rooms).unwrap_or(u32::MAX);
    gettextrs::ngettext("Couldn't check {n} room", "Couldn't check {n} rooms", n)
        .replace("{n}", &n.to_string())
}

fn fill_invitation_context(row: &adw::ExpanderRow, client: &Client, room: &Room) {
    let loading = loading_row();
    row.add_row(&loading);
    let (client, room) = (client.clone(), room.clone());
    glib::spawn_future_local(weak!(row, async move {
        let room_id = room.room_id().to_owned();
        let summary = {
            let client = client.clone();
            let id = room_id.clone();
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
            let id = room_id.to_string();
            crate::support::runtime::spawn_tokio(async move {
                crate::matrix::containing_spaces(&client, &id).await
            })
            .await
            .unwrap_or_default()
        };
        let inviter = {
            let sdk = room.clone();
            crate::support::runtime::spawn_tokio(
                async move { crate::matrix::inviter_id(&sdk).await },
            )
            .await
            .unwrap_or_default()
        };
        row.remove(&loading);
        add_summary_rows(&row, summary);
        if let Some(line) = spaces_label(&spaces) {
            row.add_row(&fact_row(&gettextrs::gettext("Spaces"), &line));
        }
        if let Some(inviter) = inviter {
            row.add_row(&user_id_row(&gettextrs::gettext("Invited by"), &inviter));
            add_mutual_rooms(&row, &client, &inviter);
        }
    }));
}

// A homeserver that didn't describe the room gets the unsupported line, and a failed request gets
// the unavailable line.
fn add_summary_rows(row: &adw::ExpanderRow, summary: SummaryResult) {
    match summary {
        SummaryResult::Summary(summary) => {
            for (title, value) in summary_lines(&summary) {
                row.add_row(&fact_row(&title, &value));
            }
        }
        SummaryResult::Unsupported => {
            row.add_row(&note_row(&super::context::unsupported_label()));
        }
        SummaryResult::Unavailable => {
            row.add_row(&note_row(&super::context::unavailable_label()));
        }
    }
}

// The follow-up after the answer doesn't need the row (`shell::invite::respond`). Both buttons
// wait for the answer, otherwise a join and a leave could both go out for one room.
fn connect_invite_response(
    button: &gtk::Button,
    other: &gtk::Button,
    row: &adw::ExpanderRow,
    room: &Room,
    join: bool,
) {
    let (room, row, other) = (room.clone(), row.downgrade(), other.downgrade());
    button.connect_clicked(move |button| {
        let pair = [button.downgrade(), other.clone()];
        if join {
            // Every join path shows the sheet first. No second sheet or decline can start while it
            // shows.
            set_buttons(&pair, false);
            let went = std::rc::Rc::new(std::cell::Cell::new(false));
            let (sent, row, held) = (pair.clone(), row.clone(), room.clone());
            let marked = went.clone();
            let sheet =
                crate::dialogs::join_sheet::present_for_invite(button, &room, move |choices| {
                    marked.set(true);
                    let answer = InviteResponse {
                        join: true,
                        block: false,
                        choices: Some(choices),
                    };
                    send_response(sent.clone(), row.clone(), held.clone(), answer);
                });
            let back = pair.clone();
            match sheet {
                Some(sheet) => {
                    sheet.connect_closed(move |_| {
                        if !went.get() {
                            set_buttons(&back, true);
                        }
                    });
                }
                None => set_buttons(&pair, true),
            }
            return;
        }
        // A decline asks first, with the warning.
        let words =
            crate::shell::invite_risk::DeclinePrompt::for_room(&crate::matrix::room_label(&room));
        // No second dialog or join can start while this one loads or shows.
        set_buttons(&pair, false);
        let (row, sent) = (row.clone(), room.clone());
        crate::shell::invite_risk::decline_dialog(
            button,
            &room,
            words,
            move |answer| match answer {
                Some(block) => {
                    let answer = InviteResponse {
                        join: false,
                        block,
                        choices: None,
                    };
                    send_response(pair.clone(), row.clone(), sent.clone(), answer);
                }
                None => set_buttons(&pair, true),
            },
        );
    });
}

struct InviteResponse {
    join: bool,
    block: bool,
    choices: Option<crate::dialogs::join_sheet::Choices>,
}

// Blocks the inviter first if `block`. A failed block shows a toast and the decline still goes.
fn send_response(
    pair: [glib::WeakRef<gtk::Button>; 2],
    row: glib::WeakRef<adw::ExpanderRow>,
    room: Room,
    answer: InviteResponse,
) {
    let InviteResponse {
        join,
        block,
        choices,
    } = answer;
    set_buttons(&pair, false);
    let reply = crate::shell::invite::Reply::of_click(join);
    glib::spawn_future_local(async move {
        if block {
            let sdk = room.clone();
            let blocked = crate::support::runtime::spawn_tokio(async move {
                match crate::matrix::inviter_id(&sdk).await {
                    Some(inviter) => {
                        crate::matrix::set_ignored(&sdk.client(), inviter.as_str(), true).await
                    }
                    None => false,
                }
            })
            .await
            .unwrap_or(false);
            if !blocked {
                crate::support::widgets::toast_in_active_window(&gettextrs::gettext(
                    "Breve couldn't block the person who invited you",
                ));
            }
        }
        let result = crate::shell::invite::respond(room.clone(), reply).await;
        if let (Ok(()), Some(choices)) = (&result, &choices) {
            crate::dialogs::join_sheet::apply_after_join(room, choices);
        }
        match (result, row.upgrade(), pair[0].upgrade()) {
            (Ok(()), Some(row), _) => settle(&row, join),
            (Err(_), _, Some(button)) => {
                set_buttons(&pair, true);
                crate::support::widgets::toast_near(&button, &crate::shell::invite::failure(join));
            }
            _ => {}
        }
    });
}

// The pressed button comes first in `pair` and takes the focus back.
fn set_buttons(pair: &[glib::WeakRef<gtk::Button>; 2], sensitive: bool) {
    for button in pair.iter().filter_map(glib::WeakRef::upgrade) {
        button.set_sensitive(sensitive);
    }
    if let Some(pressed) = pair[0].upgrade().filter(|_| sensitive) {
        crate::support::widgets::refocus(&pressed);
    }
}

/// Everyone who asked to join a room the user is in. Read from the store, so opening the
/// page sends no request.
pub(crate) fn add_knocks_page(shell: &SidebarWindow, client: &Client) {
    let text = super::PageText {
        group_title: gettextrs::gettext("People who asked to join"),
        description: gettextrs::gettext("Requests to join rooms you moderate."),
        page_title: gettextrs::gettext("People Waiting"),
        icon: "system-users-symbolic",
    };
    super::add_live_page(shell, client, text, fill_knocks);
}

fn fill_knocks(group: &adw::PreferencesGroup, client: &Client) {
    let loading = loading_row();
    group.add(&loading);
    let client = client.clone();
    glib::spawn_future_local(glib::clone!(
        #[weak]
        group,
        #[strong]
        loading,
        async move {
            let knocks = {
                let client = client.clone();
                crate::support::runtime::spawn_tokio(async move {
                    crate::matrix::all_knocks(&client).await
                })
                .await
                .unwrap_or_default()
            };
            group.remove(&loading);
            if knocks.is_empty() {
                group.add(&note_row(&gettextrs::gettext("Nobody is waiting")));
                return;
            }
            // Knocks can come from anyone, so they show a page at a time.
            crate::support::paged::append_paged(
                &group,
                std::rc::Rc::new(knocks),
                &gettextrs::gettext("Show More People"),
                std::rc::Rc::new(move |knock: &crate::matrix::Knock| {
                    knock_row(&client, knock).upcast()
                }),
            );
        }
    ));
}

pub(crate) fn knock_row(client: &Client, knock: &Knock) -> adw::ExpanderRow {
    let name = crate::contacts::display_name(knock.user_id.as_str(), &knock.display_name);
    let row = adw::ExpanderRow::builder()
        .title(glib::markup_escape_text(&name))
        .subtitle(glib::markup_escape_text(&knock.room_name))
        .build();

    let room = crate::matrix::room_by_id(client, &knock.room_id);
    match room {
        Some(room) if knock.can_accept || knock.can_decline => {
            let button_box = super::response_box();
            row.add_suffix(&button_box);
            if knock.can_accept {
                let accept = action_button(&gettextrs::gettext("Invite"), false);
                button_box.append(&accept);
                super::knock::connect_knock_response(
                    &accept,
                    &row,
                    &room,
                    &knock.user_id,
                    true,
                    |row, _| {
                        settle_knock(row, true);
                    },
                );
            }
            if knock.can_decline {
                let decline = action_button(&gettextrs::gettext("Decline"), true);
                button_box.append(&decline);
                super::knock::connect_knock_response(
                    &decline,
                    &row,
                    &room,
                    &knock.user_id,
                    false,
                    |row, sent| {
                        if sent {
                            settle_knock(row, false);
                        } else {
                            super::settle_answered(row);
                        }
                    },
                );
            }
        }
        // The row still shows that someone is waiting, without a button the homeserver would
        // refuse.
        _ => row.add_row(&note_row(&gettextrs::gettext(
            "You don't have permission to answer this",
        ))),
    }

    if let Some(reason) = &knock.reason {
        row.add_row(&fact_row(&gettextrs::gettext("Message"), reason));
    }
    row.add_row(&user_id_row(&gettextrs::gettext("User ID"), &knock.user_id));

    let (client, user_id) = (client.clone(), knock.user_id.clone());
    expand_once(&row, move |row| add_mutual_rooms(row, &client, &user_id));
    row
}

fn settle_knock(row: &adw::ExpanderRow, invited: bool) {
    row.set_subtitle(&if invited {
        gettextrs::gettext("You invited them")
    } else {
        gettextrs::gettext("You declined")
    });
    row.set_sensitive(false);
}

fn settle(row: &adw::ExpanderRow, joined: bool) {
    row.set_subtitle(&if joined {
        gettextrs::gettext("You joined")
    } else {
        gettextrs::gettext("You declined")
    });
    row.set_sensitive(false);
}

#[cfg(test)]
mod tests {
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::InvitedRoomBuilder;

    use super::*;

    fn button_named(widget: &gtk::Widget, label: &str) -> Option<gtk::Button> {
        if let Some(button) = widget.downcast_ref::<gtk::Button>() {
            if button.label().as_deref() == Some(label) {
                return Some(button.clone());
            }
        }
        let mut child = widget.first_child();
        while let Some(next) = child {
            if let Some(found) = button_named(&next, label) {
                return Some(found);
            }
            child = next.next_sibling();
        }
        None
    }

    // Invite rows built inside `expander`, not counting `expander` itself.
    fn rows_of(expander: &adw::ExpanderRow) -> usize {
        fn count(widget: &gtk::Widget) -> usize {
            let mut found = 0;
            let mut child = widget.first_child();
            while let Some(next) = child {
                found += if next.is::<adw::ExpanderRow>() {
                    1
                } else {
                    count(&next)
                };
                child = next.next_sibling();
            }
            found
        }
        count(expander.upcast_ref())
    }

    #[test]
    fn invite_flood_builds_one_page() {
        skip_without_gtk!();
        let context = glib::MainContext::new();
        let total = crate::domain::paging::PAGE + 5;
        let (_server, client) = context.block_on(crate::test_support::on_runtime(async move {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            server
                .mock_sync()
                .ok_and_run(&client, |builder| {
                    for n in 0..total {
                        let id =
                            matrix_sdk::ruma::OwnedRoomId::try_from(format!("!spam{n}:localhost"))
                                .expect("a room id");
                        builder.add_invited_room(InvitedRoomBuilder::new(&id));
                    }
                })
                .await;
            (server, client)
        }));
        let suspects = client.invited_rooms();
        assert_eq!(suspects.len(), total);
        let row = suspects_row(client.clone(), &suspects);
        assert_eq!(rows_of(&row), crate::domain::paging::PAGE, "one page built");
    }

    #[test]
    fn invite_answer_disables_buttons() {
        skip_without_gtk!();
        let context = glib::MainContext::new();
        let (_server, client, room) = context.block_on(crate::test_support::on_runtime(async {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            let id = matrix_sdk::ruma::room_id!("!invited:localhost");
            server.sync_room(&client, InvitedRoomBuilder::new(id)).await;
            let room = client.get_room(id).expect("the invited room");
            (server, client, room)
        }));
        let row = invitation_row(&client, &room);
        let join = button_named(row.upcast_ref(), "Join").expect("a Join button");
        let decline = button_named(row.upcast_ref(), "Decline").expect("a Decline button");
        let name = crate::matrix::room_label(&room);
        assert_eq!(
            join.tooltip_text().as_deref(),
            Some(&*format!("Join {name}"))
        );
        assert_eq!(
            decline.tooltip_text().as_deref(),
            Some(&*format!("Decline {name}"))
        );
        join.emit_clicked();
        assert!(
            !join.is_sensitive() && !decline.is_sensitive(),
            "both buttons disabled"
        );
        let answer = InviteResponse {
            join: true,
            block: false,
            choices: None,
        };
        send_response(
            [join.downgrade(), decline.downgrade()],
            row.downgrade(),
            room.clone(),
            answer,
        );
        assert!(!join.is_sensitive() && !decline.is_sensitive());
        // The homeserver has no join endpoint here and the answer fails.
        assert!(
            crate::test_support::pump_until(|| join.is_sensitive() && decline.is_sensitive()),
            "failure re-enables buttons"
        );
        decline.emit_clicked();
        assert!(!join.is_sensitive() && !decline.is_sensitive());
    }
}
