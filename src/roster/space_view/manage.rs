//! A space manager can mark a room suggested or remove it. A suggested room leads the unjoined
//! rooms for a member.

use adw::prelude::*;
use adw::subclass::prelude::*;

use gtk::gio;

use super::SpaceView;

const CHILD_GROUP: &str = "child";

fn child_menu() -> gio::Menu {
    let menu = gio::Menu::new();
    let moves = gio::Menu::new();
    moves.append(Some(&gettextrs::gettext("Move _Up")), Some("child.move-up"));
    moves.append(
        Some(&gettextrs::gettext("Move _Down")),
        Some("child.move-down"),
    );
    moves.append(
        Some(&gettextrs::gettext("_Suggest to Members")),
        Some("child.suggest"),
    );
    menu.append_section(None, &moves);
    let end = gio::Menu::new();
    end.append(
        Some(&gettextrs::gettext("_Remove from Space…")),
        Some("child.remove"),
    );
    menu.append_section(None, &end);
    menu
}

impl SpaceView {
    /// A manager gets one menu button with Move Up, Move Down, Suggest to Members and Remove.
    /// Anyone who can see the page sees a mark on a suggested room.
    pub(super) fn add_manage_controls(&self, row: &adw::ActionRow, child_id: &str) {
        let suggested = self.imp().suggested.borrow().contains(child_id);
        if suggested {
            let mark = gtk::Label::new(Some(&gettextrs::gettext("Suggested")));
            mark.set_valign(gtk::Align::Center);
            mark.add_css_class("dimmed");
            row.add_suffix(&mark);
        }
        if !self.imp().can_manage.get() {
            return;
        }
        let group = self.child_actions(child_id, self.place_of(child_id), suggested);
        let button = gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .valign(gtk::Align::Center)
            .menu_model(&child_menu())
            .css_classes(["flat"])
            .build();
        let title = row.title();
        crate::support::widgets::name_control(
            &button,
            &gettextrs::gettext("{room} menu").replace("{room}", &title),
        );
        button.insert_action_group(CHILD_GROUP, Some(&group));
        row.add_suffix(&button);
    }

    // `(position, last position)` in the room's list.
    fn place_of(&self, child_id: &str) -> Option<(usize, usize)> {
        let groups = self.imp().room_groups.borrow();
        crate::domain::child_order::locate(&groups, child_id)
            .map(|(group, place)| (place, groups[group].len() - 1))
    }

    fn child_actions(
        &self,
        child_id: &str,
        position: Option<(usize, usize)>,
        suggested: bool,
    ) -> gio::SimpleActionGroup {
        let group = gio::SimpleActionGroup::new();
        for (name, down) in [("move-up", false), ("move-down", true)] {
            let action = gio::SimpleAction::new(name, None);
            action.set_enabled(position.is_some_and(
                |(place, last)| {
                    if down {
                        place < last
                    } else {
                        place > 0
                    }
                },
            ));
            let child_id = child_id.to_owned();
            action.connect_activate(weak!(self as view, move |_, _| view.move_child(&child_id, down)));
            group.add_action(&action);
        }
        let suggest = gio::SimpleAction::new_stateful("suggest", None, &suggested.to_variant());
        let id = child_id.to_owned();
        suggest.connect_activate(weak!(self as view, move |action, _| {
            let on = !action
                .state()
                .and_then(|s| s.get::<bool>())
                .unwrap_or(false);
            action.set_state(&on.to_variant());
            view.write_suggested(&id, on);
        }));
        group.add_action(&suggest);
        let remove = gio::SimpleAction::new("remove", None);
        let id = child_id.to_owned();
        remove.connect_activate(weak!(self as view, move |_, _| view.confirm_remove(id.clone())));
        group.add_action(&remove);
        group
    }

    fn confirm_remove(&self, child_id: String) {
        let Some(space) = self.imp().space.borrow().clone() else {
            return;
        };
        crate::support::widgets::confirm(
            self,
            &gettextrs::gettext("Remove this room from the space?"),
            &gettextrs::gettext(
                "The room and its members won't be affected, but it will no longer appear in this space.",
            ),
            &gettextrs::gettext("Remove"),
            weak!(self as view, move || {
                    let Some(sdk_space) = space.room() else {
                        return;
                    };
                    let Ok(child) = matrix_sdk::ruma::RoomId::parse(&child_id) else {
                        return;
                    };
                    let space = space.clone();
                    crate::moderation::write_then(
                        &view,
                        gettextrs::gettext("Breve can't change this space."),
                        async move {
                            let client = sdk_space.client();
                            crate::matrix::remove_room_from_space(
                                &client,
                                sdk_space.room_id(),
                                &child,
                            )
                            .await
                        },
                        move |view| view.reload_if_shown(&space),
                    );
                }),
        );
    }

    pub(super) fn offer_management(&self, can_manage: bool) {
        let imp = self.imp();
        imp.manage_rooms_bar.set_visible(can_manage);
        imp.manage_spaces_bar.set_visible(can_manage);
    }

    pub(super) fn connect_manage(&self) {
        let imp = self.imp();
        imp.new_room_button
            .connect_clicked(weak!(self as view, move |_| {
                if let Some(space) = view.shown_sdk_space() {
                    crate::new_conversation::present_new_room(
                        &view,
                        space.client(),
                        Some(space.room_id().to_string()),
                    );
                }
            }));
        imp.new_space_button
            .connect_clicked(weak!(self as view, move |_| {
                if let Some(space) = view.shown_sdk_space() {
                    crate::new_conversation::present_new_sub_space(
                        &view,
                        space.client(),
                        space.room_id().to_owned(),
                    );
                }
            }));
        for (button, spaces) in [
            (&imp.add_rooms_button, false),
            (&imp.add_space_button, true),
        ] {
            button.connect_clicked(weak!(self as view, move |_| view.present_add(spaces)));
        }
        imp.invite_button
            .connect_clicked(weak!(self as view, move |_| {
                if let Some(space) = view.shown_sdk_space() {
                    crate::dialogs::invite_users::present(&view, space);
                }
            }));
    }

    // The page reloads after the adds.
    fn present_add(&self, spaces: bool) {
        let Some(space) = self.shown_sdk_space() else {
            return;
        };
        let present: std::collections::HashSet<String> = self
            .imp()
            .children
            .borrow()
            .as_ref()
            .map(|data| data.ids.clone())
            .unwrap_or_default();
        let shown = self.imp().space.borrow().clone();
        crate::dialogs::add_to_space::existing_child_ids(
            self,
            &space,
            spaces,
            &present,
            weak!(self as view, move || {
                if let Some(shown) = &shown {
                    if view.is_showing(shown) {
                        view.set_space(shown);
                    }
                }
            }),
        );
    }

    pub(super) fn offer_an_invite(&self, can_invite: bool) {
        self.imp().invite_button.set_visible(can_invite);
    }

    // Redraws with the new keys from the page's own lists. The new position shows before the
    // homeserver sends the events back.
    fn move_child(&self, child_id: &str, down: bool) {
        let imp = self.imp();
        let Some(space) = imp.space.borrow().clone() else {
            return;
        };
        let Some(sdk_space) = space.room() else {
            return;
        };
        let edits = {
            let groups = imp.room_groups.borrow();
            crate::domain::child_order::locate(&groups, child_id).and_then(|(group, place)| {
                crate::domain::child_order::plan_move(&groups[group], place, down)
            })
        };
        let Some(edits) = edits else {
            return;
        };
        // A second move waits for the first, which the keys of the page depend on.
        if imp.reordering.replace(true) {
            return;
        }
        let sent = edits.clone();
        crate::support::widgets::on_tokio_try(
            self,
            async move { crate::matrix::set_child_orders(&sdk_space, &edits).await },
            move |view, result| {
                view.imp().reordering.set(false);
                if let Err(error) = &result {
                    crate::moderation::report_failure(
                        view,
                        &gettextrs::gettext("Breve can't change this space."),
                        error,
                    );
                }
                // A refusal can leave some keys changed. The page reloads the space from its
                // source. A move that was sent shows now.
                if !view.is_showing(&space) {
                    return;
                }
                if result.is_ok() {
                    view.take_new_orders(&sent);
                } else {
                    view.set_space(&space);
                }
            },
        );
    }

    fn take_new_orders(&self, edits: &[crate::domain::child_order::Edit]) {
        let imp = self.imp();
        let Some(mut data) = imp.children.borrow().clone() else {
            return;
        };
        for edit in edits {
            data.orders.insert(edit.id.clone(), edit.order.clone());
        }
        if let Some(client) = self.shown_sdk_space().map(|room| room.client()) {
            self.render_children(&client, &data);
        }
        imp.children.replace(Some(data));
    }

    fn write_suggested(&self, child_id: &str, suggested: bool) {
        let Some(space) = self.imp().space.borrow().clone() else {
            return;
        };
        let Some(sdk_space) = space.room() else {
            return;
        };
        let Ok(child) = matrix_sdk::ruma::OwnedRoomId::try_from(child_id) else {
            return;
        };
        // The page reads the mark again from the space, after a write or a refusal.
        crate::moderation::write_then(
            self,
            gettextrs::gettext("Breve can't change this space."),
            async move { crate::matrix::set_child_suggested(&sdk_space, &child, suggested).await },
            move |view| view.reload_if_shown(&space),
        );
    }

    fn reload_if_shown(&self, space: &crate::models::RoomObject) {
        if self.is_showing(space) {
            self.set_space(space);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu_button(row: &adw::ActionRow) -> Option<gtk::MenuButton> {
        let mut stack = vec![row.clone().upcast::<gtk::Widget>()];
        while let Some(widget) = stack.pop() {
            if let Ok(button) = widget.clone().downcast::<gtk::MenuButton>() {
                return Some(button);
            }
            let mut child = widget.first_child();
            while let Some(current) = child {
                child = current.next_sibling();
                stack.push(current);
            }
        }
        None
    }

    fn enabled(view: &SpaceView, id: &str, action: &str) -> bool {
        view.child_actions(id, view.place_of(id), false)
            .is_action_enabled(action)
    }

    #[test]
    fn list_ends_cannot_move_out() {
        use crate::domain::child_order::Slot;

        skip_without_gtk!();
        let view = SpaceView::default();
        view.imp().can_manage.set(true);
        let slot = |id: &str| Slot {
            id: id.to_owned(),
            order: None,
        };
        view.imp().room_groups.replace(vec![
            vec![slot("!a"), slot("!b"), slot("!c")],
            vec![slot("!d")],
        ]);
        let moves = |id: &str| {
            let row = adw::ActionRow::new();
            view.add_manage_controls(&row, id);
            assert!(menu_button(&row).is_some());
            (
                enabled(&view, id, "move-up"),
                enabled(&view, id, "move-down"),
            )
        };
        assert_eq!(moves("!b"), (true, true));
        assert_eq!(moves("!a"), (false, true));
        assert_eq!(moves("!c"), (true, false));
        assert_eq!(moves("!d"), (false, false));
        assert_eq!(moves("!unknown"), (false, false), "unknown room, no move");
    }

    #[test]
    fn power_levels_set_manage_controls() {
        skip_without_gtk!();
        let view = SpaceView::default();
        view.imp()
            .suggested
            .borrow_mut()
            .insert("!a:example.org".to_owned());

        let marked = adw::ActionRow::new();
        view.add_manage_controls(&marked, "!a:example.org");
        assert!(menu_button(&marked).is_none());

        view.imp().can_manage.set(true);
        let managed = adw::ActionRow::new();
        managed.set_title("Dice Rollers");
        view.add_manage_controls(&managed, "!b:example.org");
        let button = menu_button(&managed).expect("a manager gets the menu");
        assert!(enabled(&view, "!b:example.org", "remove"));
        assert!(enabled(&view, "!b:example.org", "suggest"));
        let name = button
            .accessible_role()
            .eq(&gtk::AccessibleRole::Button)
            .then(|| button.tooltip_text())
            .flatten();
        assert!(
            name.is_some_and(|name| name.contains("Dice Rollers")),
            "name for screen reader"
        );
    }

    #[test]
    fn room_menu_has_four_actions() {
        let menu = child_menu();
        let mut actions = Vec::new();
        for section in 0..menu.n_items() {
            let inner = menu.item_link(section, gio::MENU_LINK_SECTION).unwrap();
            for index in 0..inner.n_items() {
                let action = inner
                    .item_attribute_value(index, gio::MENU_ATTRIBUTE_ACTION, None)
                    .and_then(|v| v.get::<String>())
                    .unwrap();
                actions.push(action);
            }
        }
        assert_eq!(
            actions,
            [
                "child.move-up",
                "child.move-down",
                "child.suggest",
                "child.remove"
            ]
        );
    }
}
