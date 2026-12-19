//! Manage Your Rooms: the joined rooms whose aliases or join rule the user can change.
//! A row shows the main alias, join rule and directory state, and opens Room Settings at Access.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use adw::prelude::*;
use matrix_sdk::Client;

use crate::domain::join_rule::JoinKind;
use crate::matrix::ManagedRoom;

const KEY: &str = "manage-rooms";
const READS_AT_ONCE: usize = 4;

struct Parts {
    window: adw::Window,
    list: gtk::ListBox,
    search: gtk::SearchEntry,
    direct: gtk::CheckButton,
    count: gtk::Label,
    show: gtk::Button,
    hide: gtk::Button,
    chosen: RefCell<BTreeSet<String>>,
    // Checked direct messages. Hiding them clears their checks, so no hidden room is then changed.
    direct_checks: RefCell<Vec<gtk::CheckButton>>,
    tags: RefCell<Vec<(String, gtk::Label)>>,
    scrolled: gtk::ScrolledWindow,
    // Rooms whose directory state was read or is being read.
    asked: RefCell<BTreeSet<String>>,
    // Room IDs to read. Set once the list loads.
    reads: RefCell<Option<tokio::sync::mpsc::UnboundedSender<String>>>,
    read_pending: std::cell::Cell<bool>,
    // A Show or Hide write is running, and the buttons stay off until it ends.
    writing: std::cell::Cell<bool>,
    client: Client,
}

pub(crate) fn present(parent: &impl IsA<gtk::Window>, client: Client) {
    if crate::support::one_window::raise::<adw::Window>(KEY).is_some() {
        return;
    }
    let parts = open(parent, client);
    parts.window.present();
    crate::support::one_window::remember(KEY, &parts.window);
}

// Handlers hold the parts weakly. The window holds them until it closes.
fn open(parent: &impl IsA<gtk::Window>, client: Client) -> Rc<Parts> {
    let parts = Rc::new(build(parent, client));
    setup_filter(&parts);
    load(&parts);
    crate::support::widgets::hold_while_open(&parts.window, parts.clone());
    parts
}

fn build(parent: &impl IsA<gtk::Window>, client: Client) -> Parts {
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .valign(gtk::Align::Start)
        .build();
    let search = gtk::SearchEntry::builder()
        .placeholder_text(gettextrs::gettext("Find a room"))
        .hexpand(true)
        .build();
    let direct = gtk::CheckButton::with_label(&gettextrs::gettext("Direct messages"));
    let controls = gtk::Box::builder().spacing(12).build();
    controls.append(&search);
    controls.append(&direct);
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    content.append(&controls);
    content.append(&list);
    let scrolled = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&adw::Clamp::builder().child(&content).build())
        .build();
    let count = gtk::Label::new(None);
    let show = gtk::Button::with_label(&gettextrs::gettext("Show in Directory"));
    let hide = gtk::Button::with_label(&gettextrs::gettext("Hide from Directory"));
    let bar = gtk::ActionBar::new();
    bar.pack_start(&count);
    bar.pack_end(&show);
    bar.pack_end(&hide);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&scrolled));
    view.add_bottom_bar(&bar);
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&view));
    let window = adw::Window::builder()
        .title(gettextrs::gettext("Manage Your Rooms"))
        .default_width(560)
        .default_height(640)
        .transient_for(parent)
        .content(&toasts)
        .build();
    Parts {
        window,
        list,
        search,
        direct,
        count,
        show,
        hide,
        chosen: RefCell::default(),
        direct_checks: RefCell::default(),
        tags: RefCell::default(),
        scrolled,
        asked: RefCell::default(),
        reads: RefCell::default(),
        read_pending: std::cell::Cell::new(false),
        writing: std::cell::Cell::new(false),
        client,
    }
}

fn setup_filter(parts: &Rc<Parts>) {
    let weak = Rc::downgrade(parts);
    parts
        .list
        .set_filter_func(move |row| weak.upgrade().is_none_or(|parts| row_shown(&parts, row)));
    let refilter = {
        let weak = Rc::downgrade(parts);
        Rc::new(move || {
            if let Some(parts) = weak.upgrade() {
                parts.list.invalidate_filter();
            }
        })
    };
    let again = refilter.clone();
    parts.search.connect_search_changed(move |_| again());
    let weak = Rc::downgrade(parts);
    parts.direct.connect_toggled(move |direct| {
        if let Some(parts) = weak.upgrade().filter(|_| !direct.is_active()) {
            let checks = parts.direct_checks.borrow().clone();
            for check in checks {
                check.set_active(false);
            }
        }
        refilter();
    });
    // A filter can leave the height and the scroll position unchanged and no adjustment signal
    // fires.
    let weak = Rc::downgrade(parts);
    parts
        .search
        .connect_search_changed(move |_| schedule_read(&weak));
    let weak = Rc::downgrade(parts);
    parts.direct.connect_toggled(move |_| schedule_read(&weak));
    let adjustment = parts.scrolled.vadjustment();
    for signal in ["value-changed", "changed"] {
        let weak = Rc::downgrade(parts);
        adjustment.connect_local(signal, false, move |_| {
            schedule_read(&weak);
            None
        });
    }
    for (button, shown) in [(&parts.show, true), (&parts.hide, false)] {
        let weak = Rc::downgrade(parts);
        button.connect_clicked(move |button| {
            let Some(parts) = weak.upgrade() else {
                return;
            };
            if !shown {
                set_directory(&parts, false);
                return;
            }
            let words = crate::domain::widen::directory_words(parts.chosen.borrow().len());
            let weak = Rc::downgrade(&parts);
            crate::support::widgets::confirm(
                button,
                &words.heading,
                &words.body,
                &words.verb,
                move || {
                    if let Some(parts) = weak.upgrade() {
                        set_directory(&parts, true);
                    }
                },
            );
        });
    }
    show_count(parts);
}

fn row_shown(parts: &Parts, row: &gtk::ListBoxRow) -> bool {
    if row.has_css_class("direct") && !parts.direct.is_active() {
        return false;
    }
    let needle = parts.search.text();
    let Some(row) = row.downcast_ref::<adw::ActionRow>() else {
        return true;
    };
    needle.is_empty()
        || crate::support::casefold::any_contains(
            [
                row.title().as_str(),
                row.subtitle().unwrap_or_default().as_str(),
            ],
            &needle,
        )
}

fn load(parts: &Rc<Parts>) {
    let loading = crate::support::widgets::loading_row();
    parts.list.append(&loading);
    let (weak, lookup) = (Rc::downgrade(parts), parts.client.clone());
    glib::spawn_future_local(async move {
        let rooms = crate::support::runtime::spawn_tokio(async move {
            crate::matrix::managed_rooms(&lookup).await
        })
        .await;
        let Some(parts) = weak.upgrade() else {
            return;
        };
        parts.list.remove(&loading);
        let Ok(rooms) = rooms else {
            return;
        };
        if rooms.is_empty() {
            parts
                .list
                .append(&crate::support::widgets::note_row(&gettextrs::gettext(
                    "You don't have permission to change addresses or join rules in any room.",
                )));
            return;
        }
        for room in &rooms {
            parts.list.append(&room_row(&parts, room));
        }
        start_reader(&parts);
        schedule_read(&Rc::downgrade(&parts));
    });
}

fn room_row(parts: &Rc<Parts>, room: &ManagedRoom) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(&room.name)
        .use_markup(false)
        .subtitle(subtitle_of(room))
        .activatable(true)
        .build();
    if room.is_direct {
        row.add_css_class("direct");
    }
    if room.can_addresses {
        let check = gtk::CheckButton::builder()
            .valign(gtk::Align::Center)
            .build();
        check.update_property(&[gtk::accessible::Property::Label(
            &gettextrs::gettext("Select {room}").replace("{room}", &room.name),
        )]);
        let (weak, id) = (Rc::downgrade(parts), room.room_id.clone());
        check.connect_toggled(move |check| {
            if let Some(parts) = weak.upgrade() {
                if check.is_active() {
                    parts.chosen.borrow_mut().insert(id.clone());
                } else {
                    parts.chosen.borrow_mut().remove(&id);
                }
                show_count(&parts);
            }
        });
        if room.is_direct {
            parts.direct_checks.borrow_mut().push(check.clone());
        }
        row.add_prefix(&check);
        let tag = gtk::Label::builder()
            .valign(gtk::Align::Center)
            .css_classes(["caption", "dim-label"])
            .build();
        row.add_suffix(&tag);
        parts.tags.borrow_mut().push((room.room_id.clone(), tag));
    }
    row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    let (client, id) = (parts.client.clone(), room.room_id.clone());
    let window = parts.window.downgrade();
    row.connect_activated(move |_| {
        let (Some(window), Ok(id)) = (window.upgrade(), matrix_sdk::ruma::RoomId::parse(&id))
        else {
            return;
        };
        if let Some(room) = client.get_room(&id) {
            let object = crate::models::RoomObject::new(&room);
            crate::room_settings::RoomSettingsWindow::default().present_access(&window, &object);
        }
    });
    row
}

// `#team:example.org. Anyone can join`, or the join rule alone.
fn subtitle_of(room: &ManagedRoom) -> String {
    let join = join_words(room.join);
    match &room.main_alias {
        Some(address) => format!("{address}. {join}"),
        None => join,
    }
}

fn join_words(join: JoinKind) -> String {
    match join {
        JoinKind::Invite => gettextrs::gettext("Invite only"),
        JoinKind::Knock => gettextrs::gettext("Ask to join"),
        JoinKind::Public => gettextrs::gettext("Anyone can join"),
        JoinKind::Space => gettextrs::gettext("Members of a space join"),
        JoinKind::KnockOrSpace => gettextrs::gettext("Space members, or ask to join"),
    }
}

fn directory_words(state: Option<bool>) -> String {
    match state {
        Some(true) => gettextrs::gettext("In the directory"),
        Some(false) => String::new(),
        None => gettextrs::gettext("Directory state unknown"),
    }
}

fn start_reader(parts: &Rc<Parts>) {
    use futures_util::StreamExt;
    let client = parts.client.clone();
    let (ask, asked) = tokio::sync::mpsc::unbounded_channel::<String>();
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel::<(String, Option<bool>)>();
    crate::support::runtime::spawn_detached(async move {
        futures_util::stream::unfold(asked, |mut asked| async move {
            asked.recv().await.map(|id| (id, asked))
        })
        .map(|id| {
            let client = client.clone();
            async move {
                let room = crate::matrix::room_by_id(&client, &id);
                let state = match room {
                    Some(room) => crate::matrix::in_directory(&room).await,
                    None => None,
                };
                (id, state)
            }
        })
        .buffer_unordered(READS_AT_ONCE)
        .for_each(|answer| {
            let _ = sender.send(answer);
            async {}
        })
        .await;
    });
    parts.reads.replace(Some(ask));
    let weak = Rc::downgrade(parts);
    glib::spawn_future_local(async move {
        while let Some((id, state)) = receiver.recv().await {
            let Some(parts) = weak.upgrade() else {
                return;
            };
            for (room_id, tag) in parts.tags.borrow().iter() {
                if *room_id == id {
                    tag.set_text(&directory_words(state));
                }
            }
        }
    });
}

// `top` and `bottom` are in the scrolled window's coordinates.
fn on_screen(top: f32, bottom: f32, height: f32) -> bool {
    bottom > 0.0 && top < height
}

// Wait after a scroll or filter change. Rows get their new positions only after layout.
const READ_PAUSE: std::time::Duration = std::time::Duration::from_millis(80);

// One pending read at a time. Signals during the pause join it.
fn schedule_read(weak: &std::rc::Weak<Parts>) {
    let Some(parts) = weak.upgrade() else {
        return;
    };
    if parts.read_pending.replace(true) {
        return;
    }
    let weak = weak.clone();
    glib::timeout_add_local_once(READ_PAUSE, move || {
        if let Some(parts) = weak.upgrade() {
            parts.read_pending.set(false);
            read_on_screen(&parts);
        }
    });
}

fn read_on_screen(parts: &Parts) {
    let Some(reads) = parts.reads.borrow().clone() else {
        return;
    };
    #[expect(clippy::cast_precision_loss)]
    let height = parts.scrolled.height() as f32;
    for (id, tag) in parts.tags.borrow().iter() {
        if parts.asked.borrow().contains(id) || !tag.is_drawable() {
            continue;
        }
        let Some(bounds) = tag.compute_bounds(&parts.scrolled) else {
            continue;
        };
        if on_screen(bounds.y(), bounds.y() + bounds.height(), height) {
            parts.asked.borrow_mut().insert(id.clone());
            let _ = reads.send(id.clone());
        }
    }
}

fn show_count(parts: &Parts) {
    let chosen = parts.chosen.borrow().len();
    let text = if chosen == 0 {
        gettextrs::gettext("Select which rooms appear in the directory")
    } else {
        gettextrs::ngettext(
            "{n} room selected",
            "{n} rooms selected",
            u32::try_from(chosen).unwrap_or(u32::MAX),
        )
        .replace("{n}", &chosen.to_string())
    };
    parts.count.set_text(&text);
    let ready = chosen > 0 && !parts.writing.get();
    parts.show.set_sensitive(ready);
    parts.hide.set_sensitive(ready);
}

fn set_directory(parts: &Rc<Parts>, shown: bool) {
    let ids: Vec<String> = parts.chosen.borrow().iter().cloned().collect();
    parts.writing.set(true);
    parts.show.set_sensitive(false);
    parts.hide.set_sensitive(false);
    let (weak, lookup, changed) = (Rc::downgrade(parts), parts.client.clone(), ids.clone());
    let asked = ids.len();
    glib::spawn_future_local(async move {
        let failed = crate::support::runtime::spawn_tokio(async move {
            crate::matrix::bulk::set_rooms_directory(&lookup, &changed, shown).await
        })
        .await
        .unwrap_or(asked);
        let Some(parts) = weak.upgrade() else {
            return;
        };
        parts.writing.set(false);
        if failed > 0 {
            crate::support::widgets::toast_near(
                &parts.list,
                &gettextrs::ngettext(
                    "Couldn't update {n} room",
                    "Couldn't update {n} rooms",
                    u32::try_from(failed).unwrap_or(u32::MAX),
                )
                .replace("{n}", &failed.to_string()),
            );
        }
        show_count(&parts);
        crate::support::widgets::refocus(if shown { &parts.show } else { &parts.hide });
        for id in &ids {
            parts.asked.borrow_mut().remove(id);
        }
        schedule_read(&Rc::downgrade(&parts));
    });
}

#[cfg(test)]
mod tests {
    use crate::domain::join_rule::JoinKind;
    use crate::matrix::ManagedRoom;

    #[test]
    fn write_disables_buttons() {
        use adw::prelude::*;
        skip_without_gtk!();
        let parent = gtk::Window::new();
        let parts = super::build(&parent, crate::test_support::offline_client());
        assert!(crate::support::widgets::toast_overlay_near(&parts.list).is_some());
        parts
            .chosen
            .borrow_mut()
            .insert("!a:example.org".to_owned());
        parts.writing.set(true);
        super::show_count(&parts);
        assert!(!parts.show.is_sensitive() && !parts.hide.is_sensitive());
        parts.writing.set(false);
        super::show_count(&parts);
        assert!(parts.show.is_sensitive());
        parts.window.destroy();
        parent.destroy();
    }

    #[test]
    fn window_parts_drop_on_close() {
        use adw::prelude::*;
        skip_without_gtk!();
        let parent = gtk::Window::new();
        let parts =
            std::rc::Rc::downgrade(&super::open(&parent, crate::test_support::offline_client()));
        let alive = parts.upgrade().expect("the window holds the parts");
        alive.window.present();
        let list = alive.list.clone();
        drop(alive);
        assert!(
            crate::test_support::pump_until(|| {
                list.row_at_index(0).is_some_and(|row| {
                    row.downcast_ref::<adw::ActionRow>().is_some_and(|row| {
                        row.title()
                            == glib::markup_escape_text(
                                "You don't have permission to change addresses or join rules in any room.",
                            )
                    })
                })
            }),
            "the list still waits"
        );
        parts.upgrade().expect("still open").window.close();
        crate::test_support::pump();
        assert!(parts.upgrade().is_none());
        parent.destroy();
    }

    #[test]
    fn hiding_direct_messages_clears_checks() {
        use adw::prelude::*;
        skip_without_gtk!();
        let parent = gtk::Window::new();
        let parts = super::open(&parent, crate::test_support::offline_client());
        parts.direct.set_active(true);
        let mut direct = room(None, JoinKind::Invite);
        direct.is_direct = true;
        let row = super::room_row(&parts, &direct);
        parts.list.append(&row);
        let check = parts.direct_checks.borrow()[0].clone();
        check.set_active(true);
        assert_eq!(parts.chosen.borrow().len(), 1);
        parts.direct.set_active(false);
        assert!(parts.chosen.borrow().is_empty());
        parts.window.close();
        parent.destroy();
    }

    #[test]
    fn partly_visible_row_counts() {
        assert!(super::on_screen(10.0, 40.0, 600.0));
        assert!(super::on_screen(-20.0, 10.0, 600.0), "cut at the top");
        assert!(super::on_screen(590.0, 620.0, 600.0), "cut at the bottom");
        assert!(!super::on_screen(-50.0, -10.0, 600.0));
        assert!(!super::on_screen(600.0, 630.0, 600.0));
    }

    fn room(address: Option<&str>, join: JoinKind) -> ManagedRoom {
        ManagedRoom {
            room_id: "!r:example.org".to_owned(),
            name: "Team".to_owned(),
            main_alias: address.map(ToOwned::to_owned),
            join,
            is_space: false,
            is_direct: false,
            can_addresses: true,
        }
    }

    #[test]
    fn subtitle_names_address_join_rule() {
        assert_eq!(
            super::subtitle_of(&room(Some("#team:example.org"), JoinKind::Public)),
            "#team:example.org. Anyone can join"
        );
        assert_eq!(
            super::subtitle_of(&room(None, JoinKind::Invite)),
            "Invite only"
        );
    }

    #[test]
    fn unknown_directory_state_says_so() {
        assert_eq!(super::directory_words(Some(true)), "In the directory");
        assert_eq!(super::directory_words(Some(false)), "");
        assert_eq!(super::directory_words(None), "Directory state unknown");
    }
}
