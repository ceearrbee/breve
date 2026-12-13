use adw::prelude::*;

use super::{clear, Data};
use crate::domain::directory::join_action::JoinPlan;
use crate::domain::directory::tags::tags;
use crate::domain::directory::Membership;
use crate::room_directory::RoomDirectoryDialog;

// Avatar edge in the header, in pixels.
const HEADER_AVATAR: i32 = 64;

impl RoomDirectoryDialog {
    pub(super) fn render_header(&self, slot: &gtk::Box, data: &Data, plan: &JoinPlan) {
        clear(slot);
        let room = &data.room;
        let top = gtk::Box::builder().spacing(12).build();
        let avatar = adw::Avatar::new(HEADER_AVATAR, Some(&room.display_name), true);
        avatar.add_css_class("room-avatar");
        avatar.set_valign(gtk::Align::Start);
        if let Some(paintable) = self.row_avatar(room) {
            avatar.set_custom_image(Some(&paintable));
        }
        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .build();
        let name = crate::support::widgets::heading_label(&room.display_name, 1);
        name.add_css_class("title-2");
        name.set_xalign(0.0);
        name.set_wrap(true);
        text.append(&name);
        let alias_or_room_id = room
            .alias
            .as_ref()
            .map_or_else(|| room.room_id.to_string(), ToString::to_string);
        let alias_box = gtk::Box::builder().spacing(4).build();
        let address = gtk::Label::builder()
            .label(&alias_or_room_id)
            .xalign(0.0)
            .selectable(true)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .css_classes(["dimmed"])
            .build();
        let copy = gtk::Button::from_icon_name("edit-copy-symbolic");
        copy.add_css_class("flat");
        crate::support::widgets::name_control(&copy, &gettextrs::gettext("Copy Address"));
        copy.connect_clicked(weak!(self as dialog, move |button| {
            button.clipboard().set_text(&alias_or_room_id);
            dialog.toast(&gettextrs::gettext("Address copied"));
        }));
        alias_box.append(&address);
        alias_box.append(&copy);
        text.append(&alias_box);
        let mut line = vec![crate::domain::counts::members(room.members)];
        line.extend(
            tags(room, data.context)
                .into_iter()
                .map(crate::domain::directory::tags::Tag::label),
        );
        text.append(&super::note(&line.join(" · ")));
        top.append(&avatar);
        top.append(&text);
        slot.append(&top);
        slot.append(&self.action_row(plan, data));
        if let Some(reason) = data.failure.clone().or_else(|| plan.primary.reason()) {
            let label = super::note(&reason);
            if data.failure.is_some() {
                label.remove_css_class("dimmed");
                label.add_css_class("error");
            }
            slot.append(&label);
        }
    }

    // Reuses the avatar the list row loaded, if it has one.
    fn row_avatar(
        &self,
        room: &crate::domain::directory::PublicRoom,
    ) -> Option<gtk::gdk::Paintable> {
        self.selection()
            .selected_item()
            .and_downcast::<crate::models::directory_room::DirectoryRoom>()
            .filter(|row| row.room().is_some_and(|r| r.room_id == room.room_id))
            .and_then(|row| row.avatar())
    }

    fn action_row(&self, plan: &JoinPlan, data: &Data) -> gtk::Box {
        let row = gtk::Box::builder().spacing(6).margin_top(6).build();
        let primary = gtk::Button::with_label(&plan.primary.label());
        primary.set_sensitive(plan.primary.enabled() && !data.busy);
        if plan.primary.enabled() {
            primary.add_css_class("suggested-action");
        }
        primary.update_property(&[gtk::accessible::Property::Label(&format!(
            "{}, {}",
            plan.primary.label(),
            data.room.display_name
        ))]);
        if let Some(reason) = plan.primary.reason() {
            primary.update_property(&[gtk::accessible::Property::Description(&reason)]);
        }
        primary.connect_clicked(weak!(self as dialog, move |_| dialog.run_primary()));
        if data.busy {
            let spinner = adw::Spinner::new();
            row.append(&spinner);
        }
        row.append(&primary);
        if plan.join_old_room {
            let old = gtk::Button::with_label(&gettextrs::gettext("Join Old Room"));
            old.set_sensitive(!data.busy);
            old.connect_clicked(weak!(self as dialog, move |_| dialog.join_old_room()));
            row.append(&old);
        }
        let link = gtk::Button::with_label(&gettextrs::gettext("Copy Link"));
        link.connect_clicked(weak!(self as dialog, move |_| dialog.copy_link()));
        row.append(&link);
        let menu = gtk::gio::Menu::new();
        menu.append(
            Some(&gettextrs::gettext("Copy Room ID")),
            Some("room-details.copy-id"),
        );
        menu.append(
            Some(&gettextrs::gettext("Report Room…")),
            Some("room-details.report"),
        );
        let more = gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .menu_model(&menu)
            .css_classes(["flat"])
            .build();
        crate::support::widgets::name_control(&more, &gettextrs::gettext("More Actions"));
        row.append(&more);
        self.install_details_actions(&row);
        row
    }
}

pub(super) fn render_banners(slot: &gtk::Box, data: &Data) {
    clear(slot);
    for (text, tone) in banners(data) {
        let banner = gtk::Box::builder().spacing(8).build();
        banner.add_css_class("directory-banner");
        banner.add_css_class(tone);
        let icon = gtk::Image::from_icon_name(if tone == "directory-banner-ban" {
            "dialog-warning-symbolic"
        } else {
            "dialog-information-symbolic"
        });
        icon.set_valign(gtk::Align::Start);
        let label = gtk::Label::builder()
            .label(&text)
            .xalign(0.0)
            .wrap(true)
            .hexpand(true)
            .build();
        banner.append(&icon);
        banner.append(&label);
        slot.append(&banner);
    }
}

/// A ban list comes first, in red.
pub(crate) fn banners(data: &Data) -> Vec<(String, &'static str)> {
    let mut out = Vec::new();
    for hit in data.hits.iter().take(3) {
        let text = match &hit.reason {
            Some(reason) => gettextrs::gettext("Listed on ban list {list}: {reason}")
                .replace("{list}", &hit.list)
                .replace("{reason}", reason),
            None => gettextrs::gettext("Listed on ban list {list}.").replace("{list}", &hit.list),
        };
        out.push((text, "directory-banner-ban"));
    }
    if data
        .read_state()
        .is_some_and(|state| state.replacement.is_some())
        || data.context.replaced
    {
        out.push((
            gettextrs::gettext("This room has been upgraded to a newer room."),
            "directory-banner-note",
        ));
    }
    let membership = data.summary().and_then(|summary| summary.membership);
    // A ban and a knock already say why under the button.
    let words = match membership {
        Some(Membership::Leave) => Some(gettextrs::gettext("You left this room.")),
        Some(Membership::Invite) => Some(gettextrs::gettext("You have an invite to this room.")),
        _ => None,
    };
    if let Some(words) = words {
        out.push((words, "directory-banner-note"));
    }
    out
}
