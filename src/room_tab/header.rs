//! Tab header: tools shared with the pane bar, the copy menu on the info line, and the topic.

use super::*;

pub(crate) fn release(widget: &impl IsA<gtk::Widget>) {
    let widget = widget.as_ref();
    let Some(parent) = widget.parent() else {
        return;
    };
    if let Some(bin) = parent.downcast_ref::<adw::Bin>() {
        bin.set_child(None::<&gtk::Widget>);
    } else if let Some(toolbar) = widget
        .ancestor(adw::ToolbarView::static_type())
        .and_downcast::<adw::ToolbarView>()
    {
        toolbar.remove(widget);
    } else {
        widget.unparent();
    }
}

impl RoomTab {
    /// The tab's own bar hides while the pane shows the tab.
    pub(crate) fn lend_tools(&self) -> gtk::Box {
        let imp = self.imp();
        let tools = imp.room_tools.get();
        release(&tools);
        imp.room_header.set_visible(false);
        tools
    }

    pub(crate) fn take_back_tools(&self) {
        let imp = self.imp();
        let tools = imp.room_tools.get();
        if tools.parent().as_ref() != Some(imp.tools_home.upcast_ref()) {
            release(&tools);
            imp.tools_home.set_child(Some(&tools));
        }
        imp.room_header.set_visible(true);
    }

    pub(crate) fn tools(&self) -> gtk::Box {
        self.imp().room_tools.get()
    }

    /// Reads the room when the menu opens, which shows a rename or new alias at once. The Menu key
    /// or Shift+F10 anywhere in the header also opens it, as the title can't take focus.
    pub(super) fn setup_copy_menu(&self) {
        let tab = self.downgrade();
        let places: [gtk::Widget; 2] = [
            self.imp().room_info.get().upcast(),
            self.imp().header_name.get().upcast(),
        ];
        for place in places {
            let tab = tab.clone();
            crate::shell::room_copy::attach(&place, move || {
                let tab = tab.upgrade()?;
                let room = tab.imp().room.borrow().clone()?;
                Some(crate::shell::room_copy::Handles::of(&room))
            });
        }
        let bar = self.imp().room_header.get().upcast::<gtk::Widget>();
        let info = self.imp().room_info.get().upcast::<gtk::Widget>();
        for place in [bar, info] {
            let tab = self.downgrade();
            crate::support::keys::on_menu_key(&place, move |_| {
                let Some(tab) = tab.upgrade() else {
                    return false;
                };
                let room = tab.imp().room.borrow().clone();
                let handles = room.as_ref().map(crate::shell::room_copy::Handles::of);
                let title = tab.imp().header_title.get();
                crate::shell::room_copy::pop_from_keyboard(title.upcast_ref(), handles.as_ref())
            });
        }
    }

    /// Names Settings and Leave by the kind: room, space or conversation.
    pub(super) fn name_kind_items(&self, room: &RoomObject) {
        let Some(menu) = self.imp().header_overflow.menu_model() else {
            return;
        };
        let kind = crate::shell::leave::LeaveKind::of(room);
        let section = |index: i32| {
            menu.item_link(index, gio::MENU_LINK_SECTION)
                .and_downcast::<gio::Menu>()
        };
        let last = menu.n_items() - 1;
        if let Some(settings) = section(last - 1) {
            settings.remove_all();
            let item = gio::MenuItem::new(Some(&kind.settings_label()), Some("room.settings"));
            item.set_attribute_value("accel", Some(&"<Alt>Return".to_variant()));
            settings.append_item(&item);
        }
        if let Some(leave) = section(last) {
            leave.remove_all();
            leave.append(Some(&kind.mnemonic_label()), Some("room.leave"));
        }
    }
}

impl RoomTab {
    /// [`Self::shutdown`] stops the watch.
    pub(super) fn watch_header_facts(&self, room: &RoomObject) {
        let Some(sdk_room) = room.room() else {
            return;
        };
        let weak = self.downgrade();
        let handle = glib::spawn_future_local(async move {
            let Ok(mut facts) = crate::support::runtime::spawn_tokio(async move {
                crate::matrix::watch_header(sdk_room)
            })
            .await
            else {
                return;
            };
            let mut last: Option<crate::matrix::HeaderFacts> = None;
            while let Some(now) = facts.recv().await {
                let Some(tab) = weak.upgrade() else {
                    break;
                };
                tab.apply_header_facts(&now, last.as_ref());
                last = Some(now);
            }
        });
        if let Some(previous) = self.imp().facts_watch.replace(Some(handle)) {
            previous.abort();
        }
    }

    /// `last` is `None` on the first call, where `new` already set the topic. A join or leave
    /// changes only the count, so the topic isn't parsed again.
    pub(super) fn apply_header_facts(
        &self,
        facts: &crate::matrix::HeaderFacts,
        last: Option<&crate::matrix::HeaderFacts>,
    ) {
        let imp = self.imp();
        // An unknown state shows no lock, and doesn't claim the room is unencrypted either.
        let encrypted = facts.encrypted == Some(true);
        imp.header_lock.set_visible(encrypted);
        imp.chat_view.set_encrypted(facts.encrypted);
        if let Some(action) = imp.invite_action.get() {
            action.set_enabled(facts.can_invite);
        }
        let Some(last) = last else {
            return;
        };
        let direct = imp
            .room
            .borrow()
            .as_ref()
            .is_some_and(RoomObject::is_direct);
        if direct {
            return;
        }
        if last.topic != facts.topic {
            self.refresh_header_topic();
        } else if last.members != facts.members {
            let topic = imp.header_topic_full.label();
            self.set_header_topic(&member_prefix(facts.members), &topic);
        }
    }

    /// Follows the parent space, which can resolve after the tab opens.
    pub(super) fn setup_space_crumb(&self, room: &RoomObject) {
        self.refresh_space_crumb(room);
        let handler = self.downgrade();
        self.hold_badge_handler(room.connect_parent_space_id_notify(move |room| {
            if let Some(tab) = handler.upgrade() {
                tab.refresh_space_crumb(room);
            }
        }));
        self.imp()
            .header_space_button
            .connect_clicked(weak!(self as tab, move |_| {
                let space_id = tab
                    .imp()
                    .room
                    .borrow()
                    .as_ref()
                    .map(RoomObject::parent_space_id)
                    .unwrap_or_default();
                if !space_id.is_empty() {
                    tab.activate_action("app.open-space", Some(&space_id.to_variant()))
                        .ok();
                }
            }));
    }

    pub(super) fn refresh_space_crumb(&self, room: &RoomObject) {
        let imp = self.imp();
        let space_id = room.parent_space_id();
        let space_name = room.parent_space_name();
        if space_id.is_empty() {
            imp.header_space_button.set_visible(false);
            return;
        }
        for class in crate::domain::space_color::SPACE_COLOR_CLASSES {
            imp.header_space_dot.remove_css_class(class);
        }
        imp.header_space_dot
            .add_css_class(crate::domain::space_color::space_color_class(&space_id));
        imp.header_space_label.set_label(&space_name);
        crate::support::widgets::name_control(
            &*imp.header_space_button,
            &space_crumb_name(&space_name),
        );
        imp.header_space_button.set_visible(true);
    }

    pub(super) fn setup_header_profile(&self, room: &RoomObject) {
        let imp = self.imp();
        imp.header_profile_button.set_sensitive(true);

        if !room.is_direct() {
            crate::support::widgets::name_control(
                &*imp.header_profile_button,
                &gettextrs::gettext("Room Settings"),
            );
            imp.header_profile_button
                .connect_clicked(weak!(self as tab, move |_| {
                    let room = tab.imp().room.borrow().clone();
                    if let Some(room) = room {
                        tab.open_settings(&room);
                    }
                }));
            return;
        }

        let Some(sdk_room) = room.room() else { return };
        let Some(partner) = crate::matrix::dm_partner(&sdk_room) else {
            return;
        };
        let escaped = glib::markup_escape_text(partner.as_str());
        imp.header_topic.set_markup(&escaped);
        imp.header_topic_full.set_markup(&escaped);
        imp.header_topic_button.set_visible(true);
        let partner = partner.to_string();
        imp.header_profile_button
            .connect_clicked(weak!(self as tab, move |_| {
                let room = tab.imp().room.borrow().as_ref().and_then(RoomObject::room);
                if let Some(room) = room {
                    crate::new_conversation::present_profile(
                        &tab,
                        &room.client(),
                        &partner,
                        Some(room),
                    );
                }
            }));
    }

    pub(crate) fn title(&self) -> String {
        let name = self
            .imp()
            .room
            .borrow()
            .as_ref()
            .map(RoomObject::display_name)
            .unwrap_or_default();
        if self.is_thread() {
            return gettextrs::gettext("Thread · {room}").replace("{room}", &name);
        }
        name
    }

    pub(super) fn refresh_header_topic(&self) {
        let room = self.imp().room.borrow().clone();
        let Some(room) = room
            .filter(|room| !room.is_direct())
            .as_ref()
            .and_then(RoomObject::room)
        else {
            return;
        };
        let members = member_prefix(room.active_members_count());
        let plain_topic = room.topic().unwrap_or_default();
        self.set_header_topic(&members, &crate::models::topic_to_pango(&plain_topic));

        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::formatted_topic(&room).await },
            move |tab, html| {
                // A direct message shows the other user's ID on the topic line, so a late topic
                // is stale there. A reply for a topic that has since changed is stale too.
                let room = tab.imp().room.borrow().clone();
                let stale = room.as_ref().is_none_or(|room| {
                    room.is_direct()
                        || room
                            .room()
                            .and_then(|room| room.topic())
                            .unwrap_or_default()
                            != plain_topic
                });
                if stale {
                    return;
                }
                if let Some(html) = html {
                    tab.show_late_topic(&html);
                }
            },
        );
    }

    /// Shows a topic that arrived late, with the member count as of now.
    pub(super) fn show_late_topic(&self, html: &str) {
        let markup = crate::models::topic_to_pango(html);
        if markup.is_empty() {
            return;
        }
        let members = self.imp().header_members.borrow().clone();
        self.set_header_topic(&members, &markup);
    }

    pub(super) fn set_header_topic(&self, members: &str, topic_pango: &str) {
        let imp = self.imp();
        imp.header_members.replace(members.to_owned());
        let prefix = glib::markup_escape_text(members);
        let markup = match (members.is_empty(), topic_pango.is_empty()) {
            (true, true) => String::new(),
            (false, true) => prefix.to_string(),
            (true, false) => topic_pango.to_owned(),
            (false, false) => format!("{prefix} · {topic_pango}"),
        };
        imp.header_topic.set_markup(&markup);
        imp.header_topic_full.set_markup(topic_pango);
        imp.header_topic_button.set_visible(!markup.is_empty());
        imp.header_topic_button
            .set_sensitive(!topic_pango.is_empty());
    }
}

// The label ellipsizes, so the control's accessible name is bounded here.
const CRUMB_NAME_CHARS: usize = 64;

fn space_crumb_name(space: &str) -> String {
    let space = crate::support::chars::prefix(space.trim(), CRUMB_NAME_CHARS);
    if space.is_empty() {
        return gettextrs::gettext("Open space");
    }
    gettextrs::gettext("Open {space}").replace("{space}", space)
}

#[cfg(test)]
mod crumb_tests {
    use super::space_crumb_name;

    #[test]
    fn space_crumb_named_and_bounded() {
        assert_eq!(space_crumb_name("Garden"), "Open Garden");
        assert_eq!(space_crumb_name("  "), "Open space");
        let long = "x".repeat(500);
        assert!(space_crumb_name(&long).chars().count() < 100);
    }
}
