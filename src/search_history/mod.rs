//! Search and History is a browser dialog for a room's messages. All history asks the homeserver.
//! This device reads the event cache offline. The entry point is [`present`].

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use matrix_sdk::Room;

mod date_button;
mod filters;
pub(crate) mod found;
mod model;
mod open;
mod progress;
mod reach;
mod sender_filter;
pub(crate) use open::copy_event_link;
mod results;
mod room_event_line;
mod session;
mod view;

use session::Session;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Start {
    Search,
    History,
    Date,
}

const DEBOUNCE_MS: u64 = 350;

pub(crate) fn present(anchor: &impl IsA<gtk::Widget>, room: &Room, start: Start) {
    build(Some(anchor.as_ref()), room, start).present(Some(anchor.as_ref()));
}

pub(crate) fn build(anchor: Option<&gtk::Widget>, room: &Room, start: Start) -> adw::Dialog {
    let name = room_name(room);
    let (ui, dialog) = view::Ui::new(&name);
    let target = open::Target::new(anchor, room);
    let session = Session::new(room, &name, ui, target);
    connect_search(&session);
    connect_results(&session);
    connect_state_links(&session);
    connect_goto(&session);
    connect_connection_state(&session);
    connect_dialog_shortcuts(&session, &dialog);
    load_filter_members(&session);
    load_retention(&session);
    begin(&session, &dialog, start);
    crate::support::hold::hold_until_closed(&dialog, session);
    dialog
}

fn room_name(room: &Room) -> String {
    room.cached_display_name()
        .map(|name| name.to_string())
        .or_else(|| crate::matrix::room_display_name(room.room_id().as_str()))
        .unwrap_or_else(|| room.room_id().to_string())
}

fn begin(session: &Rc<Session>, dialog: &adw::Dialog, start: Start) {
    let ui = &session.ui;
    match start {
        Start::Search => {}
        Start::History => ui.scope.set_active_name(Some("device")),
        Start::Date => {
            let button = ui.filters.goto_date.button.clone();
            dialog.set_focus(Some(&button));
            // The calendar opens at the first map only. A dialog shown again keeps it shut.
            let handler = Rc::new(Cell::new(None));
            let first = handler.clone();
            handler.set(Some(dialog.connect_map(move |dialog| {
                if let Some(id) = first.take() {
                    dialog.disconnect(id);
                }
                let button = button.clone();
                glib::idle_add_local_once(move || button.popup());
            })));
        }
    }
    session.run(true);
}

fn connect_search(session: &Rc<Session>) {
    let weak = Rc::downgrade(session);
    let again = Rc::new(crate::support::debounce::coalesce(DEBOUNCE_MS, move || {
        if let Some(session) = weak.upgrade() {
            session.run(false);
        }
    }));
    let ui = &session.ui;
    let run = Rc::clone(&again);
    ui.entry.connect_search_changed(move |_| run());
    let weak = Rc::downgrade(session);
    ui.entry.connect_activate(move |_| {
        if let Some(session) = weak.upgrade() {
            session.run(false);
        }
    });
    let run = Rc::clone(&again);
    ui.scope.connect_active_name_notify(move |_| run());
    let run = Rc::clone(&again);
    ui.sort.connect_selected_notify(move |_| run());
    ui.filters.connect_changed(move || again());
    let (weak, room, name) = (
        ui.dialog.clone(),
        session.room().clone(),
        session.room_name().to_owned(),
    );
    ui.export.connect_clicked(move |_| {
        if let Some(dialog) = weak.upgrade() {
            crate::dialogs::room_export::present(&dialog, &room, &name);
        }
    });
}

fn connect_results(session: &Rc<Session>) {
    let ui = &session.ui;
    results::install_headers(&ui.list, session.shown());
    ui.list.connect_row_activated(weak!(session, move |_, row| {
        if let Some(found) = session.row_at(row.index()) {
            session.act(results::Act::Open, &found);
        }
    }));
    ui.more.connect_clicked(weak!(session, move |_| {
        session.more();
    }));
    ui.stop.connect_clicked(weak!(session, move |_| {
        session.stop();
    }));
}

fn connect_state_links(session: &Rc<Session>) {
    let ui = &session.ui;
    let scope = ui.scope.downgrade();
    ui.encrypted.connect_link_clicked(move |_| {
        if let Some(scope) = scope.upgrade() {
            scope.set_active_name(Some("device"));
        }
    });
    ui.rebuilt.connect_link_clicked(|note| {
        crate::settings::STORE_REBUILT_NOTICE.set(false);
        note.set_revealed(false);
    });
    ui.clear.connect_clicked(weak!(session, move |_| {
        session.clear_filters();
    }));
    ui.retry.connect_clicked(weak!(session, move |_| {
        session.run(true);
    }));
    for button in [&ui.older, &ui.nothing_older] {
        button.connect_clicked(weak!(session, move |button| {
            session.older(button);
        }));
    }
}

// Get Older Messages asks the homeserver and follows the connection state live.
fn connect_connection_state(session: &Rc<Session>) {
    let weak = Rc::downgrade(session);
    crate::application::listen(
        &session.ui.older,
        crate::application::Signal::Connection,
        move || {
            if let Some(session) = weak.upgrade() {
                session.show_older();
            }
        },
    );
    session.show_older();
}

fn connect_goto(session: &Rc<Session>) {
    session
        .ui
        .filters
        .goto
        .connect_clicked(weak!(session, move |button| {
            let filters = &session.ui.filters;
            let Some(day) = filters.goto_date.day() else {
                return;
            };
            let Some(time) = model::parse_time(&filters.goto_time.text()) else {
                crate::support::widgets::toast_near(
                    button,
                    &gettextrs::gettext("Enter time as HH:MM"),
                );
                return;
            };
            let Some(moment) = model::moment_ms(day, time, &glib::TimeZone::local()) else {
                return;
            };
            if moment > crate::support::time::now_ms() {
                crate::support::widgets::toast_near(
                    button,
                    &gettextrs::gettext("That date is in the future"),
                );
                return;
            }
            let shown = format!("{} {:02}:{:02}", date_button::shown(day), time.0, time.1);
            if let Some(dialog) = session.ui.dialog.upgrade() {
                dialog.close();
            }
            let target = session.target.clone();
            glib::idle_add_local_once(move || target.go_to(moment, shown));
        }));
    let goto = session.ui.filters.goto.downgrade();
    session.ui.filters.goto_time.connect_activate(move |_| {
        if let Some(goto) = goto.upgrade() {
            goto.emit_clicked();
        }
    });
}

// Down in the search field goes to the first result.
fn connect_dialog_shortcuts(session: &Rc<Session>, dialog: &adw::Dialog) {
    let ui = &session.ui;
    let close = gtk::ShortcutController::new();
    close.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = dialog.downgrade();
    close.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("<Control>w"),
        Some(gtk::CallbackAction::new(move |_, _| {
            if let Some(dialog) = weak.upgrade() {
                dialog.close();
            }
            glib::Propagation::Stop
        })),
    ));
    dialog.add_controller(close);
    let keys = gtk::EventControllerKey::new();
    let list = ui.list.downgrade();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key != gtk::gdk::Key::Down {
            return glib::Propagation::Proceed;
        }
        match list.upgrade().and_then(|list| list.row_at_index(0)) {
            Some(row) => {
                row.grab_focus();
                glib::Propagation::Stop
            }
            None => glib::Propagation::Proceed,
        }
    });
    ui.entry.add_controller(keys);
}

// Users who could have written in the history: joined, left, invited or banned.
const FILTER_MEMBERSHIPS: matrix_sdk::RoomMemberships = matrix_sdk::RoomMemberships::JOIN
    .union(matrix_sdk::RoomMemberships::LEAVE)
    .union(matrix_sdk::RoomMemberships::INVITE)
    .union(matrix_sdk::RoomMemberships::BAN);

// The store can lack users who left long ago. The first focus asks the homeserver once.
fn load_filter_members(session: &Rc<Session>) {
    read_members(session, false);
    let asked = std::cell::Cell::new(false);
    let focus = gtk::EventControllerFocus::new();
    let weak = Rc::downgrade(session);
    focus.connect_enter(move |_| {
        if asked.replace(true) {
            return;
        }
        if let Some(session) = weak.upgrade() {
            read_members(&session, true);
        }
    });
    session.ui.filters.user_field.entry.add_controller(focus);
}

// `sync` asks for a sync of the members first.
fn read_members(session: &Rc<Session>, sync: bool) {
    let room = session.room().clone();
    let weak = Rc::downgrade(session);
    glib::spawn_future_local(async move {
        let members = crate::support::runtime::spawn_tokio(async move {
            if sync {
                if let Err(error) = room.sync_members().await {
                    tracing::warn!(%error, "failed to load room members");
                }
            }
            room.members_no_sync(FILTER_MEMBERSHIPS)
                .await
                .unwrap_or_default()
                .into_iter()
                .map(|member| {
                    let name = member.display_name().map_or_else(
                        || {
                            crate::domain::matrix_uri::localpart(member.user_id().as_str())
                                .to_owned()
                        },
                        ToOwned::to_owned,
                    );
                    (member.user_id().to_string(), name)
                })
                .collect::<Vec<_>>()
        })
        .await
        .unwrap_or_default();
        let Some(session) = weak.upgrade() else {
            return;
        };
        let mut users = members;
        users.sort_by_cached_key(|(id, name)| (crate::support::casefold::key(name), id.clone()));
        session.ui.filters.set_users(&users);
    });
}

// At the end of the status line, if the room states one (MSC1763).
fn load_retention(session: &Rc<Session>) {
    let room = session.room().clone();
    let label = session.ui.retention.downgrade();
    glib::spawn_future_local(async move {
        let policy = crate::support::runtime::spawn_tokio(async move {
            crate::matrix::room_retention(&room).await
        })
        .await
        .unwrap_or_default();
        if let (Some(label), true) = (label.upgrade(), policy.is_some()) {
            label.set_label(&crate::matrix::retention_line(policy));
            label.set_visible(true);
        }
    });
}

#[cfg(test)]
mod tests {
    use adw::prelude::*;

    use crate::test_support::mock_room as room;

    #[test]
    fn member_filter_offers_writing_memberships() {
        use matrix_sdk::RoomMemberships as M;
        for membership in [M::JOIN, M::LEAVE, M::INVITE, M::BAN] {
            assert!(super::FILTER_MEMBERSHIPS.contains(membership));
        }
        assert!(!super::FILTER_MEMBERSHIPS.contains(M::KNOCK));
    }

    #[test]
    fn dialog_has_browser_title() {
        skip_without_gtk!();
        let (_runtime, _server, room) = room();
        let dialog = super::build(None, &room, super::Start::History);
        assert_eq!(dialog.title(), "Search and History");
        assert_eq!(dialog.content_width(), 940);
    }

    #[test]
    fn older_messages_follow_connection() {
        use crate::matrix::connection::Connection;
        skip_without_gtk!();
        let app = crate::application::MatrixClientApplication::new(
            "io.github.ceearrbee.Breve.Test",
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.set_default();
        let (_runtime, _server, room) = room();
        let (ui, _dialog) = super::view::Ui::new("Room");
        let target = super::open::Target::new(None, &room);
        let session = super::Session::new(&room, "Room", ui, target);
        super::connect_connection_state(&session);
        let buttons = [&session.ui.older, &session.ui.nothing_older];
        assert!(
            buttons.iter().all(|button| !button.is_sensitive()),
            "no connection before sync"
        );

        crate::shell::connection::record(Connection::Online);
        assert!(buttons.iter().all(|button| button.is_sensitive()));

        crate::shell::connection::record(Connection::Offline);
        assert!(buttons.iter().all(|button| !button.is_sensitive()));
        assert!(buttons.iter().all(|button| button.tooltip_text().is_some()));

        crate::shell::connection::record(Connection::Online);
        assert!(buttons.iter().all(|button| button.is_sensitive()));
        assert!(session.ui.nothing_older.tooltip_text().is_none());
    }

    #[test]
    fn dropped_dialog_is_freed() {
        skip_without_gtk!();
        let (_runtime, _server, room) = room();
        let weak = super::build(None, &room, super::Start::Search).downgrade();
        crate::test_support::pump();
        assert!(weak.upgrade().is_none(), "the dialog leaked");
    }
}
