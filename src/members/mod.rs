//! Member list of the open room, loaded on demand. A row stands for an identity,
//! and a grouped identity opens to its accounts (see [`crate::identity`]).

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gio;
use matrix_sdk::Room;

use crate::models::{build_member_list_sliced, IdentityObject, RoomObject};

mod row;
mod select;
mod tree;

// Wait after a burst's first member event before reloading. A steady stream reloads this often.
const MEMBER_RELOAD_MS: u64 = 1500;

mod imp {
    use std::cell::{OnceCell, RefCell};
    use std::rc::Rc;

    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/ceearrbee/Breve/members.ui")]
    pub struct MembersView {
        #[template_child]
        pub members_list: TemplateChild<gtk::ListView>,
        #[template_child]
        pub search_entry: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub invite_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub members_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub knock_banner_holder: TemplateChild<gtk::Box>,
        #[template_child]
        pub members_retry: TemplateChild<gtk::Button>,
        #[template_child]
        pub select_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub select_bar: TemplateChild<gtk::Box>,
        #[template_child]
        pub select_count: TemplateChild<gtk::Label>,
        #[template_child]
        pub select_cancel: TemplateChild<gtk::Button>,
        #[template_child]
        pub select_remove: TemplateChild<gtk::Button>,
        #[template_child]
        pub select_ban: TemplateChild<gtk::Button>,
        #[template_child]
        pub select_mute: TemplateChild<gtk::Button>,
        #[template_child]
        pub select_unmute: TemplateChild<gtk::Button>,
        pub(crate) selection: select::Selection,
        pub(crate) phase: std::cell::Cell<crate::support::list_state::Phase>,
        pub(crate) knock_banner: OnceCell<crate::requests::KnockBanner>,
        pub(crate) store: OnceCell<gio::ListStore>,
        pub(crate) filter_model: OnceCell<gtk::FilterListModel>,
        // Lowercased, shared with the filter closure.
        pub(crate) search_term: Rc<RefCell<String>>,
        pub(crate) room: RefCell<Option<Room>>,
        // On the room's `RoomObject`, which lives for the session. `dispose` disconnects it.
        pub(crate) call_watch: RefCell<Option<(glib::WeakRef<RoomObject>, glib::SignalHandlerId)>>,
        // An older load that is still running its slices stops.
        pub(crate) load: crate::support::generation::Generation,
        // A new load, or `dispose`, drops it.
        pub(crate) member_watch:
            RefCell<Option<[matrix_sdk::event_handler::EventHandlerDropGuard; 2]>>,
        // A member event arrived while the list was off screen. The next map reads the store.
        pub(crate) stale: std::cell::Cell<bool>,
        pub(crate) shown: std::cell::Cell<crate::matrix::MembersShown>,
        pub(crate) order: std::cell::Cell<crate::domain::member_sections::MemberOrder>,
    }

    impl std::fmt::Debug for MembersView {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("MembersView").finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MembersView {
        const NAME: &'static str = "MembersView";
        type Type = super::MembersView;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for MembersView {
        fn dispose(&self) {
            // A load in flight adopts nothing.
            self.load.bump();
            self.member_watch.take();
            if let Some((room, handler)) = self.call_watch.take() {
                if let Some(room) = room.upgrade() {
                    room.disconnect(handler);
                }
            }
        }

        #[expect(clippy::expect_used, reason = "build invariant")]
        fn constructed(&self) {
            self.parent_constructed();
            let store = gio::ListStore::new::<IdentityObject>();

            let term = self.search_term.clone();
            let filter = gtk::CustomFilter::new(move |item| {
                let needle = term.borrow();
                if needle.is_empty() {
                    return true;
                }
                item.downcast_ref::<IdentityObject>()
                    .is_none_or(|person| person.matches(needle.as_str()))
            });
            let (filter_model, selection) = tree::build_model(&store, &filter);
            self.members_list.set_model(Some(&selection));
            self.members_list
                .set_factory(Some(&tree::row_factory(&self.obj())));
            tree::bind_member_sections(&self.members_list);

            // The row isn't a button, so Return and Space work like a click.
            let keys = gtk::EventControllerKey::new();
            keys.connect_key_pressed(glib::clone!(
                #[weak(rename_to = list)]
                self.members_list,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, keyval, _, state| {
                    let menu = opens_menu(keyval, state);
                    if !menu && !crate::support::widgets::activates_the_control(keyval) {
                        return glib::Propagation::Proceed;
                    }
                    let row = list.focus_child().and_then(|child| {
                        crate::support::widgets::descendant::<row::MemberRow>(&child)
                    });
                    if let Some(row) = row {
                        if menu {
                            row.open_menu();
                        } else {
                            row.pressed(state);
                        }
                        return glib::Propagation::Stop;
                    }
                    glib::Propagation::Proceed
                }
            ));
            self.members_list.add_controller(keys);
            self.obj().watch_member_changes();
            self.obj().add_shown_choice();
            // A load in flight reads the store at its end.
            self.obj().connect_map(|view| {
                let loading = view.imp().phase.get() == crate::support::list_state::Phase::Loading;
                if !loading && view.imp().stale.replace(false) {
                    view.refresh_from_store();
                }
            });

            self.invite_button.connect_clicked(glib::clone!(
                #[weak(rename_to = view)]
                self.obj(),
                move |_| {
                    // An `if let` over a borrow holds it for the whole body, so end it first.
                    let room = view.imp().room.borrow().clone();
                    if let Some(room) = room {
                        crate::dialogs::invite_users::present(&view, room);
                    }
                }
            ));

            self.search_entry.connect_search_changed(glib::clone!(
                #[weak(rename_to = view)]
                self.obj(),
                #[weak]
                filter,
                move |entry| {
                    view.imp()
                        .search_term
                        .replace(crate::support::casefold::key(&entry.text()));
                    filter.changed(gtk::FilterChange::Different);
                    view.update_empty_state();
                }
            ));
            filter_model.connect_items_changed(glib::clone!(
                #[weak(rename_to = view)]
                self.obj(),
                move |_, _, _, _| view.update_empty_state()
            ));

            self.members_retry.connect_clicked(glib::clone!(
                #[weak(rename_to = view)]
                self.obj(),
                move |_| view.reload()
            ));

            self.store.set(store).expect("store is set once");
            self.filter_model
                .set(filter_model)
                .expect("filter model is set once");
            self.obj().update_empty_state();
            self.obj().setup_selection();
        }
    }

    impl WidgetImpl for MembersView {}
    impl BinImpl for MembersView {}
}

glib::wrapper! {
    pub struct MembersView(ObjectSubclass<imp::MembersView>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for MembersView {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl MembersView {
    /// Does nothing if the object has no SDK room, as in a test.
    pub(crate) fn load(&self, room: &RoomObject) {
        let Some(sdk_room) = room.room() else {
            return;
        };
        if !self.is_showing_room(sdk_room.room_id()) {
            self.end_selection();
        }
        self.imp().room.replace(Some(sdk_room.clone()));
        self.watch_call(room);
        self.watch_members(&sdk_room);
        self.load_knocks(&sdk_room);
        self.refresh_invite_gate(&sdk_room);
        self.fetch_members(sdk_room, true);
    }

    // Reloads on a member event from sync (a join, a new name), and a burst loads once.
    fn watch_members(&self, room: &Room) {
        let (guards, mut changes) = crate::matrix::watch_member_events(room);
        self.imp().member_watch.replace(Some(guards));
        let view = self.downgrade();
        let reload = crate::support::debounce::coalesce(MEMBER_RELOAD_MS, move || {
            let Some(view) = view.upgrade() else {
                return;
            };
            let loading = view.imp().phase.get() == crate::support::list_state::Phase::Loading;
            if view.is_mapped() && !loading {
                view.refresh_from_store();
            } else {
                view.imp().stale.set(true);
            }
        });
        glib::spawn_future_local(async move {
            while changes.recv().await.is_some() {
                reload();
            }
        });
    }

    // A user who can't invite gets a disabled control whose tooltip names the required level.
    fn refresh_invite_gate(&self, room: &Room) {
        let room = room.clone();
        let asked = room.room_id().to_owned();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::invite_power(&room).await },
            move |view, power| {
                // The view may show another room by now.
                if !view.is_showing_room(&asked) {
                    return;
                }
                let button = &view.imp().invite_button;
                button.set_sensitive(power.can);
                button.set_tooltip_text(Some(&invite_tooltip(power)));
            },
        );
    }

    fn load_knocks(&self, room: &Room) {
        let imp = self.imp();
        let banner = imp.knock_banner.get_or_init(|| {
            let banner = crate::requests::KnockBanner::default();
            imp.knock_banner_holder.append(&banner);
            banner
        });
        banner.load(room);
    }

    // Redraws after a contact edit, link or keep-apart change. Handlers drop with the widget.
    fn watch_member_changes(&self) {
        for signal in [
            crate::application::Signal::Contacts,
            crate::application::Signal::Identities,
        ] {
            crate::application::listen(self, signal, weak!(self as view, move || view.reload()));
        }
    }

    // Marks the members in the room's call as the call changes, without a reload. The room
    // list already syncs the call member state. A new load drops the last handler.
    fn watch_call(&self, room: &RoomObject) {
        if let Some((old, handler)) = self.imp().call_watch.take() {
            if let Some(old) = old.upgrade() {
                old.disconnect(handler);
            }
        }
        let handler =
            room.connect_call_count_notify(weak!(self as view, move |_| view.mark_call()));
        self.imp()
            .call_watch
            .replace(Some((room.downgrade(), handler)));
    }

    fn mark_call(&self) {
        let imp = self.imp();
        let Some(sdk_room) = imp.room.borrow().clone() else {
            return;
        };
        let Some(store) = imp.store.get() else {
            return;
        };
        let in_call: std::collections::HashSet<String> =
            crate::matrix::call_participants(&sdk_room)
                .iter()
                .map(ToString::to_string)
                .collect();
        for person in store.iter::<IdentityObject>().flatten() {
            person.mark_room_call(&in_call);
        }
    }

    fn add_shown_choice(&self) {
        let labels: Vec<String> = crate::matrix::MembersShown::ALL
            .into_iter()
            .map(shown_label)
            .collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let choice = gtk::DropDown::from_strings(&labels);
        choice.set_margin_start(6);
        choice.set_margin_end(6);
        choice.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Show",
        ))]);
        let search = self.imp().search_entry.get();
        if let Some(column) = search.parent().and_downcast::<gtk::Box>() {
            column.insert_child_after(&choice, Some(&search));
        }
        self.add_order_choice(choice.upcast_ref());
        choice.connect_selected_notify(weak!(self as view, move |choice| {
            let picked = usize::try_from(choice.selected())
                .ok()
                .and_then(|index| crate::matrix::MembersShown::ALL.get(index).copied())
                .unwrap_or_default();
            if view.imp().shown.replace(picked) != picked {
                view.end_selection();
                view.reload();
            }
        }));
    }

    fn add_order_choice(&self, after: &gtk::Widget) {
        use crate::domain::member_sections::MemberOrder;
        let labels: Vec<String> = MemberOrder::ALL
            .into_iter()
            .map(MemberOrder::label)
            .collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let choice = gtk::DropDown::from_strings(&labels);
        choice.set_margin_start(6);
        choice.set_margin_end(6);
        choice.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Sort",
        ))]);
        if let Some(column) = after.parent().and_downcast::<gtk::Box>() {
            column.insert_child_after(&choice, Some(after));
        }
        choice.connect_selected_notify(weak!(self as view, move |choice| {
            let picked = usize::try_from(choice.selected())
                .ok()
                .and_then(|index| MemberOrder::ALL.get(index).copied())
                .unwrap_or_default();
            // The store holds the members and a new order sends no request to the homeserver. A
            // load in flight continues and reads the new order at its end.
            if view.imp().order.replace(picked) != picked {
                if view.imp().phase.get() == crate::support::list_state::Phase::Loading {
                    view.imp().stale.set(true);
                } else {
                    view.refresh_from_store();
                }
            }
        }));
    }

    /// For use after a removal or a ban. Does nothing if no room is loaded.
    pub(crate) fn reload(&self) {
        let room = self.imp().room.borrow().clone();
        if let Some(sdk_room) = room {
            self.fetch_members(sdk_room, true);
        }
    }

    // Sends no request, as a sync already gave the store the change.
    fn refresh_from_store(&self) {
        let room = self.imp().room.borrow().clone();
        if let Some(sdk_room) = room {
            self.fetch_members(sdk_room, false);
        }
    }

    fn update_empty_state(&self) {
        let imp = self.imp();
        let visible = imp
            .filter_model
            .get()
            .map_or(0, gtk::FilterListModel::n_items);
        let searching = !imp.search_term.borrow().is_empty();
        crate::support::list_state::show(&imp.members_stack, imp.phase.get(), visible, searching);
    }

    fn set_phase(&self, phase: crate::support::list_state::Phase) {
        self.imp().phase.set(phase);
        self.update_empty_state();
    }

    // Only the newest load decides the page.
    fn load_failed(&self, stamp: u64) {
        if self.imp().load.is_current(stamp) {
            self.set_phase(crate::support::list_state::Phase::Failed);
        }
    }

    fn is_showing_room(&self, room_id: &matrix_sdk::ruma::RoomId) -> bool {
        self.imp()
            .room
            .borrow()
            .as_ref()
            .is_some_and(|room| room.room_id() == room_id)
    }

    // Whether load `stamp` of session `session` may still fill this view and the identity index.
    fn members_land(&self, stamp: u64, session: u64) -> bool {
        self.imp().load.is_current(stamp) && crate::matrix::session_is(session)
    }

    // Loads on the GTK thread, a slice at a time.
    fn fetch_members(&self, sdk_room: Room, ask_homeserver: bool) {
        let room_id = sdk_room.room_id().to_string();
        let stamp = self.imp().load.bump();
        let session = crate::matrix::current_session_generation();
        let shown = self.imp().shown.get();
        self.set_phase(crate::support::list_state::Phase::Loading);
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            let result = crate::support::runtime::spawn_tokio_try(async move {
                if ask_homeserver {
                    crate::matrix::load_members(&sdk_room, shown).await
                } else {
                    crate::matrix::load_stored_members(&sdk_room, shown).await
                }
            })
            .await;
            let Some(view) = weak.upgrade() else {
                return;
            };
            match result {
                Ok(members) => {
                    view.land_members(members, &room_id, shown, stamp, session)
                        .await;
                }
                Err(error) => {
                    tracing::warn!(%error, "failed to load room members");
                    view.load_failed(stamp);
                }
            }
        });
    }

    async fn land_members(
        self,
        members: Vec<crate::matrix::MemberInfo>,
        room_id: &str,
        shown: crate::matrix::MembersShown,
        stamp: u64,
        session: u64,
    ) {
        if !self.members_land(stamp, session) {
            return;
        }
        // Update the index first. An open conversation colors and groups by it and must agree
        // with this list. Only joined members make the index.
        if shown == crate::matrix::MembersShown::Joined {
            crate::identity::index::adopt_members(room_id, &members);
        }
        let Some(store) = self.imp().store.get().cloned() else {
            return;
        };
        let weak = self.downgrade();
        let current = move || {
            weak.upgrade()
                .is_some_and(|view| view.members_land(stamp, session))
        };
        let order = self.imp().order.get();
        let after = self.downgrade();
        // The slices yield to the main loop, so a closed view must be able to go.
        drop(self);
        build_member_list_sliced(&store, members, order, &current).await;
        let Some(view) = after.upgrade() else {
            return;
        };
        if current() {
            view.set_phase(crate::support::list_state::Phase::Loaded);
            view.refresh_selection();
            if view.is_mapped() && view.imp().stale.replace(false) {
                view.refresh_from_store();
            }
        }
    }
}

fn opens_menu(key: gtk::gdk::Key, state: gtk::gdk::ModifierType) -> bool {
    let shift = state.contains(gtk::gdk::ModifierType::SHIFT_MASK);
    key == gtk::gdk::Key::Menu || (key == gtk::gdk::Key::F10 && shift)
}

// A refusal names the level the room requires and the level the user has.
fn invite_tooltip(power: crate::matrix::InvitePower) -> String {
    if power.can {
        return gettextrs::gettext("Invite someone to this room");
    }
    gettextrs::gettext("You need power level {needed} to invite people (you have {mine}).")
        .replace("{needed}", &power.needed.to_string())
        .replace("{mine}", &power.mine.to_string())
}

fn shown_label(shown: crate::matrix::MembersShown) -> String {
    use crate::matrix::MembersShown as S;
    match shown {
        S::Joined => gettextrs::gettext("Joined"),
        S::Invited => gettextrs::gettext("Invited"),
        S::Banned => gettextrs::gettext("Banned"),
        S::Left => gettextrs::gettext("Left or Removed"),
    }
}

#[cfg(test)]
mod tests {
    use crate::support::list_state::Phase;

    #[test]
    fn members_shown_labels_are_unique() {
        let labels: std::collections::HashSet<String> = crate::matrix::MembersShown::ALL
            .into_iter()
            .map(super::shown_label)
            .collect();
        assert_eq!(labels.len(), crate::matrix::MembersShown::ALL.len());
    }

    #[test]
    fn stale_failure_leaves_newer_list() {
        use gtk::subclass::prelude::*;
        if !crate::test_support::gtk_init_or_skip() {
            return;
        }
        let view: super::MembersView = glib::Object::new();
        let old = view.imp().load.bump();
        let new = view.imp().load.bump();
        view.set_phase(Phase::Loaded);
        view.load_failed(old);
        assert_eq!(view.imp().phase.get(), Phase::Loaded);
        view.load_failed(new);
        assert_eq!(view.imp().phase.get(), Phase::Failed);
    }

    #[test]
    fn disposed_list_disconnects_room_notify() {
        use glib::prelude::*;
        if !crate::test_support::gtk_init_or_skip() {
            return;
        }
        let room: crate::models::RoomObject = glib::Object::new();
        let id = glib::subclass::SignalId::lookup("notify", room.type_()).expect("notify");
        let detail = Some(glib::Quark::from_str("call-count"));
        let view: super::MembersView = glib::Object::new();
        view.watch_call(&room);
        view.watch_call(&room);
        assert!(glib::signal::signal_has_handler_pending(
            &room, id, detail, false
        ));
        drop(view);
        assert!(!glib::signal::signal_has_handler_pending(
            &room, id, detail, false
        ));
    }

    #[test]
    fn invite_tooltip_names_required_level() {
        let allowed = crate::matrix::InvitePower {
            can: true,
            needed: 0,
            mine: 50,
        };
        assert_eq!(
            super::invite_tooltip(allowed),
            "Invite someone to this room"
        );

        let refused = crate::matrix::InvitePower {
            can: false,
            needed: 50,
            mine: 0,
        };
        let text = super::invite_tooltip(refused);
        assert!(text.contains("50"), "room asks for {text}");
        assert!(text.contains('0'), "user holds {text}");
    }

    use super::*;

    // Built from a member snapshot, the way `build_member_list` does.
    fn identity_from_accounts(accounts: &[(&str, &str, i64)]) -> IdentityObject {
        let members: Vec<crate::matrix::MemberInfo> = accounts
            .iter()
            .map(|(user_id, name, power)| crate::matrix::MemberInfo {
                user_id: matrix_sdk::ruma::UserId::parse(*user_id).expect("a user id"),
                display_name: Some((*name).to_owned()),
                name_ambiguous: false,
                avatar_url: None,
                power_level: *power,
                muted: *power < 0,
                default_level: 0,
                own_level: 100,
                can_kick: false,
                can_ban: false,
                can_unban: false,
                can_change_power: false,
                can_redact_others: false,
                is_service: false,
                in_a_call: false,
                in_room_call: false,
                status: String::new(),
                since_ms: None,
            })
            .collect();
        let rule: Vec<crate::identity::Account> = members
            .iter()
            .map(|info| crate::identity::Account {
                user_id: info.user_id.to_string(),
                display_name: info.display_name.clone(),
                power_level: info.power_level,
            })
            .collect();
        let by_id: std::collections::HashMap<String, crate::matrix::MemberInfo> = members
            .into_iter()
            .map(|info| (info.user_id.to_string(), info))
            .collect();
        // Turn the automatic rule on, so the test doesn't depend on settings.
        let identities = crate::identity::group_accounts(&rule, &[], &[], true);
        IdentityObject::from_identity(&identities[0], &by_id)
    }

    #[test]
    fn members_view_builds_template_model() {
        skip_without_gtk!();
        let view = MembersView::default();
        assert!(view.imp().store.get().is_some());
        assert!(view.imp().members_list.model().is_some());
    }

    #[test]
    fn single_account_no_children() {
        skip_without_gtk!();
        let person = identity_from_accounts(&[("@alice:example.org", "Alice", 0)]);
        assert_eq!(person.account_count(), 1);
        assert!(person.child_model().is_none(), "no arrow");
    }

    #[test]
    fn two_account_person_lists_both() {
        skip_without_gtk!();
        let person = identity_from_accounts(&[
            ("@alice:example.org", "Alice", 0),
            ("@alice:other.org", "Alice", 50),
        ]);
        assert_eq!(person.account_count(), 2);
        let children = person.child_model().expect("two accounts open");
        assert_eq!(children.n_items(), 2);
        // A group by name has the lowest power of its accounts, which sets the section. Each
        // account keeps its own.
        assert_eq!(person.power_level(), 0);
        let levels: Vec<i64> = (0..children.n_items())
            .filter_map(|at| {
                children
                    .item(at)
                    .and_downcast::<crate::models::MemberObject>()
            })
            .map(|member| member.power_level())
            .collect();
        assert!(levels.contains(&50), "{levels:?}");
    }

    #[test]
    fn grouped_person_lists_account_names() {
        skip_without_gtk!();
        let person = identity_from_accounts(&[
            ("@alice:example.org", "Alice", 0),
            ("@alice:other.org", "Alice", 0),
        ]);
        let row = row::MemberRow::default();
        row.bind_member_identity(&person, None, &MembersView::default());
        assert!(row.imp().account_label.is_visible());
        assert_eq!(
            row.imp().account_label.label(),
            "Alice (example.org) · Alice (other.org)"
        );
        row.unbind();
        assert!(!row.imp().account_label.is_visible());

        let account = person.primary().expect("an account");
        row.bind_account(&account, None, &MembersView::default());
        assert_eq!(row.imp().name_label.label(), "Alice");
        assert_eq!(row.imp().account_label.label(), account.user_id());
        row.unbind();

        let alone = identity_from_accounts(&[("@bob:example.org", "Bob", 0)]);
        row.bind_member_identity(&alone, None, &MembersView::default());
        assert!(!row.imp().account_label.is_visible());
    }

    // The list reloads while the dialog is open and binds the row to another user.
    #[test]
    fn level_change_targets_asked_person() {
        use crate::matrix::power::{Change, UserLevel};
        skip_without_gtk!();
        let context = glib::MainContext::new();
        let (_server, room) = context.block_on(crate::test_support::on_runtime(async {
            let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
            let room = crate::test_support::mock_joined_room(
                &server,
                matrix_sdk::ruma::room_id!("!members:localhost"),
            )
            .await;
            (server, room)
        }));
        let (alice, bob) = (
            identity_from_accounts(&[("@alice:example.org", "Alice", 25)]),
            identity_from_accounts(&[("@bob:example.org", "Bob", 0)]),
        );
        let (row, view) = (row::MemberRow::default(), MembersView::default());
        row.bind_member_identity(&alice, Some(room.clone()), &view);
        let ask = row.level_ask().expect("a bound row");
        assert_eq!(ask.current, 25);
        row.unbind();
        assert!(row.level_ask().is_none(), "unbound row");
        row.bind_member_identity(&bob, Some(room), &view);
        match ask.change(UserLevel::Exact(7)) {
            Change::Person { user_id, to } => {
                assert_eq!(user_id, "@alice:example.org");
                assert_eq!(to, UserLevel::Exact(7));
            }
            other => panic!("a change of a person, not {other:?}"),
        }
    }

    #[test]
    fn bridge_account_wears_bridge_label() {
        skip_without_gtk!();
        let person = identity_from_accounts(&[("@bot:example.org", "Bot", 0)]);
        let row = row::MemberRow::default();
        row.bind_member_identity(&person, None, &MembersView::default());
        assert!(!row.imp().service_label.is_visible(), "person unmarked");
        person.primary().expect("one account").set_is_service(true);
        assert!(row.imp().service_label.is_visible(), "a bridge is marked");
    }

    #[test]
    fn member_name_takes_person_color() {
        use crate::domain::space_color::{sender_color_index, SENDER_COLOR_CLASSES};

        skip_without_gtk!();
        let person = identity_from_accounts(&[("@alice:example.org", "Alice", 0)]);
        let row = row::MemberRow::default();
        row.bind_member_identity(&person, None, &MembersView::default());
        let color = SENDER_COLOR_CLASSES[sender_color_index("@alice:example.org")];
        assert!(row.imp().name_label.has_css_class(color));
        assert!(row.imp().name_label.has_css_class("member-name"));
        row.unbind();
        assert!(!row.imp().name_label.has_css_class(color));
        assert_eq!(row::name_class("@alice:example.org", true), "own");
        assert_eq!(row::name_class("@alice:example.org", false), color);
    }

    #[test]
    fn member_status_is_second_line() {
        skip_without_gtk!();
        let person = identity_from_accounts(&[("@alice:example.org", "Alice", 0)]);
        let row = row::MemberRow::default();
        row.bind_member_identity(&person, None, &MembersView::default());
        let imp = row.imp();
        assert!(!imp.status_label.is_visible(), "no status, no line");
        person
            .primary()
            .expect("one account")
            .set_status("🎧 Listening");
        assert!(imp.status_label.is_visible());
        assert_eq!(imp.status_label.label(), "🎧 Listening");
        let column = imp.status_label.parent().and_downcast::<gtk::Box>();
        assert_eq!(column, imp.name_label.parent().and_downcast::<gtk::Box>());
        assert_eq!(
            column.map(|column| column.orientation()),
            Some(gtk::Orientation::Vertical),
            "status under name"
        );
    }

    #[test]
    fn search_matches_any_account() {
        skip_without_gtk!();
        let person = identity_from_accounts(&[
            ("@alice:example.org", "Alice", 0),
            ("@work:other.org", "Alice", 0),
        ]);
        assert!(person.matches(&crate::support::casefold::key("work")));
        assert!(person.matches(&crate::support::casefold::key("alice")));
        assert!(!person.matches(&crate::support::casefold::key("bob")));
    }

    // Sections must start at row 0, or the administrators appear above the first heading.
    #[test]
    fn role_sections_span_their_rows() {
        skip_without_gtk!();
        let view = MembersView::default();
        let store = view.imp().store.get().expect("store is set");
        for (at, power) in [100_i64, 100, 50, 0, 0, 0].into_iter().enumerate() {
            store.append(&identity_from_accounts(&[(
                &format!("@u{at}:example.org"),
                "Member",
                power,
            )]));
        }
        let model = view
            .imp()
            .members_list
            .model()
            .expect("the list has a model");
        let sections = model
            .downcast_ref::<gtk::NoSelection>()
            .expect("the list is wrapped in a NoSelection");

        assert_eq!(sections.section(0), (0, 2));
        assert_eq!(sections.section(1), (0, 2));
        assert_eq!(sections.section(2), (2, 3));
        assert_eq!(sections.section(5), (3, 6));
    }

    #[test]
    fn empty_list_names_its_reason() {
        skip_without_gtk!();
        let view = MembersView::default();
        let stack = view.imp().members_stack.get();
        assert_eq!(stack.visible_child_name().as_deref(), Some("loading"));

        view.set_phase(crate::support::list_state::Phase::Failed);
        assert_eq!(stack.visible_child_name().as_deref(), Some("failed"));

        view.set_phase(crate::support::list_state::Phase::Loaded);
        assert_eq!(stack.visible_child_name().as_deref(), Some("empty"));

        view.imp().search_entry.set_text("nobody");
        view.imp().search_term.replace("nobody".to_owned());
        view.update_empty_state();
        assert_eq!(stack.visible_child_name().as_deref(), Some("nomatch"));
    }

    #[test]
    fn load_on_bare_room_noop() {
        skip_without_gtk!();
        let view = MembersView::default();
        // A bare `RoomObject` has no SDK room, so `load` changes nothing.
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        view.load(&room);
        assert_eq!(view.imp().store.get().unwrap().n_items(), 0);
    }

    #[test]
    fn invite_reply_needs_room() {
        skip_without_gtk!();
        let (_runtime, _server, room) = crate::test_support::mock_room();
        let view = MembersView::default();
        assert!(!view.is_showing_room(room.room_id()));
        view.imp().room.replace(Some(room.clone()));
        assert!(view.is_showing_room(room.room_id()));
        assert!(!view.is_showing_room(matrix_sdk::ruma::room_id!("!other:localhost")));
    }

    #[test]
    fn load_lands_in_own_view() {
        skip_without_gtk!();
        crate::matrix::set_session_active(true);
        let view = MembersView::default();
        let session = crate::matrix::current_session_generation();
        let stamp = view.imp().load.bump();
        assert!(view.members_land(stamp, session));
        crate::matrix::retire_session_generation();
        assert!(!view.members_land(stamp, session), "signed out");
        let session = crate::matrix::current_session_generation();
        glib::subclass::prelude::ObjectImpl::dispose(view.imp());
        assert!(!view.members_land(stamp, session), "the view closed");
        crate::matrix::set_session_active(false);
    }
}
