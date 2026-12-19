use std::cell::{OnceCell, RefCell};

use super::*;
use crate::support::widgets::SetClass;

mod state;
pub(crate) use state::{Counts, MinWidths, SpaceState, TreeState};

const SEARCH_REBUILD_MS: u64 = 150;

#[derive(Default, gtk::CompositeTemplate)]
#[template(resource = "/io/github/ceearrbee/Breve/roster.ui")]
pub struct RosterView {
    #[template_child]
    pub identity_card: TemplateChild<gtk::Box>,
    #[template_child]
    pub identity_row: TemplateChild<super::header_layout::HeaderRow>,
    #[template_child]
    pub identity_avatar: TemplateChild<adw::Avatar>,
    #[template_child]
    pub identity_name: TemplateChild<gtk::Label>,
    #[template_child]
    pub day_label: TemplateChild<gtk::Label>,
    #[template_child]
    pub requests_button: TemplateChild<gtk::Button>,
    #[template_child]
    pub requests_count: TemplateChild<gtk::Label>,
    #[template_child]
    pub icon_strip_requests_button: TemplateChild<gtk::Button>,
    #[template_child]
    pub icon_strip_requests_count: TemplateChild<gtk::Label>,
    pub(crate) counts: Counts,
    /// Handler IDs of the current session, which are disconnected when it ends.
    pub session_handlers: RefCell<Vec<(gtk::gio::ListModel, glib::SignalHandlerId)>>,
    #[template_child]
    pub header_start_controls: TemplateChild<gtk::WindowControls>,
    #[template_child]
    pub header_end_controls: TemplateChild<gtk::WindowControls>,
    #[template_child]
    pub columns: TemplateChild<gtk::Box>,
    #[template_child]
    pub header_menu_slot: TemplateChild<adw::Bin>,
    pub day_clock: std::cell::Cell<bool>,
    #[template_child]
    pub presence_orb: TemplateChild<gtk::Box>,
    #[template_child]
    pub presence_button: TemplateChild<gtk::MenuButton>,
    #[template_child]
    pub identity_menu: TemplateChild<gtk::gio::MenuModel>,
    #[template_child]
    pub presence_label: TemplateChild<gtk::Label>,
    #[template_child]
    pub status_box: TemplateChild<gtk::Box>,
    #[template_child]
    pub status_emoji_button: TemplateChild<gtk::MenuButton>,
    #[template_child]
    pub personal_message: TemplateChild<gtk::Entry>,
    /// Last `(emoji, line)` status the homeserver holds, so an identical one is not sent again.
    pub published_status: RefCell<Option<(String, String)>>,
    #[template_child]
    pub recovery_note: TemplateChild<crate::support::notice::Notice>,
    #[template_child]
    pub mentions_button: TemplateChild<gtk::Button>,
    #[template_child]
    pub threads_button: TemplateChild<gtk::Button>,
    #[template_child]
    pub compose_button: TemplateChild<gtk::MenuButton>,
    #[template_child]
    pub home_button: TemplateChild<gtk::Button>,
    #[template_child]
    pub all_button: TemplateChild<gtk::ToggleButton>,
    #[template_child]
    pub dms_button: TemplateChild<gtk::ToggleButton>,
    #[template_child]
    pub favourites_button: TemplateChild<gtk::ToggleButton>,
    #[template_child]
    pub unread_button: TemplateChild<gtk::ToggleButton>,
    #[template_child]
    pub mentions_filter_button: TemplateChild<gtk::ToggleButton>,
    #[template_child]
    pub space_buttons: TemplateChild<gtk::Box>,
    #[template_child]
    pub icon_strip: TemplateChild<gtk::Box>,
    #[template_child]
    pub icon_strip_actions: TemplateChild<gtk::Box>,
    #[template_child]
    pub icon_strip_identity_avatar: TemplateChild<adw::Avatar>,
    #[template_child]
    pub icon_strip_identity_button: TemplateChild<gtk::MenuButton>,
    #[template_child]
    pub sort_menu: TemplateChild<gtk::gio::MenuModel>,
    #[template_child]
    pub sidebar_toggle: TemplateChild<gtk::ToggleButton>,
    #[template_child]
    pub icon_strip_separator: TemplateChild<gtk::Separator>,
    #[template_child]
    pub roster_list: TemplateChild<gtk::Box>,
    #[template_child]
    pub user_search_revealer: TemplateChild<gtk::Revealer>,
    #[template_child]
    pub user_search_button: TemplateChild<gtk::Button>,
    #[template_child]
    pub user_search_content: TemplateChild<adw::ButtonContent>,
    #[template_child]
    pub content_stack: TemplateChild<gtk::Stack>,
    #[template_child]
    pub search_bar: TemplateChild<gtk::Box>,
    #[template_child]
    pub search_entry: TemplateChild<gtk::SearchEntry>,
    #[template_child]
    pub catch_up_revealer: TemplateChild<gtk::Revealer>,
    #[template_child]
    pub catch_up_button: TemplateChild<gtk::Button>,
    #[template_child]
    pub catch_up_content: TemplateChild<adw::ButtonContent>,
    #[template_child]
    pub empty_line: TemplateChild<gtk::Label>,
    #[template_child]
    pub first_run_page: TemplateChild<adw::StatusPage>,
    #[template_child]
    pub sync_failed_page: TemplateChild<adw::StatusPage>,
    /// Sync failed to start, so an empty list shows `sync_failed_page`.
    pub sync_failed: std::cell::Cell<bool>,
    #[template_child]
    pub loading_page: TemplateChild<adw::StatusPage>,
    pub list_loaded: std::cell::Cell<bool>,
    pub last_scroll_us: std::cell::Cell<i64>,
    pub refresh_empty: RefCell<Option<std::rc::Rc<dyn Fn()>>>,
    #[template_child]
    pub sort_button: TemplateChild<gtk::MenuButton>,
    #[template_child]
    pub space_details_button: TemplateChild<gtk::Button>,
    #[template_child]
    pub space_heading_avatar: TemplateChild<adw::Avatar>,
    #[template_child]
    pub space_heading_name: TemplateChild<gtk::Label>,
    #[template_child]
    pub space_heading_stats: TemplateChild<gtk::Label>,
    pub space_heading_binding: RefCell<Option<glib::Binding>>,
    #[template_child]
    pub list_scroller: TemplateChild<gtk::ScrolledWindow>,
    #[template_child]
    pub open_section: TemplateChild<gtk::Box>,
    #[template_child]
    pub open_list: TemplateChild<gtk::ListView>,
    #[template_child]
    pub unified_list: TemplateChild<gtk::ListView>,
    pub grouped_model: OnceCell<gtk::TreeListModel>,
    /// Avatars-only stage, so a heading bound now hides its text.
    pub avatars_only: std::rc::Rc<std::cell::Cell<bool>>,
    pub(crate) tree: TreeState,
    pub(crate) roster: OnceCell<Roster>,
    pub(crate) client: RefCell<Option<Client>>,
    pub(crate) profile_watch: std::cell::Cell<bool>,
    pub(crate) auto_recovery_prompted: std::cell::Cell<bool>,
    /// Latest recovery state. The banner button asks for a key or opens the Encryption page.
    pub(crate) current_recovery: std::cell::Cell<crate::matrix::RecoveryAffordance>,
    pub(crate) on_room_activated: RefCell<Option<RoomActivatedCallback>>,
    pub(crate) on_collapse: RefCell<Option<CollapseCallback>>,
    /// Own record of the stage, as a hidden GTK widget can still report itself visible.
    pub(crate) collapse: std::cell::Cell<crate::domain::layout::Collapse>,
    pub(crate) space: SpaceState,
    pub(crate) diff_task: RefCell<Option<glib::JoinHandle<()>>>,
    pub(crate) recovery_task: RefCell<Option<glib::JoinHandle<()>>>,
    pub(crate) applied_layout: std::cell::Cell<crate::settings::RosterLayout>,
    /// Set while the narrow breakpoint drives the collapse. The handler persists nothing.
    pub(crate) suppress_collapse_persist: std::cell::Cell<bool>,
    pub(crate) widths: MinWidths,
    pub search_base_page: std::cell::RefCell<Option<String>>,
}

impl std::fmt::Debug for RosterView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RosterView").finish_non_exhaustive()
    }
}

#[glib::object_subclass]
impl ObjectSubclass for RosterView {
    const NAME: &'static str = "RosterView";
    type Type = super::RosterView;
    type ParentType = adw::Bin;

    fn class_init(klass: &mut Self::Class) {
        // `Notice` and `HeaderRow` are in the template, so register their types before the bind.
        crate::support::notice::Notice::ensure_type();
        super::header_layout::HeaderRow::ensure_type();
        klass.bind_template();
    }

    fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
        obj.init_template();
    }
}

impl ObjectImpl for RosterView {
    fn constructed(&self) {
        self.parent_constructed();
        crate::appearance::follow_scale(
            &*self.icon_strip_identity_avatar,
            28,
            adw::Avatar::set_size,
        );
        crate::appearance::follow_scale(&*self.space_heading_avatar, 24, adw::Avatar::set_size);
        let roster = Roster::new();
        self.bind_sections(&roster);
        self.connect_invites(&roster);
        self.connect_filter_buttons(&roster);
        self.obj().connect_rail_keys();
        self.connect_search();
        self.connect_identity_recovery_sort();
        let keyed = crate::application::accels::show_key_in_tooltip;
        keyed(
            &self.threads_button,
            crate::support::i18n::N_("All threads"),
            "app.all-threads",
        );
        keyed(
            &self.mentions_button,
            crate::support::i18n::N_("Recent mentions"),
            "app.mentions",
        );
        self.connect_row_metrics_watch();
        self.obj().watch_scrolls();
        self.obj().mount_checklist();
        self.finish(roster);
    }
}

impl RosterView {
    // Watches a narrow key list. This is the app's largest list.
    fn connect_row_metrics_watch(&self) {
        crate::support::widgets::settings_listener_for(
            &*self.obj(),
            "roster-metrics",
            crate::settings::ROSTER_METRICS_KEYS,
            glib::clone!(
                #[weak(rename_to = this)]
                self.obj(),
                move |_| this.imp().refresh_row_metrics()
            ),
        );
    }

    /// Reinstalls only the factories, as the `bind_sections` bindings would stack on a rerun.
    pub(super) fn refresh_row_metrics(&self) {
        let factory = row_factory();
        self.open_list.set_factory(Some(&factory));
        // The tree shares the unified list and keeps one factory, and a new model rebinds its rows.
        let layout = self.applied_layout.get();
        match layout {
            crate::settings::RosterLayout::Tree => {
                self.tree.shape.replace(None);
                self.obj().rebuild_tree_for(layout);
            }
            crate::settings::RosterLayout::Sections => {
                self.unified_list
                    .set_factory(Some(&super::grouped::grouped_factory(&self.avatars_only)));
            }
            crate::settings::RosterLayout::Unified => {
                self.unified_list.set_factory(Some(&factory));
            }
        }
    }

    fn bind_sections(&self, roster: &Roster) {
        let factory = row_factory();

        let stores = roster.thread_stores();
        bind_section(&self.open_list, &roster.open, &factory, &stores);
        add_menu_keys(&self.open_list);
        // `apply_roster_layout` below binds `unified_list`.
        add_menu_keys(&self.unified_list);

        self.connect_catch_up(roster);
        self.connect_window_title(roster);
        self.connect_empty_line(roster);

        // Bound once, so a change of layout stacks no binding.
        self.bind_open_section(roster);

        let layout = crate::settings::roster_layout();
        self.applied_layout.set(layout);
        self.apply_roster_layout(layout, roster);
    }

    /// Unified is one list by activity, tree nests spaces, rooms and threads in one list widget,
    /// anything else is grouped sections. Safe to rerun for a live layout change.
    pub(super) fn apply_roster_layout(
        &self,
        layout: crate::settings::RosterLayout,
        roster: &Roster,
    ) {
        // The tree hides the icon strip, the way out of a space filter, and lists every space. The
        // filter must clear.
        if layout == crate::settings::RosterLayout::Tree && self.space.has_selection() {
            self.obj().clear_space_filter(ViewMode::All);
        }
        self.refresh_recency_active(crate::settings::roster_sort());
        self.refresh_chat_nav_class();
        // Spaces are the tree's root level. It needs no icon strip.
        self.space_buttons
            .set_visible(layout != crate::settings::RosterLayout::Tree);
        self.unified_list
            .set_class("grouped", layout == crate::settings::RosterLayout::Sections);
        match layout {
            crate::settings::RosterLayout::Tree => self.obj().rebuild_tree_for(layout),
            crate::settings::RosterLayout::Sections => {
                let model = self
                    .grouped_model
                    .get_or_init(|| super::grouped::grouped_model(roster));
                self.unified_list
                    .set_model(Some(&gtk::NoSelection::new(Some(model.clone()))));
                self.unified_list
                    .set_factory(Some(&super::grouped::grouped_factory(&self.avatars_only)));
                self.unified_list.set_single_click_activate(true);
            }
            crate::settings::RosterLayout::Unified => bind_section(
                &self.unified_list,
                &roster.unified,
                &row_factory(),
                &roster.thread_stores(),
            ),
        }
        let refresh = self.refresh_empty.borrow().clone();
        if let Some(refresh) = refresh {
            refresh();
        }
    }

    // Bound once, so [`Self::refresh_chat_nav_class`] reapplies the setting.
    fn bind_open_section(&self, roster: &Roster) {
        let obj = self.obj();
        self.refresh_open_section();
        roster
            .open
            .clone()
            .connect_items_changed(weak!(obj, move |_, _, _, _| obj
                .imp()
                .refresh_open_section()));
    }

    pub(super) fn refresh_open_section(&self) {
        let count = self.roster.get().map_or(0, |r| r.open.n_items());
        self.open_section.set_visible(super::open_section_visible(
            crate::settings::chat_navigation(),
            count,
        ));
    }

    /// Sets `.roster-nav` when the roster is the room switcher, as with no tab strip the open room
    /// needs a stronger mark than `.active`.
    pub(super) fn refresh_chat_nav_class(&self) {
        self.refresh_open_section();
        self.obj().set_class(
            "roster-nav",
            crate::settings::chat_navigation() == crate::settings::ChatNavigation::Roster,
        );
    }

    // Tints recency on activity-sorted lists (sections, unified), while the tree keeps space order.
    fn refresh_recency_active(&self, mode: SortMode) {
        let on = crate::settings::roster_layout() != crate::settings::RosterLayout::Tree
            && mode == SortMode::Activity;
        for list in [&self.unified_list, &self.open_list] {
            list.set_class("recency-active", on);
        }
    }

    // Counts unread conversations in the title, like `Breve (3)`, when none is on screen.
    // Reads the Home model, which no filter narrows.
    fn connect_window_title(&self, roster: &Roster) {
        roster.connect_unread_total(crate::application::publish_unread_total);
        let unread = roster.home_unread.clone();
        let weak = self.obj().downgrade();
        unread.connect_items_changed(move |model, _, _, _| {
            let Some(obj) = weak.upgrade() else {
                return;
            };
            let Some(window) = obj.root().and_downcast::<gtk::Window>() else {
                return;
            };
            obj.imp().counts.unread_rooms.set(model.n_items());
            crate::chat_window::retitle(&window);
        });
    }

    // The unread button shows the count and a click opens the most important conversation. Both
    // read the Home model. They agree under a space or search.
    fn connect_catch_up(&self, roster: &Roster) {
        let unread = roster.home_unread.clone();
        let revealer = self.catch_up_revealer.get();
        let content = self.catch_up_content.get();
        let update = move |model: &gtk::FilterListModel| {
            let n = model.n_items();
            revealer.set_reveal_child(n > 0);
            content.set_label(&crate::home::digest::catch_up_label(n));
        };
        update(&unread);
        unread.connect_items_changed(move |model, _, _, _| update(model));
        self.catch_up_button
            .connect_clicked(weak!(self as imp, move |_| imp.obj().catch_up()));
    }

    fn connect_empty_line(&self, roster: &Roster) {
        use super::liveliness::{roster_emptiness, RosterEmptiness};
        let models = Self::empty_state_models(roster);
        let (invites, unified) = (roster.invites.clone(), roster.unified.clone());
        let line = self.empty_line.get();
        let first_run = self.first_run_page.get();
        let loading = self.loading_page.get();
        let all = std::rc::Rc::new(models);
        let obj = self.obj();
        let update = {
            let all = all.clone();
            glib::clone!(
                #[weak]
                obj,
                #[weak]
                line,
                #[weak]
                first_run,
                #[weak]
                loading,
                #[strong]
                invites,
                #[strong]
                unified,
                move || {
                    // Skip the invites and the unified list, the first two models.
                    let sections: u32 = all.iter().skip(2).map(gtk::FilterListModel::n_items).sum();
                    let total = super::liveliness::listed_total(
                        crate::settings::roster_layout(),
                        invites.n_items(),
                        unified.n_items(),
                        sections,
                    );
                    let imp = obj.imp();
                    let search_active = !imp.search_entry.text().is_empty();
                    let showing_all = !imp.space.has_selection()
                        && imp.roster.get().is_none_or(|r| r.view() == ViewMode::All);
                    let state =
                        roster_emptiness(total, search_active, showing_all, imp.list_loaded.get());
                    loading.set_visible(state == RosterEmptiness::Loading);
                    // An empty list after a failed sync doesn't mean a new account.
                    let empty = state == RosterEmptiness::FirstRun;
                    let failed = imp.sync_failed.get();
                    first_run.set_visible(empty && !failed);
                    first_run.set_description(Some(&super::liveliness::first_run_description(
                        invites.n_items(),
                    )));
                    imp.sync_failed_page.set_visible(empty && failed);
                    // Show the line on the rooms page only.
                    let on_rooms =
                        imp.content_stack.visible_child_name().as_deref() == Some("rooms");
                    line.set_visible(state == RosterEmptiness::FilteredEmpty && on_rooms);
                    if line.is_visible() {
                        let term = imp.search_entry.text();
                        if term.is_empty() {
                            line.set_label(&gettextrs::gettext("No conversations in this list."));
                        } else {
                            line.set_label(
                                &gettextrs::gettext("No conversations match “%s”")
                                    .replace("%s", &term),
                            );
                        }
                    }
                }
            )
        };
        update();
        let update = std::rc::Rc::new(update);
        self.refresh_empty.replace(Some(update.clone()));
        for model in all.iter() {
            let update = update.clone();
            model.connect_items_changed(move |_, _, _, _| update());
        }
        // A search can change the view without changing rows. It also updates.
        self.search_entry.connect_search_changed(move |_| update());
    }

    // Invites, unified, then the five sections. [`super::liveliness::listed_total`] picks the
    // total by layout. A live layout change needs no rewire.
    fn empty_state_models(roster: &Roster) -> Vec<gtk::FilterListModel> {
        vec![
            roster.invites.clone(),
            roster.unified.clone(),
            roster.favourites.clone(),
            roster.direct.clone(),
            roster.rooms.clone(),
            roster.low_priority.clone(),
            roster.server_notices.clone(),
        ]
    }

    // Plays the invite sound on arrival and reads each invite's risk from the store. A ban or
    // rule naming the inviter collapses the invite into Possible Spam.
    fn connect_invites(&self, roster: &Roster) {
        let previous = self.counts.invite_baseline.clone();
        roster
            .invites
            .clone()
            .connect_items_changed(move |model, _, _, _| {
                check_invite_risks(model);
                let now = model.n_items();
                if crate::shell::sound::invite_cue_due(previous.replace(Some(now)), now)
                    && crate::settings::INVITE_SOUND.get()
                {
                    crate::shell::sound::play(crate::shell::sound::Event::InviteIn);
                }
            });
    }

    fn connect_page_switch(&self) {
        let obj = self.obj();
        self.content_stack
            .connect_visible_child_name_notify(weak!(obj, move |_| {
                obj.sync_space_heading();
                let refresh = obj.imp().refresh_empty.borrow().clone();
                if let Some(refresh) = refresh {
                    refresh();
                }
            }));
    }

    fn connect_filter_buttons(&self, roster: &Roster) {
        let obj = self.obj();

        for (button, mode) in [
            (&*self.all_button, ViewMode::All),
            (&*self.dms_button, ViewMode::Dms),
            (&*self.favourites_button, ViewMode::Favourites),
            (&*self.unread_button, ViewMode::Unread),
            (&*self.mentions_filter_button, ViewMode::Mentions),
        ] {
            button.connect_toggled(weak!(obj, move |button| {
                if button.is_active() {
                    obj.show_filter_view(mode);
                }
            }));
        }
        self.sidebar_toggle
            .connect_toggled(weak!(obj, move |button| {
                let label = gettextrs::gettext(super::collapse::toggle_label(button.is_active()));
                button.set_tooltip_text(Some(&label));
                button.update_property(&[gtk::accessible::Property::Label(&label)]);
                // Skip while the collapse drives the toggle, which already wrote the setting
                // and applied the stage.
                if obj.imp().suppress_collapse_persist.get() {
                    return;
                }
                let collapse = if button.is_active() {
                    crate::domain::layout::Collapse::IconStrip
                } else {
                    crate::domain::layout::Collapse::List
                };
                obj.set_collapse(collapse);
            }));
        self.space_details_button
            .connect_clicked(weak!(obj, move |_| {
                if let Some(space) = obj.current_space_object() {
                    obj.open_space_home(&space);
                }
            }));
        self.connect_page_switch();
        obj.follow_spaces(roster);

        for list in [self.unified_list.get(), self.open_list.get()] {
            list.connect_activate(
                weak!(obj, move |list, position| obj.row_activated(list, position))
            );
        }
    }

    fn connect_search(&self) {
        let obj = self.obj();

        // A tree rebuild is O(rooms + spaces) and runs once per burst of typing. The filter itself
        // is cheap and stays immediate.
        let rebuild = crate::support::debounce::coalesce(
            SEARCH_REBUILD_MS,
            weak!(obj, move || obj.rebuild_tree()),
        );

        self.search_entry
            .connect_search_changed(weak!(obj, move |entry| {
                let term = entry.text();
                let imp = obj.imp();
                if let Some(roster) = imp.roster.get() {
                    roster.set_search(term.as_str());
                }
                rebuild();
                imp.user_search_revealer.set_reveal_child(!term.is_empty());
                if !term.is_empty() {
                    imp.user_search_content.set_label(
                        &gettextrs::gettext("Find people matching “%s”").replace("%s", &term),
                    );
                }
                let current = imp
                    .content_stack
                    .visible_child_name()
                    .map_or_else(|| "rooms".to_owned(), |s| s.to_string());
                let base = imp.search_base_page.borrow().clone();
                let (page, new_base) = search_transition(base, &current, term.as_str());
                imp.search_base_page.replace(new_base);
                imp.content_stack.set_visible_child_name(&page);
            }));
        self.user_search_button
            .connect_clicked(weak!(obj, move |_| {
                let client = obj.imp().client.borrow().clone();
                if let Some(client) = client {
                    let term = obj.imp().search_entry.text().to_string();
                    crate::new_conversation::present_new_dm(&obj, client, &term);
                }
            }));
    }

    fn connect_identity_recovery_sort(&self) {
        let obj = self.obj();

        obj.setup_self_card();

        // Unlock asks for the recovery key. Create and reset open Security.
        self.recovery_note
            .connect_button_clicked(weak!(obj, move |_| {
                if obj.imp().current_recovery.get() == crate::matrix::RecoveryAffordance::Unlock {
                    obj.prompt_recovery();
                } else {
                    crate::logging::warn_err(
                        "app.security action not found",
                        obj.activate_action("app.security", None),
                    );
                }
            }));

        // The sort menu's radio items share one string state.
        let saved = crate::settings::roster_sort();
        let sort = gtk::gio::SimpleAction::new_stateful(
            "sort",
            Some(glib::VariantTy::STRING),
            &saved.as_key().to_variant(),
        );
        sort.connect_activate(weak!(obj, move |action, target| {
            let Some(name) = target.and_then(glib::Variant::get::<String>) else {
                return;
            };
            // The active item re-sorts nothing.
            if action.state().and_then(|state| state.get::<String>()) == Some(name.clone()) {
                return;
            }
            action.set_state(&name.to_variant());
            obj.imp().apply_sort(SortMode::from_key(&name));
        }));
        let group = gtk::gio::SimpleActionGroup::new();
        group.add_action(&sort);
        obj.insert_action_group("roster", Some(&group));
    }

    fn apply_sort(&self, mode: SortMode) {
        crate::settings::set_roster_sort(mode);
        if let Some(roster) = self.roster.get() {
            roster.set_sort_mode(mode);
        }
        self.refresh_recency_active(mode);
        let label = if mode == SortMode::Activity {
            gettextrs::gettext("Activity")
        } else {
            gettextrs::gettext("Name")
        };
        self.sort_button.set_label(&label);
        self.sort_button
            .update_property(&[gtk::accessible::Property::Label(
                &gettextrs::gettext("Sort order: {order}").replace("{order}", &label),
            )]);
    }

    #[expect(clippy::expect_used, reason = "build invariant")]
    fn finish(&self, roster: Roster) {
        let obj = self.obj();
        self.roster.set(roster).expect("roster is set once");
        // Here, as the saved order needs the model.
        self.apply_sort(crate::settings::roster_sort());
        // Coalesced. The recompute is O(spaces x rooms), and sliding sync emits
        // `items_changed` once per room diff.
        if let Some(roster) = self.roster.get() {
            roster.connect_rooms_changed(crate::support::debounce::coalesce(
                200,
                weak!(obj, move || obj.recompute_space_badges()),
            ));
            obj.connect_home_launcher();
        }
        // An order, a pin or a mute from another device, or a late first read.
        crate::application::listen(
            &*obj,
            crate::application::Signal::SpaceOrder,
            weak!(obj, move || obj.refresh_arrangement()),
        );
        // The account's invite avatar setting, which Element shares.
        crate::application::listen(
            &*obj,
            crate::application::Signal::MediaPreview,
            weak!(obj, move || obj.follow_invite_avatar_setting()),
        );
        // A nickname names a direct message here. A profile edit must reach this list.
        crate::application::listen(
            &*obj,
            crate::application::Signal::Contacts,
            weak!(obj, move || {
                if let Some(roster) = obj.imp().roster.get() {
                    roster.reapply_contact_names();
                }
            }),
        );
        obj.rebuild_spaces();
    }
}

impl WidgetImpl for RosterView {}
impl BinImpl for RosterView {}

// Returns `(page, base)`. A query shows "rooms" and records the base once, and an empty query
// returns to the base, or to the current page when none is recorded.
fn search_transition(base: Option<String>, current: &str, query: &str) -> (String, Option<String>) {
    if query.trim().is_empty() {
        let page = base.unwrap_or_else(|| current.to_owned());
        (page, None)
    } else {
        let new_base = base.or_else(|| Some(current.to_owned()));
        ("rooms".to_owned(), new_base)
    }
}

// A started read is shared. A list change starts reads only for new invites.
fn check_invite_risks(invites: &gtk::FilterListModel) {
    let rooms: Vec<matrix_sdk::Room> = crate::support::list_model::items::<RoomObject>(invites)
        .filter_map(|room| room.room())
        .collect();
    for room in &rooms {
        crate::shell::invite_risk::check(room);
    }
}

#[cfg(test)]
mod empty_tests {

    #[test]
    fn empty_check_counts_server_notices() {
        skip_without_gtk!();
        let roster = crate::models::Roster::new();
        let models = super::RosterView::empty_state_models(&roster);
        let notices = roster.server_notices.clone();
        assert!(models.iter().skip(2).any(|m| m == &notices));
    }
}

#[cfg(test)]
mod search_tests {
    use super::search_transition;

    #[test]
    fn query_opens_rooms_remembers_base() {
        let (page, base) = search_transition(None, "space", "apple");
        assert_eq!(page, "rooms");
        assert_eq!(base, Some("space".to_owned()));
    }

    #[test]
    fn base_is_recorded_only_once() {
        let (page, base) = search_transition(Some("space".to_owned()), "rooms", "apples");
        assert_eq!(page, "rooms");
        assert_eq!(base, Some("space".to_owned()));
    }

    #[test]
    fn clearing_restores_base_forgets_it() {
        let (page, base) = search_transition(Some("space".to_owned()), "rooms", "");
        assert_eq!(page, "space");
        assert_eq!(base, None);
    }

    #[test]
    fn blank_query_without_base_is_noop() {
        let (page, base) = search_transition(None, "rooms", "   ");
        assert_eq!(page, "rooms");
        assert_eq!(base, None);
    }
}
