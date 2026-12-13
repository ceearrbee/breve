use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gio;
use matrix_sdk::ruma::OwnedServerName;

use super::RoomDirectoryDialog;
use crate::domain::directory::sort::Sort;
use crate::domain::directory::tags::row_tags;
use crate::domain::directory::Kind;
use crate::models::directory_room::{DirectoryRoom, Item};
use crate::support::widgets::{keep_parts, kept_parts, list_item};

// Avatar edge of a row, in pixels.
const ROW_AVATAR: i32 = 32;
const BINDING: &str = "breve-directory-row-binding";
const GROUP: &str = "directory";

impl RoomDirectoryDialog {
    pub(super) fn setup_controls(&self) {
        let imp = self.imp();
        let weak = self.downgrade();
        let again: std::rc::Rc<dyn Fn()> = std::rc::Rc::new(crate::support::debounce::settle(
            super::DEBOUNCE_MS,
            move || {
                if let Some(dialog) = weak.upgrade() {
                    dialog.run_field();
                }
            },
        ));
        let run = std::rc::Rc::clone(&again);
        let weak = self.downgrade();
        imp.field.connect_search_changed(move |field| {
            let quiet = weak.upgrade().is_some_and(|dialog| {
                let text = field.text();
                dialog.imp().quiet_text.borrow_mut().take().as_deref() == Some(text.as_str())
            });
            if !quiet {
                run();
            }
        });
        imp.field
            .connect_activate(weak!(self as dialog, move |_| dialog.field_activated()));
        imp.again.set(again).ok();
        imp.kind
            .connect_active_name_notify(weak!(self as dialog, move |group| {
                let kind = match group.active_name().as_deref() {
                    Some("rooms") => Kind::Rooms,
                    Some("spaces") => Kind::Spaces,
                    _ => Kind::All,
                };
                dialog.imp().state.borrow_mut().kind = kind;
                dialog.run_field();
            }));
        imp.clear_button
            .connect_clicked(weak!(self as dialog, move |_| dialog.clear_filters()));
        self.install_menus();
        crate::support::widgets::settings_listener_for(
            self,
            "the room listings of Join a Room",
            &["directory-listings-off"],
            weak!(self as dialog, move |_| dialog.listings_changed()),
        );
    }

    // Offers the menu again after a listing switch changed. A selected listing that is now off
    // reverts to the user's homeserver.
    fn listings_changed(&self) {
        let chosen = self
            .imp()
            .state
            .borrow()
            .server
            .as_ref()
            .map(ToString::to_string);
        self.fill_servers(0);
        let servers = self.imp().state.borrow().servers.clone();
        if let Some(at) = chosen.and_then(|name| servers.iter().position(|seen| *seen == name)) {
            self.fill_servers(at);
        } else if self.imp().state.borrow().server.is_some() {
            let own = servers.first().cloned().unwrap_or_default();
            self.server_chosen(&own);
        }
    }

    // Enter in the field runs the typed alias or ID action, else goes to the first room.
    fn field_activated(&self) {
        let text = self.imp().field.text().to_string();
        let what = super::list::enter(&text, &self.imp().state.borrow());
        match what {
            super::list::Enter::Act => {
                self.selection().set_selected(0);
                self.run_primary();
                return;
            }
            super::list::Enter::LookUp => {
                self.imp().pending_enter.replace(Some(text));
                self.run_field();
                return;
            }
            super::list::Enter::Search => {
                self.run_field();
                return;
            }
            super::list::Enter::FocusFirst => {}
        }
        let first = (0..self.store().n_items()).find(|at| {
            self.store()
                .item(*at)
                .and_downcast::<DirectoryRoom>()
                .is_some_and(|row| row.room().is_some())
        });
        if let Some(at) = first {
            self.selection().set_selected(at);
            self.imp()
                .list
                .scroll_to(at, gtk::ListScrollFlags::FOCUS, None);
        }
    }

    fn install_menus(&self) {
        let group = gio::SimpleActionGroup::new();
        for (name, apply) in [
            (
                "readable",
                set_readable as fn(&mut crate::domain::directory::filter::Filters, bool),
            ),
            ("guests", set_guests),
            ("hide-replaced", set_hide_replaced),
        ] {
            let action = gio::SimpleAction::new_stateful(name, None, &false.to_variant());
            action.connect_change_state(weak!(self as dialog, move |action, value| {
                let on = value.and_then(glib::Variant::get::<bool>).unwrap_or(false);
                action.set_state(&on.to_variant());
                apply(&mut dialog.imp().state.borrow_mut().filters, on);
                dialog.refill();
            }));
            group.add_action(&action);
        }
        let sort = gio::SimpleAction::new_stateful(
            "sort",
            Some(glib::VariantTy::STRING),
            &Sort::default().id().to_variant(),
        );
        sort.connect_change_state(weak!(self as dialog, move |action, value| {
            let Some(id) = value.and_then(glib::Variant::get::<String>) else {
                return;
            };
            action.set_state(&id.to_variant());
            dialog.imp().state.borrow_mut().sort = Sort::from_id(&id);
            dialog.refill();
        }));
        group.add_action(&sort);
        let server = gio::SimpleAction::new_stateful(
            "server",
            Some(glib::VariantTy::STRING),
            &String::new().to_variant(),
        );
        server.connect_change_state(weak!(self as dialog, move |action, value| {
            let Some(name) = value.and_then(glib::Variant::get::<String>) else {
                return;
            };
            action.set_state(&name.to_variant());
            dialog.server_chosen(&name);
        }));
        group.add_action(&server);
        self.add_network_action(&group);
        let add = gio::SimpleAction::new("add-server", None);
        add.connect_activate(weak!(self as dialog, move |_, _| dialog.ask_for_server()));
        group.add_action(&add);
        let forget = gio::SimpleAction::new("forget-server", None);
        forget.set_enabled(false);
        forget.connect_activate(weak!(self as dialog, move |_, _| dialog.forget_server()));
        group.add_action(&forget);
        self.insert_action_group(GROUP, Some(&group));
        self.imp().menu_actions.set(group).ok();

        let filters = gio::Menu::new();
        filters.append(
            Some(&gettextrs::gettext("Readable Before Joining")),
            Some("directory.readable"),
        );
        filters.append(
            Some(&gettextrs::gettext("Guests Can Join")),
            Some("directory.guests"),
        );
        filters.append(
            Some(&gettextrs::gettext("Hide Replaced Rooms")),
            Some("directory.hide-replaced"),
        );
        self.imp().filters_button.set_menu_model(Some(&filters));
        let sorts = gio::Menu::new();
        for choice in Sort::ALL {
            let item = gio::MenuItem::new(Some(&choice.label()), None);
            item.set_action_and_target_value(
                Some("directory.sort"),
                Some(&choice.id().to_variant()),
            );
            sorts.append_item(&item);
        }
        self.imp().sort_button.set_menu_model(Some(&sorts));
    }

    /// The user's homeserver leads.
    pub(super) fn fill_servers(&self, selected: usize) {
        let Some(client) = self.client() else {
            return;
        };
        let own = client
            .user_id()
            .map(|user| user.server_name().to_string())
            .unwrap_or_default();
        let room_servers: Vec<String> = client
            .joined_rooms()
            .iter()
            .filter_map(|room| room.room_id().server_name().map(ToString::to_string))
            .collect();
        let off = crate::settings::directory_listings_off();
        let fixed = crate::domain::directory_servers::offered(
            crate::domain::directory_servers::choices(
                &own,
                &crate::domain::directory_servers::featured_on(&off),
                &room_servers,
                &[],
            ),
            &off,
        );
        self.imp().state.borrow_mut().fixed_servers = fixed;
        let servers = crate::domain::directory_servers::offered(
            crate::domain::directory_servers::choices(
                &own,
                &crate::domain::directory_servers::featured_on(&off),
                &room_servers,
                &crate::settings::directory_servers(),
            ),
            &off,
        );
        let menu = gio::Menu::new();
        let choices = gio::Menu::new();
        for (at, name) in servers.iter().enumerate() {
            let label = if at == 0 {
                gettextrs::gettext("{server} (Your Server)").replace("{server}", name)
            } else {
                name.clone()
            };
            let item = gio::MenuItem::new(Some(&label), None);
            item.set_action_and_target_value(Some("directory.server"), Some(&name.to_variant()));
            choices.append_item(&item);
        }
        menu.append_section(None, &choices);
        if let Some(networks) = self.network_section() {
            let title = gettextrs::gettext("{server} Networks")
                .replace("{server}", servers.first().map_or("", String::as_str));
            menu.append_section(Some(&title), &networks);
        }
        let add = gio::Menu::new();
        add.append(
            Some(&gettextrs::gettext("Add a Server…")),
            Some("directory.add-server"),
        );
        add.append(
            Some(&gettextrs::gettext("Remove Server")),
            Some("directory.forget-server"),
        );
        add.append(
            Some(&gettextrs::gettext("Manage Your Rooms…")),
            Some("app.manage-rooms"),
        );
        menu.append_section(None, &add);
        self.imp().server_button.set_menu_model(Some(&menu));
        let chosen = servers.get(selected).cloned().unwrap_or_default();
        let label = self
            .network_button_label()
            .unwrap_or_else(|| chosen.clone());
        self.imp().server_button.set_label(&label);
        self.set_server_mark(&chosen);
        self.imp().state.borrow_mut().servers = servers;
    }

    pub(super) fn set_server_mark(&self, name: &str) {
        if let Some(action) = self.server_action() {
            action.set_state(&name.to_variant());
        }
        self.server_shown(name);
    }

    // Only a server that the user added, and that no other source offers, can be forgotten. The
    // button also names the server for a screen reader.
    fn server_shown(&self, name: &str) {
        let added = crate::domain::directory_servers::forgettable(
            name,
            &crate::settings::directory_servers(),
            &self.imp().state.borrow().fixed_servers,
        );
        if let Some(forget) = self
            .imp()
            .menu_actions
            .get()
            .and_then(|group| crate::support::actions::simple_action(group, "forget-server"))
        {
            forget.set_enabled(added);
        }
        // The button shows a network name while a network is selected.
        let shown = self
            .imp()
            .server_button
            .label()
            .map_or_else(|| name.to_owned(), |label| label.to_string());
        let label = gettextrs::gettext("Public rooms on {server}").replace("{server}", &shown);
        self.imp()
            .server_button
            .update_property(&[gtk::accessible::Property::Label(&label)]);
    }

    // Removes the selected server from the recent list and goes back to the user's homeserver.
    fn forget_server(&self) {
        let Some(chosen) = self
            .server_action()
            .and_then(|action| action.state())
            .and_then(|state| state.get::<String>())
        else {
            return;
        };
        crate::settings::set_directory_servers(&crate::domain::directory_servers::forget(
            &crate::settings::directory_servers(),
            &chosen,
        ));
        self.fill_servers(0);
        let own = self.imp().state.borrow().servers.first().cloned();
        if let Some(own) = own {
            self.server_chosen(&own);
        }
    }

    fn server_action(&self) -> Option<gio::SimpleAction> {
        crate::support::actions::simple_action(self.imp().menu_actions.get()?, "server")
    }

    // The first server is the user's homeserver.
    fn server_chosen(&self, name: &str) {
        let own = self.imp().state.borrow().servers.first().cloned();
        let server = (own.as_deref() != Some(name))
            .then(|| OwnedServerName::try_from(name).ok())
            .flatten();
        self.imp().server_button.set_label(name);
        self.server_shown(name);
        let had_network = self.imp().state.borrow_mut().network.take().is_some();
        self.set_network_mark("");
        if self.imp().state.borrow().server == server && !had_network {
            return;
        }
        self.imp().state.borrow_mut().server = server;
        self.run_field();
    }

    fn ask_for_server(&self) {
        let entry = adw::EntryRow::builder()
            .title(gettextrs::gettext("Server name"))
            .input_hints(crate::support::widgets::IDENTIFIER)
            .activates_default(true)
            .build();
        let dialog = adw::AlertDialog::builder()
            .heading(gettextrs::gettext("Add a Server"))
            .body(gettextrs::gettext(
                "Enter a server domain to list its public rooms.",
            ))
            .extra_child(&crate::support::password_dialog::field_list(&[
                entry.upcast_ref()
            ]))
            .default_response("add")
            .close_response("cancel")
            .build();
        dialog.add_responses(&[
            ("cancel", &gettextrs::gettext("Cancel")),
            ("add", &gettextrs::gettext("Add")),
        ]);
        dialog.set_response_appearance("add", adw::ResponseAppearance::Suggested);
        dialog.set_response_enabled("add", false);
        entry.connect_changed(weak!(dialog, move |entry| dialog
            .set_response_enabled("add", !entry.text().trim().is_empty())));
        dialog.connect_response(
            None,
            glib::clone!(
                #[weak(rename_to = directory)]
                self,
                #[weak]
                entry,
                move |_, response| {
                    let server = (response == "add")
                        .then(|| crate::domain::directory_servers::parse_server(&entry.text()))
                        .flatten();
                    directory.server_added(server);
                }
            ),
        );
        crate::support::dialog::close_on_ctrl_w(&dialog);
        dialog.present(Some(self));
    }

    fn server_added(&self, server: Option<OwnedServerName>) {
        let Some(server) = server else {
            return;
        };
        let recent = crate::domain::directory_servers::remember(
            &crate::settings::directory_servers(),
            server.as_str(),
        );
        crate::settings::set_directory_servers(&recent);
        self.fill_servers(0);
        let at = self
            .imp()
            .state
            .borrow()
            .servers
            .iter()
            .position(|seen| seen == server.as_str())
            .unwrap_or(0);
        self.fill_servers(at);
        self.server_chosen(server.as_str());
    }

    fn clear_filters(&self) {
        for name in ["readable", "guests", "hide-replaced"] {
            if let Some(group) = self.imp().menu_actions.get() {
                group.change_action_state(name, &false.to_variant());
            }
        }
        self.imp().state.borrow_mut().filters =
            crate::domain::directory::filter::Filters::default();
        self.imp().kind.set_active_name(Some("all"));
        self.refill();
    }

    pub(super) fn update_dots(&self) {
        let imp = self.imp();
        let (filters, sort) = {
            let state = imp.state.borrow();
            (state.filters.any(), state.sort != Sort::default())
        };
        imp.filters_dot.set_visible(filters);
        imp.sort_dot.set_visible(sort);
        let name = |base: String, on: bool| {
            if on {
                gettextrs::gettext("{menu}, a choice is active").replace("{menu}", &base)
            } else {
                base
            }
        };
        imp.filters_button
            .update_property(&[gtk::accessible::Property::Label(&name(
                gettextrs::gettext("Filters"),
                filters,
            ))]);
        imp.sort_button
            .update_property(&[gtk::accessible::Property::Label(&name(
                gettextrs::gettext("Sort"),
                sort,
            ))]);
    }
}

fn set_readable(filters: &mut crate::domain::directory::filter::Filters, on: bool) {
    filters.readable = on;
}

fn set_guests(filters: &mut crate::domain::directory::filter::Filters, on: bool) {
    filters.guests = on;
}

fn set_hide_replaced(filters: &mut crate::domain::directory::filter::Filters, on: bool) {
    filters.hide_replaced = on;
}

pub(crate) fn row_label(row: &DirectoryRoom) -> String {
    let Some(room) = row.room() else {
        return String::new();
    };
    let mut parts = vec![
        room.display_name.clone(),
        crate::domain::counts::members(room.members),
    ];
    parts.extend(
        row_tags(&room, row.context())
            .into_iter()
            .map(crate::domain::directory::tags::Tag::label),
    );
    if !room.topic.trim().is_empty() {
        parts.push(crate::models::one_line(crate::support::chars::prefix(
            &room.topic,
            200,
        )));
    }
    parts.join(", ")
}

/// A section heading, or a room row with avatar, name, tags, and a dim line of count and topic.
pub(super) fn row_factory(dialog: &RoomDirectoryDialog) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let parts = RowParts::new();
        list_item(item).set_child(Some(&parts.root));
        keep_parts(list_item(item), parts);
    });
    factory.connect_bind(weak!(dialog, move |_, item| {
        let item = list_item(item);
        let (Some(parts), Some(row)) = (
            kept_parts::<RowParts>(item),
            item.item().and_downcast::<DirectoryRoom>(),
        ) else {
            return;
        };
        unbind(item);
        match row.item() {
            Item::Heading(text) => {
                item.set_selectable(false);
                item.set_activatable(false);
                parts.show_heading(&text);
            }
            Item::Room { .. } => {
                item.set_selectable(true);
                item.set_activatable(true);
                parts.show_room(&row);
                if let Some(client) = dialog.client() {
                    row.load_avatar(&client);
                }
                let binding = row
                    .bind_property("avatar", &parts.avatar, "custom-image")
                    .sync_create()
                    .build();
                // A new ban tag, a join or a summary changes the row in place.
                let handler = row.connect_version_notify(glib::clone!(
                    #[weak]
                    item,
                    move |row| {
                        if let Some(parts) = kept_parts::<RowParts>(&item) {
                            parts.show_room(row);
                        }
                    }
                ));
                let bound = Bound {
                    binding,
                    row,
                    handler: Some(handler),
                };
                // SAFETY: `BINDING` is private to this module, and every read takes it as
                // `Bound`, the type stored here.
                unsafe { item.set_data(BINDING, bound) };
            }
        }
    }));
    factory.connect_unbind(|_, item| unbind(list_item(item)));
    factory
}

struct Bound {
    binding: glib::Binding,
    row: DirectoryRoom,
    handler: Option<glib::SignalHandlerId>,
}

fn unbind(item: &gtk::ListItem) {
    // SAFETY: the bind stores only `Bound` under `BINDING`.
    if let Some(mut bound) = unsafe { item.steal_data::<Bound>(BINDING) } {
        bound.binding.unbind();
        if let Some(handler) = bound.handler.take() {
            bound.row.disconnect(handler);
        }
    }
}

#[derive(Clone)]
struct RowParts {
    root: gtk::Box,
    heading: gtk::Label,
    body: gtk::Box,
    avatar: adw::Avatar,
    name: gtk::Label,
    tags: gtk::Box,
    line: gtk::Label,
}

impl RowParts {
    fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let heading = gtk::Label::builder()
            .xalign(0.0)
            .margin_top(8)
            .accessible_role(gtk::AccessibleRole::Heading)
            .css_classes(["heading", "directory-heading"])
            .build();
        let body = gtk::Box::builder()
            .spacing(10)
            .margin_top(2)
            .margin_bottom(2)
            .build();
        let avatar = adw::Avatar::new(ROW_AVATAR, None, true);
        avatar.add_css_class("room-avatar");
        avatar.set_valign(gtk::Align::Center);
        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let name = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let tags = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        top.append(&name);
        top.append(&tags);
        let line = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["dimmed", "caption"])
            .build();
        text.append(&top);
        text.append(&line);
        body.append(&avatar);
        body.append(&text);
        root.append(&heading);
        root.append(&body);
        Self {
            root,
            heading,
            body,
            avatar,
            name,
            tags,
            line,
        }
    }

    fn show_heading(&self, text: &str) {
        self.heading.set_label(text);
        self.heading.set_visible(true);
        self.body.set_visible(false);
        self.root
            .update_property(&[gtk::accessible::Property::Label(text)]);
    }

    fn show_room(&self, row: &DirectoryRoom) {
        let Some(room) = row.room() else {
            return;
        };
        self.heading.set_visible(false);
        self.body.set_visible(true);
        self.avatar.set_text(Some(&room.display_name));
        self.name.set_label(&room.display_name);
        crate::support::widgets::empty_box(&self.tags);
        for tag in row_tags(&room, row.context()) {
            let label = gtk::Label::new(Some(&tag.label()));
            label.add_css_class("directory-tag");
            label.add_css_class(tag.css_class());
            label.add_css_class("caption");
            self.tags.append(&label);
        }
        let count = crate::domain::counts::members(room.members);
        let topic = crate::models::one_line(crate::support::chars::prefix(&room.topic, 200));
        let line = match (
            row.is_lookup_result() && room.members == 0,
            topic.is_empty(),
        ) {
            // A room that no summary described shows its ID.
            (true, _) => room.room_id.to_string(),
            (false, true) => count,
            (false, false) => format!("{count} · {topic}"),
        };
        self.line.set_label(&line);
        self.root
            .update_property(&[gtk::accessible::Property::Label(&row_label(row))]);
    }
}
