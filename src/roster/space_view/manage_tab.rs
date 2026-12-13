//! The Manage tab of a space, for a user who can ban in at least one of its rooms. It covers users
//! to check, rooms with their risks, and bans. A switch shows them as a list, table or grid.

use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::SpaceView;
use crate::domain::space_manage::{self, Check, RoomFacts};
use crate::models::RoomObject;

#[derive(Debug)]
pub(crate) struct ManageData {
    pub rooms: Vec<RoomFacts>,
    pub checks: Vec<Check>,
    /// Rooms in the space that the user isn't in. Nobody here can see their members.
    pub not_in: usize,
    /// Children this read covered; Show More or a join triggers a new read.
    pub ids: std::collections::HashSet<String>,
    /// Joined rooms among `ids` at the read. A join or leave triggers a new read.
    pub joined: std::collections::HashSet<String>,
    /// Member lists came from the homeserver, not only this device.
    pub full: bool,
}

impl SpaceView {
    pub(super) fn connect_manage_tab(&self) {
        let imp = self.imp();
        imp.view_toggle
            .connect_active_name_notify(weak!(self as view, move |toggle| {
                if let Some(name) = toggle.active_name() {
                    view.imp().view_stack.set_visible_child_name(&name);
                }
            }));
        imp.bans_toggle
            .connect_toggled(weak!(self as view, move |toggle| view
                .imp()
                .bans_list
                .set_visible(toggle.is_active())));
        // Once, at construction. The views refill at each load.
        imp.rooms_table
            .connect_activate(weak!(self as view, move |table, position| {
                let id = table
                    .model()
                    .and_then(|model| model.item(position))
                    .and_downcast::<glib::BoxedAnyObject>()
                    .map(|boxed| boxed.borrow::<RoomFacts>().id.clone());
                if let Some(id) = id {
                    view.show_room(&id);
                }
            }));
        imp.member_grid
            .connect_activate(weak!(self as view, move |grid, position| {
                let user = grid
                    .model()
                    .and_then(|model| model.item(position))
                    .and_downcast::<glib::BoxedAnyObject>()
                    .map(|boxed| {
                        boxed
                            .borrow::<(String, String, Vec<Option<space_manage::Mark>>)>()
                            .0
                            .clone()
                    });
                if let Some(user) = user {
                    view.show_user(&user);
                }
            }));
        imp.detail_back
            .connect_clicked(weak!(self as view, move |_| view
                .imp()
                .manage_stack
                .set_visible_child_name("overview")));
    }

    pub(super) fn forget_manage(&self) {
        let imp = self.imp();
        imp.manage_load.bump();
        imp.manage.replace(None);
        imp.manage_stack.set_visible_child_name("overview");
        imp.bans_toggle.set_active(false);
    }

    /// Reads four rooms at a time. A user who lost power goes to Home with a toast. Page loads
    /// read local member lists for the badge meanwhile. `again` rereads after the user's change.
    pub(super) fn start_manage(&self, space: &RoomObject, again: bool) {
        let imp = self.imp();
        let Some(data) = imp.children.borrow().clone() else {
            // The page reloads and the next load reads Manage again.
            imp.manage.replace(None);
            return;
        };
        let Some(sdk_space) = space.room() else {
            return;
        };
        let client = sdk_space.client();
        let (rooms, not_in) = crate::matrix::space_joined_rooms(&client, &data.ids);
        let joined: std::collections::HashSet<String> = rooms
            .iter()
            .map(|room| room.room_id().to_string())
            .collect();
        let full = imp.sections.visible_child_name().as_deref() == Some("manage");
        let covered = imp.manage.borrow().as_ref().is_some_and(|manage| {
            manage.ids == data.ids && manage.joined == joined && (manage.full || !full)
        });
        if !again && covered {
            return;
        }
        let stamp = imp.manage_load.bump();
        let lists = crate::moderation::bot::list::list_rooms(&client);
        crate::support::widgets::on_tokio_ok(
            self,
            async move {
                if !crate::matrix::can_ban_in_any(&rooms).await {
                    return ManageData {
                        rooms: Vec::new(),
                        checks: Vec::new(),
                        not_in: 0,
                        ids: data.ids,
                        joined,
                        full,
                    };
                }
                let rooms = crate::matrix::manage_facts(rooms, full).await;
                // A list that failed is read again on the next visit to the tab.
                let full = full && rooms.iter().all(|room| room.members_read);
                let snapshot = crate::matrix::invite_risk::snapshot(&client, &lists).await;
                let checks = space_manage::to_check(&rooms, |user| snapshot.list_naming(user));
                ManageData {
                    rooms,
                    checks,
                    not_in,
                    ids: data.ids,
                    joined,
                    full,
                }
            },
            move |view, data| {
                if !view.imp().manage_load.is_current(stamp) {
                    return;
                }
                view.take_manage(data);
            },
        );
    }

    pub(super) fn take_manage(&self, data: ManageData) {
        let imp = self.imp();
        let can = data.rooms.iter().any(|room| room.can_ban);
        let was = imp.manage_page.is_visible();
        imp.manage_page.set_visible(can);
        if !can {
            imp.manage.replace(None);
            if was && imp.sections.visible_child_name().as_deref() == Some("manage") {
                imp.sections.set_visible_child_name("home");
                crate::support::widgets::toast_near(
                    self,
                    &gettextrs::gettext(
                        "You no longer have permission to ban members in this space.",
                    ),
                );
            }
            return;
        }
        let count = u32::try_from(data.checks.len()).unwrap_or(u32::MAX);
        imp.manage_page.set_badge_number(count);
        imp.manage_page.set_needs_attention(count > 0);
        let data = Rc::new(data);
        imp.manage.replace(Some(data.clone()));
        self.draw_manage_list(&data);
        self.fill_tables(&data);
    }

    fn draw_manage_list(&self, data: &ManageData) {
        let imp = self.imp();
        imp.check_list.remove_all();
        if data.checks.is_empty() {
            imp.check_list
                .append(&crate::support::widgets::note_row(&gettextrs::gettext(
                    "Nobody to check",
                )));
        }
        for check in &data.checks {
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(&check.name))
                .subtitle(glib::markup_escape_text(&space_manage::why_line(
                    &check.why,
                )))
                .activatable(true)
                .build();
            row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
            let user = check.user.clone();
            row.connect_activated(weak!(self as view, move |_| view.show_user(&user)));
            imp.check_list.append(&row);
        }
        let total = data.rooms.len() + data.not_in;
        let failed = data.rooms.iter().filter(|room| !room.members_read).count();
        imp.checked_label.set_label(&space_manage::checked_line(
            data.rooms.len() - failed,
            total,
            failed,
        ));
        imp.manage_rooms_list.remove_all();
        for room in &data.rooms {
            imp.manage_rooms_list.append(&self.manage_room_row(room));
        }
        let bans: usize = data.rooms.iter().map(|room| room.bans.len()).sum();
        imp.bans_heading
            .set_label(&gettextrs::gettext("Bans · {count}").replace("{count}", &bans.to_string()));
        imp.bans_list.remove_all();
        for room in &data.rooms {
            for ban in &room.bans {
                let name = room
                    .marks
                    .get(&ban.user)
                    .map_or(ban.user.clone(), |(name, _)| name.clone());
                let line = ban.reason.as_deref().map_or_else(
                    || room.name.clone(),
                    |reason| format!("{} · {reason}", room.name),
                );
                let row = adw::ActionRow::builder()
                    .title(glib::markup_escape_text(&name))
                    .subtitle(glib::markup_escape_text(&line))
                    .activatable(true)
                    .build();
                let user = ban.user.clone();
                row.connect_activated(weak!(self as view, move |_| view.show_user(&user)));
                imp.bans_list.append(&row);
            }
        }
    }

    fn manage_room_row(&self, room: &RoomFacts) -> adw::ActionRow {
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&room.name))
            .activatable(true)
            .build();
        let risks: Vec<String> = space_manage::risks(room)
            .into_iter()
            .map(space_manage::Risk::words)
            .collect();
        let line = if risks.is_empty() {
            crate::domain::counts::people(room.member_total)
        } else {
            risks.join(" · ")
        };
        let mark = gtk::Label::new(Some(&line));
        mark.add_css_class(if risks.is_empty() {
            "dimmed"
        } else {
            "warning"
        });
        mark.set_valign(gtk::Align::Center);
        row.add_suffix(&mark);
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        let id = room.id.clone();
        row.connect_activated(weak!(self as view, move |_| view.show_room(&id)));
        row
    }
}
