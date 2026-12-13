//! Spaces icon strip, per-space child and unread caches, and the buddy list's space filter.

use super::*;

pub(crate) type IconStripTile = (String, usize, RoomObject, String);

impl RosterView {
    pub(super) fn rebuild_spaces(&self) {
        let Some(client) = self.imp().client.borrow().clone() else {
            return;
        };
        let stamp = self.imp().space.icon_strip_load.bump();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::space_hierarchy(&client).await },
            move |view, hierarchy| {
                if !view.imp().space.icon_strip_load.is_current(stamp) {
                    return;
                }
                // The icon strip already holds these spaces. A rebuild only fetches again.
                let key = view.icon_strip_key(&arrange(&hierarchy));
                if !key.is_empty() && *view.imp().space.icon_strip_shown.borrow() == key {
                    // The same tiles, but a space can have gained or lost a room.
                    for (id, _, space, _) in &key {
                        view.resolve_space_children(id, space);
                    }
                    return;
                }
                view.populate_spaces(&hierarchy);
            },
        );
    }

    /// Rebuilds the icon strip when the set of joined spaces changes. Calls are coalesced. The
    /// first sync adds the spaces one diff at a time.
    pub(super) fn follow_spaces(&self, roster: &crate::models::Roster) {
        let rebuild = crate::support::debounce::coalesce(
            200,
            weak!(self as view, move || view.rebuild_spaces()),
        );
        roster
            .spaces
            .clone()
            .connect_items_changed(move |_, _, _, _| rebuild());
    }

    /// Indents sub-spaces by depth. Calling it again after a drop is safe.
    pub(super) fn populate_spaces(&self, hierarchy: &[(String, usize)]) {
        let imp = self.imp();
        let Some(roster) = imp.roster.get() else {
            return;
        };
        let arranged = arrange(hierarchy);
        let hierarchy = arranged.as_slice();
        imp.tree.hierarchy.replace(hierarchy.to_vec());
        imp.space
            .icon_strip_shown
            .replace(self.icon_strip_key(hierarchy));
        let buttons = &imp.space_buttons;
        crate::support::widgets::empty_box(buttons);
        imp.space.clear_tiles();

        let spaces = roster.spaces.clone();
        let mut by_id: std::collections::HashMap<String, RoomObject> =
            std::collections::HashMap::new();
        for index in 0..spaces.n_items() {
            if let Some(space) = spaces.item(index).and_downcast::<RoomObject>() {
                by_id.insert(space.room_id(), space);
            }
        }
        // A space joined a moment ago opens after its tile arrives. A hierarchy read before
        // the join has no tile for it. The request waits.
        let pending = imp
            .space
            .take_pending_if(|id| pending_ready(id, by_id.contains_key(id), hierarchy));
        // New buttons lose the radio selection, so remember the open space.
        let previously_open = pending.or_else(|| imp.space.selected_id());
        let mut reopen_button: Option<gtk::ToggleButton> = None;

        for (id, depth) in hierarchy {
            let Some(space) = by_id.get(id) else {
                continue;
            };
            let button = self.build_space_button(id, *depth, space);
            buttons.append(&button);
            if previously_open.as_deref() == Some(id.as_str()) {
                reopen_button = Some(button);
            }
        }

        // Selects the open space again, otherwise "All", but not on Home.
        let on_home = self.showing_home();
        let select = icon_strip_select(previously_open.is_some(), reopen_button.is_some(), on_home);
        match (select, reopen_button) {
            (IconStripSelect::Reopen, Some(button)) => button.set_active(true),
            (IconStripSelect::All, _) => imp.all_button.set_active(true),
            (IconStripSelect::DropFilter, _) => self.drop_space_filter(),
            _ => {}
        }
        self.rove_space_tiles();
        if let Some(id) = imp.space.selected_id() {
            self.mark_parent_tiles(Some(&id));
        }
        self.rebuild_tree();
    }

    /// Spaces of `hierarchy` that the roster holds, as `(id, depth, object, name)`. The icon strip
    /// keeps its tiles while this stays the same.
    pub(super) fn icon_strip_key(&self, hierarchy: &[(String, usize)]) -> Vec<IconStripTile> {
        let Some(roster) = self.imp().roster.get() else {
            return Vec::new();
        };
        // A filter model reports `GObject` as its item type and has no typed `iter`.
        let spaces = roster.spaces.clone();
        let by_id: std::collections::HashMap<String, RoomObject> =
            crate::support::list_model::items::<RoomObject>(&spaces)
                .map(|space| (space.room_id(), space))
                .collect();
        hierarchy
            .iter()
            .filter_map(|(id, depth)| {
                by_id
                    .get(id)
                    .map(|space| (id.clone(), *depth, space.clone(), space.display_name()))
            })
            .collect()
    }

    fn build_space_button(&self, id: &str, depth: usize, space: &RoomObject) -> gtk::ToggleButton {
        let imp = self.imp();
        let name = space.display_name();
        let size = if depth == 0 { 30 } else { 24 };
        let avatar = adw::Avatar::new(size, Some(&name), true);
        // The avatar can arrive after the tile is built. The binding follows it.
        space
            .bind_property("avatar", &avatar, "custom-image")
            .sync_create()
            .build();
        // Under sliding sync the avatar data often arrives late. Retry.
        space.ensure_avatar();
        // The unread room count sits in the tile corner.
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&avatar));
        let badge = gtk::Label::new(None);
        badge.set_visible(false);
        badge.set_halign(gtk::Align::End);
        badge.set_valign(gtk::Align::Start);
        badge.set_css_classes(&["numeric", "space-badge"]);
        overlay.add_overlay(&badge);
        imp.space.badges.borrow_mut().insert(id.to_owned(), badge);

        let button = gtk::ToggleButton::new();
        button.set_child(Some(&overlay));
        // Same tint class as the `.space-chip` of a row.
        button.add_css_class(crate::domain::space_color::space_color_class(id));
        button.set_tooltip_text(Some(&name));
        update_space_tile_label(&imp.space.tile_labels, &button, id, &name, 0);
        button.set_group(Some(&*imp.all_button));
        self.resolve_space_children(id, space);
        button.set_margin_start(i32::try_from(depth).unwrap_or(0) * 10);
        // Only a root tile drags. A sub-space moves with its parent.
        if crate::settings::layout_toggles().spaces_reorder {
            if crate::domain::spaces_store::is_pinned(id) {
                button.add_css_class("space-pinned");
            }
            if crate::domain::spaces_store::is_muted(id) {
                button.add_css_class("space-muted");
            }
            if depth == 0 {
                self.attach_space_dnd(&button, id);
            }
        }
        button.connect_toggled(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[weak]
            space,
            move |button| {
                if button.is_active() {
                    view.select_space(&space);
                }
            }
        ));
        let secondary = gtk::GestureClick::new();
        secondary.set_button(gdk::BUTTON_SECONDARY);
        secondary.connect_pressed(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[weak]
            space,
            #[weak]
            button,
            move |gesture, _, _, _| {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                view.show_space_menu(&space, &button);
            }
        ));
        button.add_controller(secondary);
        self.attach_space_keys(&button, space);
        // The keyboard opens it with Menu or Shift+F10, which also reaches
        // Move Up and Move Down, the way to reorder without dragging.
        crate::support::keys::on_menu_key(
            &button,
            glib::clone!(
                #[weak(rename_to = view)]
                self,
                #[weak]
                space,
                #[upgrade_or]
                false,
                move |button| {
                    view.show_space_menu(&space, button);
                    true
                }
            ),
        );
        // A touch opens the same menu with a long press.
        crate::support::platform::on_long_press(
            &button,
            glib::clone!(
                #[weak(rename_to = view)]
                self,
                #[weak]
                space,
                #[weak]
                button,
                move |_, _| view.show_space_menu(&space, &button)
            ),
        );
        button
    }

    // Dropping A on B moves A to B's position and saves the root order.
    fn attach_space_dnd(&self, button: &gtk::ToggleButton, id: &str) {
        let source = gtk::DragSource::new();
        source.set_actions(gdk::DragAction::MOVE);
        let dragged = id.to_owned();
        source.connect_prepare(move |_, _, _| {
            Some(gdk::ContentProvider::for_value(&dragged.to_value()))
        });
        button.add_controller(source);

        let target = gtk::DropTarget::new(String::static_type(), gdk::DragAction::MOVE);
        let dropped_on = id.to_owned();
        target.connect_drop(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[upgrade_or]
            false,
            move |_, value, _, _| {
                let Ok(dragged) = value.get::<String>() else {
                    return false;
                };
                view.reorder_space(&dragged, &dropped_on);
                true
            }
        ));
        button.add_controller(target);
    }

    /// Sets `mode` on every room of `space` on the homeserver. The icon strip shows the new state
    /// at once and keeps a muted space last. While another space's change runs, or before the
    /// arrangement loads, a toast says so and nothing changes.
    pub(super) fn set_space_mode(&self, space: &RoomObject, mode: crate::matrix::NotifMode) {
        let muted = mode == crate::matrix::NotifMode::Mute;
        let Some(sdk_room) = space.room() else {
            return;
        };
        let space_id = space.room_id();
        if crate::domain::spaces_store::mute_running() {
            crate::support::widgets::toast_near(
                self,
                &gettextrs::gettext("Wait until the current change to a space finishes."),
            );
            return;
        }
        if !crate::domain::spaces_store::begin_mute(&space_id, muted) {
            self.arranged(false);
            return;
        }
        self.arranged(true);
        let view = self.downgrade();
        glib::spawn_future_local(async move {
            let changed = crate::support::runtime::spawn_tokio(async move {
                let client = sdk_room.client();
                let ids: Vec<String> = crate::matrix::space_bulk_room_ids(&sdk_room)
                    .await
                    .into_iter()
                    .collect();
                let failed = crate::matrix::bulk::set_rooms_notif(&client, &ids, mode).await;
                (ids, failed)
            })
            .await;
            // The mute finishes even if the buddy list closed or the task panicked.
            let ran = changed.is_ok();
            let (ids, failed) = changed.unwrap_or_default();
            let saved = crate::domain::spaces_store::end_mute(&space_id, muted, ran && failed == 0);
            let Some(view) = view.upgrade() else {
                return;
            };
            if let Some(notice) = mode_change_notice(ran, failed) {
                crate::support::widgets::toast_near(&view, &notice);
            }
            // A failure or panic may leave some rooms on the new mode, so redraw from stored state.
            view.arranged(saved);
            if let Some(roster) = view.imp().roster.get() {
                roster.refresh_rooms(&ids);
            }
        });
    }

    // Caches the child rooms for the unread badge. Refilters the roster if `space` is
    // open and its children changed.
    fn resolve_space_children(&self, id: &str, space: &RoomObject) {
        let Some(sdk_room) = space.room() else {
            return;
        };
        let space_id = id.to_owned();
        let stamp = self.imp().space.ask_children(id);
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::space_child_ids(&sdk_room).await },
            move |view, ids| {
                let imp = view.imp();
                let open = imp.space.is_selected(&space_id);
                let Some(changed) = imp
                    .space
                    .apply_children_response(space_id, stamp, ids.clone())
                else {
                    return;
                };
                view.recompute_space_badges();
                if changed && open {
                    view.apply_space_filter(ids);
                }
            },
        );
    }

    /// Rebuilds the icon strip if `saved`, and otherwise toasts that spaces haven't loaded yet.
    pub(super) fn arranged(&self, saved: bool) {
        if saved {
            self.refresh_arrangement();
        } else {
            crate::support::widgets::toast_near(
                self,
                &gettextrs::gettext("Spaces haven't finished loading yet. Try again in a moment."),
            );
        }
    }

    /// Reapplies after a pin, a mute or a new copy from sync.
    pub(super) fn refresh_arrangement(&self) {
        let hierarchy = self.imp().tree.hierarchy.borrow().clone();
        self.populate_spaces(&hierarchy);
    }

    pub(super) fn is_root_space(&self, space_id: &str) -> bool {
        self.imp()
            .tree
            .hierarchy
            .borrow()
            .iter()
            .any(|(id, depth)| id == space_id && *depth == 0)
    }

    /// Root IDs in on-screen order. A reorder must start from these. The server hierarchy
    /// would drop earlier reorders.
    pub(super) fn displayed_roots(&self) -> Vec<String> {
        let hierarchy = self.imp().tree.hierarchy.borrow().clone();
        crate::domain::spaces_store::ordered_spaces(
            &hierarchy,
            &crate::domain::spaces_store::order(),
            &crate::domain::spaces_store::pinned(),
            &crate::domain::spaces_store::muted(),
        )
        .into_iter()
        .filter(|(_, depth)| *depth == 0)
        .map(|(id, _)| id)
        .collect()
    }

    fn reorder_space(&self, dragged: &str, target: &str) {
        let roots = self.displayed_roots();
        // Drops from another source and a tile dropped on itself move and write nothing.
        if !is_a_move(&roots, dragged, target) {
            return;
        }
        self.arranged(crate::domain::spaces_store::set_order(
            crate::domain::spaces_store::move_space(&roots, dragged, target),
        ));
    }

    pub(super) fn nudge_space(
        &self,
        space_id: &str,
        direction: crate::domain::spaces_store::Nudge,
    ) {
        let roots = self.displayed_roots();
        self.arranged(crate::domain::spaces_store::set_order(
            crate::domain::spaces_store::nudge_space(
                &roots,
                space_id,
                direction,
                &crate::domain::spaces_store::pinned(),
                &crate::domain::spaces_store::muted(),
            ),
        ));
    }

    pub(super) fn recompute_space_badges(&self) {
        let imp = self.imp();
        let Some(roster) = imp.roster.get() else {
            return;
        };
        let unread = roster.unread_by_room();
        // Collect the counts first, so the borrows end before the GTK calls below.
        let counts: Vec<(String, gtk::Label, u32)> = {
            let children = imp.space.children.borrow();
            imp.space
                .badges
                .borrow()
                .iter()
                .map(|(id, badge)| {
                    let count = children.get(id).map_or(0, |ids| {
                        ids.iter()
                            .filter_map(|room| unread.get(room))
                            .fold(0u32, |sum, n| sum.saturating_add(*n))
                    });
                    (id.clone(), badge.clone(), count)
                })
                .collect()
        };
        for (id, badge, count) in &counts {
            super::tree_row::show_count(badge, *count);
            let tile = badge
                .ancestor(gtk::ToggleButton::static_type())
                .and_downcast::<gtk::ToggleButton>();
            if let Some(tile) = tile {
                let name = tile.tooltip_text().unwrap_or_default();
                update_space_tile_label(&imp.space.tile_labels, &tile, id, &name, *count);
            }
        }
        self.rebuild_parent_index();
        self.rebuild_tree();
    }

    // Maps each room ID to its primary parent space from cached child sets and fetches nothing.
    fn rebuild_parent_index(&self) {
        use std::collections::{HashMap, HashSet};
        let imp = self.imp();
        let Some(roster) = imp.roster.get() else {
            return;
        };
        let spaces = roster.spaces.clone();
        let mut names: HashMap<String, String> = HashMap::new();
        let mut joined: HashSet<String> = HashSet::new();
        for i in 0..spaces.n_items() {
            if let Some(space) = spaces.item(i).and_downcast::<RoomObject>() {
                joined.insert(space.room_id());
                names.insert(space.room_id(), space.display_name());
            }
        }
        let inverted = crate::matrix::invert_child_map(&imp.space.children.borrow());
        let mut index: HashMap<String, (String, String)> = HashMap::new();
        for (room_id, parents) in &inverted {
            if let Some(space_id) = crate::matrix::primary_parent(&HashSet::new(), parents, &joined)
            {
                let name = names.get(&space_id).cloned().unwrap_or_default();
                index.insert(room_id.clone(), (space_id, name));
            }
        }
        // The child sets resolve after Home is built. Home regroups here.
        if roster.set_parent_index(&index) && crate::settings::layout_toggles().home_surface {
            self.refresh_home();
        }
    }

    // Filters the roster to the children of `space`, and a cache miss resolves them first.
    fn filter_roster_to_space(&self, space: &RoomObject) {
        let imp = self.imp();
        let space_id = space.room_id();
        let cached = imp.space.children.borrow().get(&space_id).cloned();
        if let Some(children) = cached {
            self.show_space(space, children);
            return;
        }
        let Some(sdk_room) = space.room() else {
            return;
        };
        let space = space.clone();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::space_child_ids(&sdk_room).await },
            move |view, ids| {
                // A late resolve for space A must not replace the filter of space B.
                let still_selected =
                    resolve_applies(view.imp().space.selected_id().as_deref(), &space_id);
                view.imp()
                    .space
                    .children
                    .borrow_mut()
                    .insert(space_id, ids.clone());
                if still_selected {
                    view.show_space(&space, ids);
                }
            },
        );
    }

    // Filters the roster to `children`. Also opens the space's page if
    // [`super::space_home::tile_opens_home`] allows it.
    fn show_space(&self, space: &RoomObject, children: std::collections::HashSet<String>) {
        let joined = self
            .imp()
            .roster
            .get()
            .map_or(0, |roster| roster.joined_rooms_among(&children));
        self.show_space_counts(space, children.len());
        self.apply_space_filter(children);
        self.imp().content_stack.set_visible_child_name("rooms");
        if super::space_home::tile_opens_home(joined, crate::settings::single_window_enabled()) {
            self.open_space_home(space);
        }
    }

    // Sets only the filter. The page on screen stays.
    fn apply_space_filter(&self, children: std::collections::HashSet<String>) {
        if let Some(roster) = self.imp().roster.get() {
            roster.set_space(Some(children));
        }
    }

    /// Visible over a selected space's rooms, hidden over a search.
    pub(super) fn sync_space_heading(&self) {
        let imp = self.imp();
        let on_list = imp.content_stack.visible_child_name().as_deref() == Some("rooms");
        imp.space_details_button
            .set_visible(imp.space.has_selection() && on_list);
    }

    fn fill_space_heading(&self, space: &RoomObject) {
        let imp = self.imp();
        let name = space.display_name();
        imp.space_heading_name.set_label(&name);
        // The button shows the space name and opens the space's page.
        imp.space_details_button
            .update_property(&[gtk::accessible::Property::Label(
                crate::support::chars::prefix(&name, TILE_NAME_CHARS),
            )]);
        imp.space_heading_avatar.set_text(Some(&name));
        let binding = space
            .bind_property("avatar", &*imp.space_heading_avatar, "custom-image")
            .sync_create()
            .build();
        if let Some(old) = imp.space_heading_binding.replace(Some(binding)) {
            old.unbind();
        }
        space.ensure_avatar();
        imp.space_heading_stats.set_visible(false);
    }

    fn show_space_counts(&self, space: &RoomObject, children: usize) {
        let stats = self.imp().space_heading_stats.get();
        let rooms = crate::domain::counts::rooms(children);
        let text = match space.room().map(|room| room.joined_members_count()) {
            Some(people) => format!("{rooms} · {}", crate::domain::counts::people(people)),
            None => rooms,
        };
        stats.set_label(&text);
        stats.set_visible(true);
        self.imp()
            .space_details_button
            .update_property(&[gtk::accessible::Property::Description(&text)]);
    }

    pub(super) fn current_space_object(&self) -> Option<RoomObject> {
        let imp = self.imp();
        let id = imp.space.selected_id()?;
        let roster = imp.roster.get()?;
        let spaces = roster.spaces.clone();
        crate::support::list_model::items::<RoomObject>(&spaces).find(|space| space.room_id() == id)
    }

    /// The open space was removed. This drops its filter and page, and a search page stays.
    pub(super) fn drop_space_filter(&self) {
        let imp = self.imp();
        let gone = imp.space.take_selected();
        self.mark_parent_tiles(None);
        if let Some(gone) = gone {
            self.close_space_home(&gone);
        }
        self.sync_space_heading();
        if let Some(roster) = imp.roster.get() {
            roster.set_space(None);
        }
    }

    pub(super) fn show_filter_view(&self, mode: ViewMode) {
        self.leave_home();
        self.imp().content_stack.set_visible_child_name("rooms");
        self.clear_space_filter(mode);
    }
    /// Clears the filter and sets `mode`, leaving the content stack and icon strip alone.
    /// Shared by the icon strip filters and Home.
    pub(super) fn clear_space_filter(&self, mode: ViewMode) {
        self.expand_list_if_collapsed();
        let imp = self.imp();
        let left = imp.space.take_selected();
        self.mark_parent_tiles(None);
        // Give the pane back from a docked space page, and a Space window stays open.
        if let (Some(left), Some(window)) = (left, self.window()) {
            window.leave_space_page(&left);
        }
        self.sync_space_heading();
        if let Some(roster) = imp.roster.get() {
            roster.set_space(None);
            roster.set_view(mode);
        }
        // The tree reads `unified_model()`, which the view filter feeds.
        self.rebuild_tree();
    }
    pub(super) fn select_space(&self, space: &RoomObject) {
        self.expand_list_if_collapsed();
        let imp = self.imp();
        // An icon strip rebuild selects the open space again. Don't filter again.
        if imp.space.is_selected(&space.room_id()) {
            return;
        }
        // After the guard, which keeps an icon strip rebuild from moving the user off Home.
        self.leave_home();
        // The tree hides the icon strip, and with it the way to leave a filter. Show the
        // space's branch instead.
        if crate::settings::roster_layout() == crate::settings::RosterLayout::Tree {
            self.reveal_space_in_tree(&space.room_id());
            return;
        }
        imp.space.select(space.room_id());
        // Clear the quick filter so the space shows all its rooms.
        if let Some(roster) = imp.roster.get() {
            roster.set_view(ViewMode::All);
        }
        self.fill_space_heading(space);
        self.mark_parent_tiles(Some(&space.room_id()));
        self.rove_space_tiles();
        self.filter_roster_to_space(space);
        self.sync_space_heading();
    }

    fn reveal_space_in_tree(&self, space_id: &str) {
        let imp = self.imp();
        let Some(model) = imp.unified_list.model() else {
            return;
        };
        for position in 0..model.n_items() {
            let Some(row) = model.item(position).and_downcast::<gtk::TreeListRow>() else {
                continue;
            };
            let matches = row
                .item()
                .and_downcast::<super::tree::SpaceNodeObject>()
                .is_some_and(|node| node.node_id() == space_id);
            if matches {
                imp.tree.expand(space_id);
                row.set_expanded(true);
                imp.unified_list
                    .scroll_to(position, gtk::ListScrollFlags::NONE, None);
                return;
            }
        }
    }

    /// Selects a joined space, for a header breadcrumb or a join. If the icon strip has no
    /// tile yet, the space opens once its tile arrives.
    pub(crate) fn open_space_by_id(&self, space_id: &str) {
        let Some(space) = self.space_object(space_id) else {
            self.imp().space.wait_for(space_id);
            return;
        };
        self.imp().space.forget_pending();
        // Prefer the tile's toggle, which selects the space, and fall back to selecting directly.
        let tile = self
            .imp()
            .space
            .badges
            .borrow()
            .get(space_id)
            .and_then(|badge| badge.ancestor(gtk::ToggleButton::static_type()))
            .and_downcast::<gtk::ToggleButton>();
        match tile {
            Some(tile) if !tile.is_active() => tile.set_active(true),
            _ => self.select_space(&space),
        }
    }

    pub(crate) fn space_object(&self, space_id: &str) -> Option<RoomObject> {
        let spaces = self.imp().roster.get()?.spaces.clone();
        crate::support::list_model::items::<RoomObject>(&spaces)
            .find(|space| space.room_id() == space_id)
    }
}

// Applies the stored icon strip order, only with `spaces-reorder` on.
fn arrange(hierarchy: &[(String, usize)]) -> Vec<(String, usize)> {
    if !crate::settings::layout_toggles().spaces_reorder {
        return hierarchy.to_vec();
    }
    crate::domain::spaces_store::ordered_spaces(
        hierarchy,
        &crate::domain::spaces_store::order(),
        &crate::domain::spaces_store::pinned(),
        &crate::domain::spaces_store::muted(),
    )
}

// Toast after a space mode change; `ran` is false if the task panicked.
fn mode_change_notice(ran: bool, failed: usize) -> Option<String> {
    if !ran {
        return Some(gettextrs::gettext(
            "Breve couldn't change the rooms of this space. Try again later.",
        ));
    }
    (failed > 0).then(|| rooms_not_changed(failed))
}

pub(super) fn rooms_not_changed(count: usize) -> String {
    crate::support::i18n::ngettext(
        "Breve couldn't change {n} room. Try again later.",
        "Breve couldn't change {n} rooms. Try again later.",
        count,
    )
}

const TILE_NAME_CHARS: usize = 128;

// Accessible text of a tile: the name, then the badge, pin and mute states.
fn space_tile_label(name: &str, unread: u32, pinned: bool, muted: bool) -> String {
    crate::domain::announce::sentences([
        crate::support::chars::prefix(name, TILE_NAME_CHARS).to_owned(),
        super::tree_row::unread_words(unread),
        if pinned {
            gettextrs::gettext("Pinned")
        } else {
            String::new()
        },
        if muted {
            gettextrs::gettext("Muted")
        } else {
            String::new()
        },
    ])
}

// Sets a tile's accessible text only if it changed. `last_labels` holds the last text per tile ID.
fn update_space_tile_label(
    last_labels: &std::cell::RefCell<std::collections::HashMap<String, String>>,
    tile: &gtk::ToggleButton,
    id: &str,
    name: &str,
    unread: u32,
) {
    let words = space_tile_label(
        name,
        unread,
        crate::domain::spaces_store::is_pinned(id),
        crate::domain::spaces_store::is_muted(id),
    );
    if last_labels.borrow().get(id) == Some(&words) {
        return;
    }
    tile.update_property(&[gtk::accessible::Property::Label(&words)]);
    last_labels.borrow_mut().insert(id.to_owned(), words);
}

fn is_a_move(roots: &[String], dragged: &str, target: &str) -> bool {
    dragged != target && roots.iter().any(|root| root == dragged)
}

// True once the roster holds the just-joined space (`joined`) and the icon strip has its
// tile. A hierarchy read before the join has no tile for it, which makes the request wait.
fn pending_ready(id: &str, joined: bool, hierarchy: &[(String, usize)]) -> bool {
    joined && hierarchy.iter().any(|(tile, _)| tile == id)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IconStripSelect {
    Reopen,
    All,
    // Select nothing and clear the removed space's filter; Home stays.
    DropFilter,
    // Select nothing; Home shows with no space open.
    Keep,
}

// After a rebuild, reselects the open space, else All. On Home it only clears the filter of a
// removed space.
fn icon_strip_select(was_open: bool, reopened: bool, on_home: bool) -> IconStripSelect {
    if reopened {
        IconStripSelect::Reopen
    } else if should_default_to_all(false, on_home) {
        IconStripSelect::All
    } else if was_open {
        IconStripSelect::DropFilter
    } else {
        IconStripSelect::Keep
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn mode_change_notes_unchanged_rooms() {
        assert_eq!(super::mode_change_notice(true, 0), None);
        assert!(super::mode_change_notice(true, 3).is_some());
        assert!(super::mode_change_notice(false, 0).is_some());
    }

    #[test]
    fn rebuild_selects_by_what_stayed() {
        use super::{icon_strip_select, IconStripSelect};
        assert_eq!(icon_strip_select(true, true, true), IconStripSelect::Reopen);
        assert_eq!(
            icon_strip_select(true, false, true),
            IconStripSelect::DropFilter
        );
        assert_eq!(icon_strip_select(false, false, true), IconStripSelect::Keep);
        assert_eq!(icon_strip_select(true, false, false), IconStripSelect::All);
        assert_eq!(icon_strip_select(false, false, false), IconStripSelect::All);
    }

    #[test]
    fn pending_space_waits_for_tile() {
        use super::pending_ready;
        let icon_strip = |ids: &[&str]| {
            ids.iter()
                .map(|id| ((*id).to_owned(), 0))
                .collect::<Vec<_>>()
        };
        assert!(
            !pending_ready("!new:example.org", true, &icon_strip(&["!old:example.org"])),
            "no tile yet"
        );
        assert!(pending_ready(
            "!new:example.org",
            true,
            &icon_strip(&["!old:example.org", "!new:example.org"])
        ));
        assert!(
            !pending_ready(
                "!new:example.org",
                false,
                &icon_strip(&["!new:example.org"])
            ),
            "not joined"
        );
    }

    #[test]
    fn space_on_other_space_moves() {
        let roots = ["!a:example.org".to_owned(), "!b:example.org".to_owned()];
        assert!(super::is_a_move(&roots, "!a:example.org", "!b:example.org"));
        assert!(!super::is_a_move(
            &roots,
            "!a:example.org",
            "!a:example.org"
        ));
        assert!(!super::is_a_move(
            &roots,
            "some selected words",
            "!b:example.org"
        ));
    }

    use super::{rooms_not_changed, space_tile_label};

    #[test]
    fn space_tile_states_badge_marks() {
        assert_eq!(space_tile_label("Work", 0, false, false), "Work.");
        assert_eq!(
            space_tile_label("Work", 3, true, true),
            "Work. 3 unread messages. Pinned. Muted."
        );
    }

    #[test]
    fn toast_counts_rooms() {
        assert!(rooms_not_changed(1).contains("1 room."));
        assert!(rooms_not_changed(3).contains("3 rooms."));
    }
}
