//! Context menu of a buddy list row, a `gio::Menu` over the `row.*` actions of
//! [`install_actions`]. [`row_menu`] builds the model from [`MenuFacts`] when the menu opens.

use gtk::gio;

use super::row::RoomRow;
use super::*;
use crate::shell::leave::LeaveKind;
use crate::shell::room_copy::Handles;
use crate::shell::room_prefs::Tag;

mod read_state;
#[cfg(test)]
mod tests;

use read_state::mark_room_read_state;

type RowAction = Box<dyn Fn(&RoomRow, &RoomObject, Option<&glib::Variant>)>;

const GROUP: &str = "row";
// State of `row.notify` before the homeserver reports the mode.
const UNKNOWN_MODE: u32 = u32::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct MenuFacts {
    /// The room has something to read, and the first item marks it read.
    pub(super) unread: bool,
    pub(super) favourite: bool,
    pub(super) low_priority: bool,
    /// This decides the leave item. A space can't be added to another space from here.
    pub(super) kind: LeaveKind,
}

impl MenuFacts {
    fn of(room: &RoomObject) -> Self {
        Self {
            // The rule behind the badge and the Unread filter, which the room object keeps.
            unread: room.has_unread(),
            favourite: room.is_favourite(),
            low_priority: room.is_low_priority(),
            kind: LeaveKind::of(room),
        }
    }
}

fn item(label: &str, action: &str, target: Option<&glib::Variant>) -> gio::MenuItem {
    let item = gio::MenuItem::new(Some(label), None);
    item.set_action_and_target_value(Some(&format!("{GROUP}.{action}")), target);
    item
}

// The mnemonic letter must differ from every earlier item.
fn leave_label(kind: LeaveKind) -> String {
    match kind {
        LeaveKind::Room => gettextrs::gettext("L_eave Room…"),
        LeaveKind::Space => gettextrs::gettext("L_eave Space…"),
        LeaveKind::Direct => gettextrs::gettext("L_eave Conversation…"),
    }
}

fn open_section(facts: MenuFacts) -> gio::Menu {
    let open = gio::Menu::new();
    // A space opens in the list, not in a tab.
    if facts.kind != LeaveKind::Space {
        open.append_item(&item(
            &gettextrs::gettext("_Open in New Window"),
            "new-window",
            None,
        ));
        open.append_item(&item(
            &gettextrs::gettext("O_pen Another View"),
            "another-view",
            None,
        ));
    }
    let mark = if facts.unread {
        gettextrs::gettext("_Mark as Read")
    } else {
        gettextrs::gettext("_Mark as Unread")
    };
    open.append_item(&item(&mark, "read-state", Some(&facts.unread.to_variant())));
    open
}

fn notifications() -> gio::Menu {
    let notify = gio::Menu::new();
    for (label, mode) in [
        (gettextrs::gettext("_Account Default"), NotifMode::Default),
        (gettextrs::gettext("A_ll Messages"), NotifMode::All),
        (
            gettextrs::gettext("Mentions and _Keywords"),
            NotifMode::Mentions,
        ),
        (gettextrs::gettext("_Mute"), NotifMode::Mute),
    ] {
        notify.append_item(&item(&label, "notify", Some(&mode.index().to_variant())));
    }
    notify
}

pub(super) fn row_menu(facts: MenuFacts, handles: &Handles) -> gio::Menu {
    let menu = gio::Menu::new();
    menu.append_section(None, &open_section(facts));

    // These are check items, and the state of each action marks the tag.
    let sort = gio::Menu::new();
    sort.append_item(&item(&gettextrs::gettext("_Favorite"), "favourite", None));
    sort.append_item(&item(
        &gettextrs::gettext("_Low Priority"),
        "low-priority",
        None,
    ));
    sort.append_submenu(
        Some(&gettextrs::gettext("_Notifications")),
        &notifications(),
    );
    if facts.kind != LeaveKind::Space {
        sort.append_item(&item(
            &gettextrs::gettext("_Add to Space…"),
            "add-to-space",
            None,
        ));
    }
    menu.append_section(None, &sort);

    let more = gio::Menu::new();
    let copy = crate::shell::room_copy::submenu(
        handles,
        &format!("{GROUP}.{}", crate::shell::room_copy::COPY),
    );
    if copy.n_items() > 0 {
        more.append_submenu(Some(&gettextrs::gettext("_Copy")), &copy);
    }
    let settings = if facts.kind == LeaveKind::Space {
        gettextrs::gettext("_Space Settings")
    } else {
        gettextrs::gettext("_Room Settings")
    };
    let settings = item(&settings, "settings", None);
    settings.set_attribute_value("accel", Some(&"<Alt>Return".to_variant()));
    more.append_item(&settings);
    menu.append_section(None, &more);

    let end = gio::Menu::new();
    end.append_item(&item(&leave_label(facts.kind), "leave", None));
    menu.append_section(None, &end);
    menu
}

fn tag_action(row: &RoomRow, name: &str, tag: Tag) -> gio::SimpleAction {
    let action = gio::SimpleAction::new_stateful(name, None, &false.to_variant());
    action.connect_activate(weak!(row, move |action, _| {
        let on = !action
            .state()
            .and_then(|s| s.get::<bool>())
            .unwrap_or(false);
        let room = row.imp().bound_room.borrow().clone();
        if let Some(sdk_room) = room.as_ref().and_then(RoomObject::room) {
            action.set_state(&on.to_variant());
            crate::shell::room_prefs::set_tag(&row, sdk_room, tag, on, |_, _| {});
        }
    }));
    action
}

/// Each action reads the room the row holds when it runs. A list row is recycled.
pub(super) fn install_actions(row: &RoomRow) {
    let group = gio::SimpleActionGroup::new();
    let weak = row.downgrade();
    let bound = move || {
        let row = weak.upgrade()?;
        let room = row.imp().bound_room.borrow().clone()?;
        Some((row, room))
    };
    let add = |name: &str, kind: Option<&glib::VariantTy>, run: RowAction| {
        let action = gio::SimpleAction::new(name, kind);
        let bound = bound.clone();
        action.connect_activate(move |_, target| {
            if let Some((row, room)) = bound() {
                run(&row, &room, target);
            }
        });
        group.add_action(&action);
    };
    add(
        "read-state",
        Some(glib::VariantTy::BOOLEAN),
        Box::new(move |row, room, target| {
            if let Some(unread) = target.and_then(glib::Variant::get::<bool>) {
                mark_room_read_state(row, room, unread);
            }
        }),
    );
    group.add_action(&tag_action(row, "favourite", Tag::Favourite));
    group.add_action(&tag_action(row, "low-priority", Tag::LowPriority));
    install_notify(row, &group);
    add(
        "new-window",
        None,
        Box::new(|_, room, _| {
            if let Some(app) = app_for_a_chat(room) {
                app.open_in_new_window(room);
            }
        }),
    );
    add(
        "another-view",
        None,
        Box::new(|_, room, _| {
            if let Some(app) = app_for_a_chat(room) {
                app.open_another_view(room);
            }
        }),
    );
    add(
        "add-to-space",
        None,
        Box::new(|row, room, _| row.pick_space_for(room)),
    );
    add(
        "settings",
        None,
        Box::new(|row, room, _| RoomSettingsWindow::default().present(row, room)),
    );
    add(
        "leave",
        None,
        Box::new(|row, room, _| crate::shell::leave::confirm(row, room)),
    );
    group.add_action(&crate::shell::room_copy::copy_action());
    row.insert_action_group(GROUP, Some(&group));
    row.imp().actions.set(group).ok();
}

fn app_for_a_chat(room: &RoomObject) -> Option<crate::application::MatrixClientApplication> {
    if LeaveKind::of(room) == LeaveKind::Space {
        return None;
    }
    gio::Application::default().and_downcast::<crate::application::MatrixClientApplication>()
}

// Stateful so the menu marks the mode, but none is marked until the homeserver answers.
fn install_notify(row: &RoomRow, group: &gio::SimpleActionGroup) {
    let notify = gio::SimpleAction::new_stateful(
        "notify",
        Some(glib::VariantTy::UINT32),
        &UNKNOWN_MODE.to_variant(),
    );
    notify.connect_activate(weak!(row, move |action, target| {
        let Some(index) = target.and_then(glib::Variant::get::<u32>) else {
            return;
        };
        action.set_state(&index.to_variant());
        let room = row.imp().bound_room.borrow().clone();
        if let Some(room) = room {
            set_notif_mode(&row, &room, NotifMode::from_index(index));
        }
    }));
    group.add_action(&notify);
    row.imp().notify_action.set(notify).ok();
}

impl RoomRow {
    pub(super) fn show_context_menu(&self) {
        let Some(room) = self.imp().bound_room.borrow().clone() else {
            return;
        };
        // `popup` on a parent with no root segfaults. A recycled row can be outside
        // the tree when a gesture arrives.
        if self.root().is_none() {
            return;
        }
        crate::shell::thread_targets::detach(self);
        let facts = MenuFacts::of(&room);
        self.mark_notification_mode(&room);
        self.mark_tags(facts);
        let menu = row_menu(facts, &Handles::of(&room));
        let popover = gtk::PopoverMenu::from_model(Some(&menu));
        popover.set_parent(self);
        crate::support::widgets::unparent_when_closed(&popover);
        self.imp().context_menu.set(Some(&popover));
        popover.popup();
    }

    fn mark_tags(&self, facts: MenuFacts) {
        let Some(group) = self.imp().actions.get() else {
            return;
        };
        for (name, on) in [
            ("favourite", facts.favourite),
            ("low-priority", facts.low_priority),
        ] {
            if let Some(action) = crate::support::actions::simple_action(group, name) {
                action.set_state(&on.to_variant());
            }
        }
    }

    pub(super) fn open_settings(&self) {
        let _ = WidgetExt::activate_action(self, "row.settings", None);
    }

    pub(super) fn pick_space_for(&self, room: &RoomObject) {
        let Some(sdk_room) = room.room() else {
            return;
        };
        let client = sdk_room.client();
        let room_id = sdk_room.room_id().to_owned();
        // Upgrade after the request. A `#[weak]` capture in async holds the object for the whole
        // body.
        let weak_row = self.downgrade();
        let on_pick: std::rc::Rc<dyn Fn(String)> = std::rc::Rc::new(move |space_id: String| {
            let client = client.clone();
            let room_id = room_id.clone();
            let weak_row = weak_row.clone();
            glib::spawn_future_local(async move {
                let Ok(space_id) = matrix_sdk::ruma::RoomId::parse(&space_id) else {
                    return;
                };
                let result = crate::support::runtime::spawn_tokio_try(async move {
                    crate::matrix::add_room_to_space(&client, &space_id, &room_id).await
                })
                .await;
                if let Err(error) = result {
                    // The picker closes in both cases. A failure must say so.
                    tracing::warn!(%error, "failed to add room to space");
                    if let Some(row) = weak_row.upgrade() {
                        crate::support::widgets::toast_near(
                            &row,
                            &gettextrs::gettext("Couldn't add the room to the space"),
                        );
                    }
                }
            });
        });
        crate::new_conversation::present_space_picker(
            self,
            sdk_room,
            &gettextrs::gettext("Add to Space"),
            &on_pick,
        );
    }

    // A recycled row keeps no mark from the previous room.
    fn mark_notification_mode(&self, room: &RoomObject) {
        let Some(action) = self.imp().notify_action.get() else {
            return;
        };
        action.set_state(&UNKNOWN_MODE.to_variant());
        let Some(sdk_room) = room.room() else {
            return;
        };
        let action = action.downgrade();
        let row = self.downgrade();
        let room_id = sdk_room.room_id().to_owned();
        glib::spawn_future_local(async move {
            let mode = crate::support::runtime::spawn_tokio(async move {
                crate::matrix::room_notif_mode(&sdk_room).await
            })
            .await;
            let Ok(mode) = mode else {
                return;
            };
            // A recycled row may show another room by now.
            let still = row.upgrade().is_some_and(|row| {
                row.imp()
                    .bound_room
                    .borrow()
                    .as_ref()
                    .and_then(RoomObject::room)
                    .is_some_and(|room| room.room_id() == room_id)
            });
            if let Some(action) = action.upgrade().filter(|_| still) {
                action.set_state(&mode.index().to_variant());
            }
        });
    }
}

// The menu item already shows the new value. A refusal restores the previous mode.
fn set_notif_mode(row: &RoomRow, room: &RoomObject, mode: NotifMode) {
    let Some(sdk_room) = room.room() else {
        return;
    };
    let room_id = sdk_room.room_id().to_owned();
    crate::shell::room_prefs::set_notif(row, sdk_room, mode, move |row, held| {
        // A recycled row may show another room by now.
        let bound = row
            .imp()
            .bound_room
            .borrow()
            .as_ref()
            .and_then(RoomObject::room)
            .is_some_and(|room| room.room_id() == room_id);
        if !bound {
            return;
        }
        if let Some(action) = row.imp().notify_action.get() {
            action.set_state(&held.index().to_variant());
        }
    });
}
