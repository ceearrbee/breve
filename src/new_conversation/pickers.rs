//! Searchable room and space pickers (such as "Add to Space…") and the cross-room thread browser.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use matrix_sdk::Client;

use crate::matrix::AllThreadInfo;

use super::{clear_action_rows, form_window, set_page};

pub(crate) fn present_invite_to_room(
    parent: &impl IsA<gtk::Widget>,
    client: Client,
    user_id: String,
) {
    let anchor = parent.clone().upcast::<gtk::Widget>();
    let (pick_client, pick_user) = (client.clone(), user_id.clone());
    let on_pick: Rc<dyn Fn(String)> = Rc::new(move |room_id: String| {
        let (client, user) = (pick_client.clone(), pick_user.clone());
        crate::support::widgets::on_tokio_ok(
            &anchor,
            async move {
                let room = crate::matrix::room_by_id(&client, &room_id);
                match room {
                    Some(room) => crate::matrix::invite_user(&room, &user)
                        .await
                        .inspect_err(|error| tracing::warn!(%error, "invite refused"))
                        .is_ok(),
                    None => false,
                }
            },
            |anchor, invited| {
                let text = if invited {
                    gettextrs::gettext("Invite sent.")
                } else {
                    gettextrs::gettext("Couldn't send the invite.")
                };
                crate::support::widgets::toast_near(anchor, &text);
            },
        );
    });
    present_named_picker(
        parent,
        &gettextrs::gettext("Invite to a Room"),
        &gettextrs::gettext("Search rooms"),
        &gettextrs::gettext("No rooms you can invite them to"),
        &on_pick,
        async move { crate::matrix::invitable_rooms(&client, &user_id).await },
    );
}

pub(crate) fn present_space_picker(
    parent: &impl IsA<gtk::Widget>,
    room: matrix_sdk::Room,
    title: &str,
    on_pick: &Rc<dyn Fn(String)>,
) {
    present_named_picker(
        parent,
        title,
        &gettextrs::gettext("Search spaces"),
        &gettextrs::gettext("No spaces"),
        on_pick,
        async move { crate::matrix::spaces_that_can_take(&room).await },
    );
}

pub(crate) fn present_member_picker(
    parent: &impl IsA<gtk::Widget>,
    room: matrix_sdk::Room,
    title: &str,
    on_pick: &Rc<dyn Fn(String)>,
) {
    present_named_picker(
        parent,
        title,
        &gettextrs::gettext("Search members"),
        &gettextrs::gettext("No members"),
        on_pick,
        async move {
            let own = room.own_user_id().to_string();
            crate::matrix::member_names(&room)
                .await
                .into_iter()
                .filter(|(_, id)| *id != own)
                .map(|(name, id)| {
                    let label = if name == id {
                        id.clone()
                    } else {
                        format!("{name} ({id})")
                    };
                    (id, label)
                })
                .collect()
        },
    );
}

const PICKER_ROWS: usize = 100;

fn present_named_picker(
    parent: &impl IsA<gtk::Widget>,
    title: &str,
    placeholder: &str,
    empty_label: &str,
    on_pick: &Rc<dyn Fn(String)>,
    load: impl std::future::Future<Output = Vec<(String, String)>> + Send + 'static,
) {
    let empty_label = empty_label.to_owned();
    let window = form_window(title);
    let page = adw::PreferencesPage::new();
    let search = gtk::SearchEntry::builder()
        .placeholder_text(placeholder)
        .build();
    let controls = adw::PreferencesGroup::new();
    controls.add(&search);
    let results = adw::PreferencesGroup::new();
    page.add(&controls);
    page.add(&results);
    set_page(&window, &page);

    let rooms: Rc<RefCell<Vec<(String, String)>>> = Rc::new(RefCell::new(Vec::new()));
    let render: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[weak]
        window,
        #[weak]
        results,
        #[weak]
        search,
        #[strong]
        rooms,
        #[strong]
        on_pick,
        move || {
            let needle = crate::support::casefold::key(&search.text());
            let matches: Vec<(String, String)> = rooms
                .borrow()
                .iter()
                .filter(|(_, name)| crate::support::casefold::contains(name, &needle))
                .take(PICKER_ROWS + 1)
                .cloned()
                .collect();
            clear_action_rows(&results);
            if matches.is_empty() {
                results.add(&adw::ActionRow::builder().title(&empty_label).build());
                return;
            }
            let more = matches.len() > PICKER_ROWS;
            for (id, name) in matches.into_iter().take(PICKER_ROWS) {
                let row = adw::ActionRow::builder()
                    .title(glib::markup_escape_text(&name))
                    .activatable(true)
                    .build();
                row.connect_activated(glib::clone!(
                    #[weak]
                    window,
                    #[strong]
                    on_pick,
                    #[strong(rename_to = room_id)]
                    id,
                    move |_| {
                        on_pick(room_id.clone());
                        window.close();
                    }
                ));
                results.add(&row);
            }
            if more {
                let hint = gettextrs::gettext("Type more of the name to narrow the list");
                results.add(&adw::ActionRow::builder().title(hint).build());
            }
        }
    ));

    search.connect_search_changed(glib::clone!(
        #[strong]
        render,
        move |_| render()
    ));
    glib::spawn_future_local(glib::clone!(
        #[strong]
        rooms,
        #[strong]
        render,
        async move {
            let loaded = crate::support::runtime::spawn_tokio(load).await;
            rooms.replace(loaded.unwrap_or_default());
            render();
        }
    ));
    window.present(Some(parent));
}

pub(crate) fn present_all_threads(
    parent: &impl IsA<gtk::Widget>,
    client: Client,
    on_open: &Rc<dyn Fn(String)>,
) {
    let window = form_window(&gettextrs::gettext("All Threads"));
    let page = adw::PreferencesPage::new();

    let search = gtk::SearchEntry::builder()
        .placeholder_text(gettextrs::gettext("Search threads"))
        .build();
    let sort = adw::ComboRow::builder()
        .title(gettextrs::gettext("Sort by"))
        .model(&gtk::StringList::new(&[
            &gettextrs::gettext("Recent"),
            &gettextrs::gettext("Most replies"),
            &gettextrs::gettext("Room"),
        ]))
        .build();
    let controls = adw::PreferencesGroup::new();
    controls.add(&search);
    controls.add(&sort);
    let results = adw::PreferencesGroup::new();
    results.set_title(&gettextrs::gettext("Threads"));
    page.add(&controls);
    page.add(&results);
    set_page(&window, &page);

    // Loaded once, and search and sort changes then re-render from this snapshot.
    let threads: Rc<RefCell<Vec<AllThreadInfo>>> = Rc::new(RefCell::new(Vec::new()));
    let render: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[weak]
        window,
        #[weak]
        results,
        #[weak]
        search,
        #[weak]
        sort,
        #[strong]
        threads,
        #[strong]
        on_open,
        #[strong]
        client,
        move || {
            let sort = crate::matrix::ThreadSort::from_index(sort.selected());
            let query = search.text().to_string();
            let rows = crate::matrix::filter_sort_threads(&threads.borrow(), &query, sort);
            fill_thread_results(&window, &results, &on_open, &client, rows);
        }
    ));

    search.connect_search_changed(glib::clone!(
        #[strong]
        render,
        move |_| render()
    ));
    sort.connect_selected_notify(glib::clone!(
        #[strong]
        render,
        move |_| render()
    ));

    glib::spawn_future_local(glib::clone!(
        #[strong]
        threads,
        #[strong]
        render,
        async move {
            let loaded = crate::support::runtime::spawn_tokio(async move {
                crate::matrix::all_threads(&client).await
            })
            .await;
            threads.replace(loaded.unwrap_or_default());
            render();
        }
    ));
    window.present(Some(parent));
}

fn fill_thread_results(
    window: &adw::Dialog,
    results: &adw::PreferencesGroup,
    on_open: &Rc<dyn Fn(String)>,
    client: &Client,
    rows: Vec<AllThreadInfo>,
) {
    clear_action_rows(results);
    if rows.is_empty() {
        results.add(
            &adw::ActionRow::builder()
                .title(gettextrs::gettext("No Threads"))
                .build(),
        );
        return;
    }
    // A large account can have thousands of threads. Show the first ones and a hint.
    let more = rows.len() > PICKER_ROWS;
    for thread in rows.into_iter().take(PICKER_ROWS) {
        let preview = if thread.latest_preview.is_empty() {
            thread.root_preview.clone()
        } else {
            thread.latest_preview.clone()
        };
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&thread.room_name))
            .subtitle(glib::markup_escape_text(&preview))
            .activatable(true)
            .build();
        let meta = gtk::Label::new(Some(&meta_label(thread.reply_count, &thread.updated)));
        meta.add_css_class("dimmed");
        meta.add_css_class("caption");
        meta.set_valign(gtk::Align::Center);
        row.add_suffix(&meta);
        row.connect_activated(glib::clone!(
            #[weak]
            window,
            #[strong]
            on_open,
            #[strong(rename_to = room_id)]
            thread.room_id,
            move |_| {
                on_open(room_id.clone());
                window.close();
            }
        ));
        // Right-click or long-press opens a thread in one of three targets.
        crate::shell::thread_targets::attach(
            &row,
            glib::clone!(
                #[weak]
                window,
                #[strong]
                client,
                #[strong(rename_to = room_id)]
                thread.room_id,
                #[strong(rename_to = thread_root)]
                thread.root_event_id,
                move |target| {
                    if take_browser_target(&window, &client, &room_id, &thread_root, target) {
                        window.close();
                    }
                }
            ),
        );
        results.add(&row);
    }
    if more {
        let hint = gettextrs::gettext("Type more to narrow the list");
        results.add(&adw::ActionRow::builder().title(hint).build());
    }
}

// Opens `thread` of `room_id` in `target`. Returns whether anything opened, and the dialog
// closes only then. The browser has no tab of its own. The panel target opens the room's tab
// first.
fn take_browser_target(
    window: &adw::Dialog,
    client: &Client,
    room_id: &str,
    thread: &str,
    target: crate::shell::thread_targets::ThreadOpenTarget,
) -> bool {
    let Some(holder) = crate::matrix::room_by_id(client, room_id)
        .map(|room| crate::models::RoomObject::new(&room))
    else {
        return false;
    };
    let Ok(thread) = matrix_sdk::ruma::EventId::parse(thread) else {
        return false;
    };
    let Some(app) = crate::shell::thread_targets::app_of(window)
        .and_downcast::<crate::application::MatrixClientApplication>()
    else {
        return false;
    };
    crate::shell::thread_targets::take(&app, &holder, thread, target, |picked| {
        app.open_room_thread_panel(&holder, picked);
    });
    true
}

fn meta_label(reply_count: u32, updated: &str) -> String {
    let replies = crate::support::i18n::ngettext("{n} reply", "{n} replies", reply_count);
    if updated.is_empty() {
        replies
    } else {
        format!("{replies} · {updated}")
    }
}
