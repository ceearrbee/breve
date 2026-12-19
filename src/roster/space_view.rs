//! Home of one space (see `space_view.blp`), as a page of the docked pane or a Classic window.
//! Home lists rooms and sub-spaces and People lists members. Back and the path walk the parents.

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::models::RoomObject;
use crate::roster::RosterView;

mod children;
mod join_all;
mod manage;
mod manage_detail;
mod manage_tab;
mod manage_views;
mod members;
#[cfg(test)]
mod tests;

mod imp {
    use std::cell::{Cell, RefCell};

    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/ceearrbee/Breve/space_view.ui")]
    pub struct SpaceView {
        #[template_child]
        pub path_bar: TemplateChild<gtk::Box>,
        #[template_child]
        pub back_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub path_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub space_avatar: TemplateChild<adw::Avatar>,
        #[template_child]
        pub name_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub topic_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub stats_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub topic_more_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub invite_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub menu_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub sections: TemplateChild<adw::ViewStack>,
        #[template_child]
        pub rooms_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub empty_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub join_heading: TemplateChild<gtk::Box>,
        #[template_child]
        pub join_all_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub join_all_bar: TemplateChild<gtk::Box>,
        #[template_child]
        pub join_all_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub join_all_stop: TemplateChild<gtk::Button>,
        #[template_child]
        pub join_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub manage_rooms_bar: TemplateChild<gtk::Box>,
        #[template_child]
        pub new_room_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub add_rooms_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub subspaces_section: TemplateChild<gtk::Box>,
        #[template_child]
        pub subspaces_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub manage_spaces_bar: TemplateChild<gtk::Box>,
        #[template_child]
        pub new_space_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub add_space_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub power_heading: TemplateChild<gtk::Label>,
        #[template_child]
        pub power_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub member_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub manage_page: TemplateChild<adw::ViewStackPage>,
        #[template_child]
        pub manage_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub view_toggle: TemplateChild<adw::ToggleGroup>,
        #[template_child]
        pub view_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub check_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub checked_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub manage_rooms_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub bans_heading: TemplateChild<gtk::Label>,
        #[template_child]
        pub bans_toggle: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub bans_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub rooms_table: TemplateChild<gtk::ColumnView>,
        #[template_child]
        pub member_grid: TemplateChild<gtk::ColumnView>,
        #[template_child]
        pub detail_back: TemplateChild<gtk::Button>,
        #[template_child]
        pub detail_box: TemplateChild<gtk::Box>,
        pub(crate) manage: RefCell<Option<std::rc::Rc<super::manage_tab::ManageData>>>,
        /// Stamp of the Manage load. A late answer for another space draws nothing.
        pub(crate) manage_load: crate::support::generation::Generation,
        /// `set_space` reruns for the same space, which means the ID can't tell an old load from
        /// the new.
        pub(crate) load: crate::support::generation::Generation,
        pub(crate) can_manage: Cell<bool>,
        /// Follows the space's avatar, which can arrive after the page.
        pub(crate) avatar_binding: RefCell<Option<glib::Binding>>,
        pub(crate) rooms_shown: Cell<usize>,
        pub(crate) suggested: RefCell<std::collections::HashSet<String>>,
        /// Source of the room lists, to redraw them after a move.
        pub(super) children: RefCell<Option<super::children::ChildrenData>>,
        /// Rooms of each list in page order, with each key. A move works in one list.
        pub(crate) room_groups: RefCell<Vec<Vec<crate::domain::child_order::Slot>>>,
        /// A move is in flight, so a second one waits.
        pub(crate) reordering: Cell<bool>,
        pub(crate) join_all_rooms: RefCell<super::join_all::JoinAll>,
        /// Stops a running Join All; `None` while none runs.
        pub(crate) join_all_stop_flag:
            RefCell<Option<std::sync::Arc<std::sync::atomic::AtomicBool>>>,
        /// Space of the running Join All. Its bar shows only on that page.
        pub(crate) join_all_space: RefCell<Option<String>>,
        pub(crate) space: RefCell<Option<RoomObject>>,
        /// Parents of the space as `(id, name)`, top first.
        pub(crate) parents: RefCell<Vec<(String, String)>>,
        /// Number of `/hierarchy` pages to read; Show More adds to it.
        pub(crate) pages: Cell<usize>,
        /// The member list loads on the first open of People. A space new to this device
        /// fetches every member.
        pub(crate) members_requested: Cell<bool>,
        pub(crate) roster: glib::WeakRef<RosterView>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SpaceView {
        const NAME: &'static str = "SpaceView";
        type Type = super::SpaceView;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for SpaceView {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            crate::application::route_label_links(&self.topic_label);
            obj.connect_join_all();
            obj.connect_manage();
            obj.connect_manage_tab();
            let avatar = self.space_avatar.get();
            crate::application::listen(
                &avatar,
                crate::application::Signal::InterfaceScale,
                weak!(avatar, move || avatar
                    .set_size(crate::appearance::metrics().avatar_space)),
            );
            self.back_button
                .connect_clicked(weak!(obj, move |_| obj.go_up()));
            self.topic_more_button
                .connect_clicked(weak!(obj, move |_| obj.toggle_topic()));
            self.sections
                .connect_visible_child_name_notify(weak!(obj, move |sections| {
                    match sections.visible_child_name().as_deref() {
                        Some("people") => obj.show_members(),
                        // The badge reads only the member lists on this device.
                        Some("manage") => {
                            let space = obj.imp().space.borrow().clone();
                            if let Some(space) = space {
                                obj.start_manage(&space, false);
                            }
                        }
                        _ => {}
                    }
                }));
        }
    }
    impl WidgetImpl for SpaceView {}
    impl BinImpl for SpaceView {}
}

glib::wrapper! {
    pub struct SpaceView(ObjectSubclass<imp::SpaceView>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for SpaceView {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl SpaceView {
    pub(crate) fn set_roster(&self, roster: &RosterView) {
        self.imp().roster.set(Some(roster));
    }

    fn roster(&self) -> Option<RosterView> {
        self.imp().roster.upgrade()
    }

    /// `parents` are `(id, name)` pairs from the top. Home shows first.
    pub(crate) fn show_space(&self, space: &RoomObject, parents: Vec<(String, String)>) {
        let imp = self.imp();
        if !self.is_showing(space) {
            imp.sections.set_visible_child_name("home");
            imp.pages.set(crate::matrix::SPACE_PAGES);
            self.forget_manage();
            imp.manage_page.set_visible(false);
        }
        imp.parents.replace(parents);
        self.show_path();
        self.set_space(space);
    }

    fn go_up(&self) {
        let parent = self.imp().parents.borrow().last().map(|(id, _)| id.clone());
        if let Some(id) = parent {
            self.go_to(&id);
        }
    }

    /// Goes through the rail so the tile takes the ring, and the docked page follows. In Classic
    /// each space has one window. A second open raises it.
    pub(super) fn go_to(&self, space_id: &str) {
        let Some(roster) = self.roster() else {
            return;
        };
        roster.open_space_by_id(space_id);
        if crate::settings::single_window_enabled() {
            return;
        }
        if let Some(space) = roster.space_object(space_id) {
            roster.open_space_home(&space);
        }
    }

    // Back and one button per parent. A root space shows neither.
    fn show_path(&self) {
        let imp = self.imp();
        crate::support::widgets::empty_box(&imp.path_box);
        let parents = imp.parents.borrow().clone();
        imp.path_bar.set_visible(!parents.is_empty());
        for (index, (id, name)) in parents.iter().enumerate() {
            if index > 0 {
                let sep = gtk::Label::new(Some("›"));
                sep.add_css_class("dimmed");
                imp.path_box.append(&sep);
            }
            let button = gtk::Button::with_label(name);
            button.add_css_class("flat");
            crate::support::widgets::name_control(
                &button,
                &gettextrs::gettext("Open {space}").replace("{space}", name),
            );
            let id = id.clone();
            button.connect_clicked(weak!(self as view, move |_| view.go_to(&id)));
            imp.path_box.append(&button);
        }
    }

    fn toggle_topic(&self) {
        let imp = self.imp();
        let collapsed = imp.topic_label.lines() > 0;
        if collapsed {
            imp.topic_label.set_lines(-1);
            imp.topic_label
                .set_ellipsize(gtk::pango::EllipsizeMode::None);
            imp.topic_more_button
                .set_label(&gettextrs::gettext("Show Less"));
        } else {
            imp.topic_label.set_lines(TOPIC_LINES);
            imp.topic_label
                .set_ellipsize(gtk::pango::EllipsizeMode::End);
            imp.topic_more_button
                .set_label(&gettextrs::gettext("Show More"));
        }
    }

    /// A result that arrives after the user went to another space must change nothing.
    pub(crate) fn is_showing(&self, space: &RoomObject) -> bool {
        self.imp().space.borrow().as_ref() == Some(space)
    }

    pub(crate) fn shown_space_name(&self) -> Option<String> {
        self.imp()
            .space
            .borrow()
            .as_ref()
            .map(RoomObject::display_name)
    }

    pub(crate) fn shown_space_id(&self) -> Option<String> {
        self.imp().space.borrow().as_ref().map(RoomObject::room_id)
    }

    // Until the next load arrives, no button or move acts on what the previous space showed.
    fn forget_the_space_before(&self) {
        let imp = self.imp();
        imp.can_manage.set(false);
        imp.children.replace(None);
        imp.suggested.borrow_mut().clear();
        imp.room_groups.borrow_mut().clear();
        self.offer_management(false);
        self.offer_an_invite(false);
    }

    fn show_topic(&self, space: &RoomObject) {
        let imp = self.imp();
        let topic = space
            .room()
            .and_then(|room| room.topic())
            .unwrap_or_default();
        imp.topic_label
            .set_markup(&crate::models::topic_to_pango(&topic));
        imp.topic_label.set_visible(!topic.trim().is_empty());
        imp.topic_label.set_lines(TOPIC_LINES);
        imp.topic_label
            .set_ellipsize(gtk::pango::EllipsizeMode::End);
        imp.topic_more_button
            .set_label(&gettextrs::gettext("Show More"));
        imp.topic_more_button.set_visible(topic_is_long(&topic));
    }

    fn show_identity(&self, space: &RoomObject) {
        let imp = self.imp();
        let name = space.display_name();
        imp.name_label.set_label(&name);
        imp.space_avatar.set_text(Some(&name));
        imp.space_avatar
            .set_size(crate::appearance::metrics().avatar_space);
        let binding = space
            .bind_property("avatar", &*imp.space_avatar, "custom-image")
            .sync_create()
            .build();
        if let Some(old) = imp.avatar_binding.replace(Some(binding)) {
            old.unbind();
        }
        space.ensure_avatar();
        self.show_topic(space);
        let popover = self.roster().map(|roster| roster.space_menu_popover(space));
        imp.menu_button.set_popover(popover.as_ref());
        imp.menu_button.set_visible(popover.is_some());
    }

    /// Reruns after a join, a move or Show More.
    pub(crate) fn set_space(&self, space: &RoomObject) {
        let imp = self.imp();
        imp.space.replace(Some(space.clone()));
        let stamp = imp.load.bump();
        if imp.pages.get() == 0 {
            imp.pages.set(crate::matrix::SPACE_PAGES);
        }
        self.sync_join_all_bar();
        self.show_identity(space);

        for list in [
            &imp.rooms_list,
            &imp.join_list,
            &imp.subspaces_list,
            &imp.member_list,
            &imp.power_list,
        ] {
            list.remove_all();
        }
        imp.subspaces_section.set_visible(false);
        imp.join_heading.set_visible(false);
        imp.join_list.set_visible(false);
        imp.empty_label.set_visible(false);
        imp.stats_label.set_text("");
        imp.members_requested.set(false);
        imp.rooms_shown.set(0);
        self.forget_the_space_before();

        let Some(sdk_room) = space.room() else {
            return;
        };
        imp.rooms_list
            .append(&crate::support::widgets::loading_row());
        imp.member_list
            .append(&crate::support::widgets::loading_row());
        let open_ids = self.open_ids();
        let pages = imp.pages.get();
        let room = sdk_room.clone();
        let space = space.downgrade();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::space_overview(&room, pages).await },
            move |view, overview| {
                // A later `set_space` owns the lists now.
                if let Some(space) = space
                    .upgrade()
                    .filter(|_| view.imp().load.is_current(stamp))
                {
                    view.take_overview(&space, &sdk_room, overview, open_ids);
                }
            },
        );
    }

    fn take_overview(
        &self,
        space: &RoomObject,
        sdk_room: &matrix_sdk::Room,
        overview: Result<crate::matrix::SpaceOverview, String>,
        open_ids: std::collections::HashSet<String>,
    ) {
        let imp = self.imp();
        imp.rooms_list.remove_all();
        let overview = match overview {
            Ok(overview) => overview,
            Err(error) => {
                // People loads separately from the hierarchy. It keeps what it has.
                tracing::warn!(%error, "failed to load space overview");
                self.offer_retry(&imp.rooms_list, space);
                if imp.sections.visible_child_name().as_deref() == Some("people") {
                    self.show_members();
                }
                return;
            }
        };
        imp.can_manage.set(overview.can_manage);
        self.offer_management(overview.can_manage);
        self.offer_an_invite(overview.can_invite);
        imp.suggested.replace(overview.suggested);
        let data = children::ChildrenData {
            ids: overview.ids,
            summaries: overview.summaries,
            orders: overview.orders,
            open_ids,
            more: overview.more,
        };
        self.render_children(&sdk_room.client(), &data);
        imp.children.replace(Some(data));
        // The homeserver's count, until the member list arrives.
        self.show_member_count(sdk_room.joined_members_count());
        self.start_manage(space, false);
        if imp.sections.visible_child_name().as_deref() == Some("people") {
            self.show_members();
        }
    }

    pub(super) fn show_more(&self) {
        let imp = self.imp();
        imp.pages
            .set(imp.pages.get().saturating_add(crate::matrix::SPACE_PAGES));
        let space = imp.space.borrow().clone();
        if let Some(space) = space {
            self.set_space(&space);
        }
    }

    fn offer_retry(&self, list: &gtk::ListBox, space: &RoomObject) {
        let row = crate::support::widgets::retry_row(
            &gettextrs::gettext("Couldn't Load This Part of the Space"),
            glib::clone!(
                #[weak(rename_to = view)]
                self,
                #[weak]
                space,
                move || view.set_space(&space)
            ),
        );
        list.append(&row);
    }

    fn open_ids(&self) -> std::collections::HashSet<String> {
        self.roster()
            .map(|roster| roster.open_room_ids_set())
            .unwrap_or_default()
    }

    // A row shares the buddy list's watch and starts none of its own.
    fn known_objects(
        &self,
        ids: &std::collections::HashSet<String>,
    ) -> std::collections::HashMap<String, RoomObject> {
        self.roster()
            .map(|roster| roster.room_objects(ids))
            .unwrap_or_default()
    }

    // After the join, the space shows again with the room in the joined list.
    fn show_join_preview(&self, room_id: &str, name: &str, ask: bool) {
        let Some(space_room) = self.shown_sdk_space() else {
            return;
        };
        let Ok(target) = matrix_sdk::ruma::OwnedRoomOrAliasId::try_from(room_id) else {
            return;
        };
        let via = self
            .imp()
            .children
            .borrow()
            .as_ref()
            .and_then(|data| data.summaries.get(room_id))
            .map(|summary| summary.via.clone())
            .unwrap_or_default();
        let sheet = crate::dialogs::join_sheet::Target {
            room_or_alias_id: target,
            via: via.clone(),
            name: name.to_owned(),
            ask,
        };
        let room_id = room_id.to_owned();
        crate::dialogs::join_sheet::present(
            self,
            space_room.client(),
            sheet,
            weak!(self as view, move |choices| {
                if ask {
                    view.ask_child(&space_room, &room_id, &via, &choices);
                } else {
                    view.join_child(&space_room, &room_id, via.clone(), choices);
                }
            }),
        );
    }

    // Ask to Join sends a knock that a room member can accept.
    fn ask_child(
        &self,
        space_room: &matrix_sdk::Room,
        room_id: &str,
        via: &[matrix_sdk::ruma::OwnedServerName],
        choices: &crate::dialogs::join_sheet::Choices,
    ) {
        let (space, room_id, via) = (space_room.clone(), room_id.to_owned(), via.to_vec());
        let (asked, choices) = (room_id.clone(), choices.clone());
        let reason = choices.reason.clone();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::knock_space_child(&space, &room_id, &via, reason).await },
            move |view, result| {
                if result.is_ok() {
                    crate::dialogs::join_sheet::apply_after_ask(&asked, &choices);
                }
                let words = if result.is_ok() {
                    gettextrs::gettext("Request to join sent.")
                } else {
                    gettextrs::gettext("The request to join couldn't be sent")
                };
                crate::support::widgets::toast_near(view, &words);
            },
        );
    }

    fn join_child(
        &self,
        space_room: &matrix_sdk::Room,
        room_id: &str,
        via: Vec<matrix_sdk::ruma::OwnedServerName>,
        choices: crate::dialogs::join_sheet::Choices,
    ) {
        // The click starts the work. A pending lookup for a hit is stale.
        let stamp = crate::support::generation::start_open();
        let (space_room, opened) = (space_room.clone(), room_id.to_owned());
        let room_id = room_id.to_owned();
        let (space, servers) = (space_room.clone(), via.clone());
        let join = async move {
            let parsed = matrix_sdk::ruma::RoomId::parse(&room_id)?;
            crate::matrix::join_space_child(&space_room, &parsed, &via).await
        };
        crate::support::widgets::on_tokio_ok(self, join, move |view, result| {
            if let Err(error) = result {
                tracing::warn!(%error, "failed to join space child");
                let request = weak!(
                    view,
                    move |choices: &crate::dialogs::join_sheet::Choices| {
                        view.ask_child(&space, &opened, &servers, choices);
                    }
                );
                if !crate::dialogs::join_sheet::offer_request(
                    Some(view),
                    choices,
                    crate::matrix::DirectoryError::from(error).join_failure(),
                    request,
                ) {
                    crate::support::widgets::toast_near(
                        view,
                        &gettextrs::gettext("Couldn't join the room"),
                    );
                }
                return;
            }
            if let Some(room) = matrix_sdk::ruma::RoomId::parse(&opened)
                .ok()
                .and_then(|id| view.shown_sdk_space()?.client().get_room(&id))
            {
                crate::dialogs::join_sheet::apply_after_join(room, &choices);
            }
            // End the borrow first. `set_space` replaces the space.
            let space = view.imp().space.borrow().clone();
            if let Some(space) = space {
                view.set_space(&space);
            }
            crate::application::open_room_from(view, &opened, stamp);
        });
    }
}

impl SpaceView {
    /// `None` while no space shows.
    pub(super) fn shown_sdk_space(&self) -> Option<matrix_sdk::Room> {
        self.imp()
            .space
            .borrow()
            .as_ref()
            .and_then(RoomObject::room)
    }
}

const TOPIC_LINES: i32 = 4;

// Assumes about 50 characters per collapsed line.
fn topic_is_long(topic: &str) -> bool {
    let lines = usize::try_from(TOPIC_LINES).unwrap_or(4);
    topic.trim().lines().count() > lines || topic.trim().chars().count() > lines * 50
}
