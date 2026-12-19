//! Home: the catch-up page in the docked pane when no conversation is docked
//! (`crate::window::home_min_width`). Requests come first, then people, then rooms.

use std::collections::{HashMap, HashSet};

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::Client;

use crate::models::{RoomObject, Roster};

pub(crate) mod digest;
pub(crate) mod feed;
#[cfg(test)]
pub(crate) mod figures;
mod greeting;
pub(crate) mod requests;
pub(crate) mod sort;
pub(crate) mod sort_control;
pub(crate) mod space_filter;
mod walk;
pub(crate) mod whats_new;

use feed::{FeedRow, Mention};
use space_filter::SpaceTile;

const FEED_COALESCE_MS: u64 = 200;

type RoomActivated = Box<dyn Fn(RoomObject)>;
type ShowAllUnread = Box<dyn Fn()>;
// Reads the buddy list's cache of space children, so the filter counts what the badges count.
type SpaceChildren = Box<dyn Fn() -> HashMap<String, HashSet<String>>>;
type ClientSource = Box<dyn Fn() -> Option<Client>>;
type Shown = Vec<(RoomObject, Option<Mention>)>;

mod imp {
    use std::cell::{Cell, RefCell};

    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/ceearrbee/Breve/home.ui")]
    pub struct HomeView {
        #[template_child]
        pub quiet_icon: TemplateChild<gtk::Image>,
        #[template_child]
        pub page: TemplateChild<gtk::Box>,
        #[template_child]
        pub greeting_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub summary_heading: TemplateChild<gtk::Box>,
        #[template_child]
        pub summary_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub unread_open_first: TemplateChild<gtk::Button>,
        #[template_child]
        pub sort_slot: TemplateChild<adw::Bin>,
        #[template_child]
        pub space_chips: TemplateChild<gtk::FlowBox>,
        #[template_child]
        pub requests_zone: TemplateChild<gtk::Box>,
        #[template_child]
        pub requests_heading: TemplateChild<gtk::Box>,
        #[template_child]
        pub requests_count: TemplateChild<gtk::Label>,
        #[template_child]
        pub invites_list: TemplateChild<gtk::ListView>,
        #[template_child]
        pub knocks_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub dms_zone: TemplateChild<gtk::Box>,
        #[template_child]
        pub dms_heading: TemplateChild<gtk::Box>,
        #[template_child]
        pub dms_count: TemplateChild<gtk::Label>,
        #[template_child]
        pub dms_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub rooms_zone: TemplateChild<gtk::Box>,
        #[template_child]
        pub rooms_heading: TemplateChild<gtk::Box>,
        #[template_child]
        pub rooms_count: TemplateChild<gtk::Label>,
        #[template_child]
        pub rooms_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub unread_all: TemplateChild<gtk::Button>,
        #[template_child]
        pub muted_zone: TemplateChild<gtk::Expander>,
        #[template_child]
        pub muted_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub muted_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub quiet_zone: TemplateChild<gtk::Box>,
        #[template_child]
        pub whats_new_zone: TemplateChild<gtk::Box>,
        #[template_child]
        pub whats_new_version: TemplateChild<gtk::Label>,
        #[template_child]
        pub whats_new_lines: TemplateChild<gtk::Label>,
        #[template_child]
        pub whats_new_all: TemplateChild<gtk::Button>,
        #[template_child]
        pub whats_new_close: TemplateChild<gtk::Button>,
        #[template_child]
        pub steps_slot: TemplateChild<adw::Bin>,
        pub(super) roster: RefCell<Option<Roster>>,
        pub(super) mentions: RefCell<Option<crate::models::MentionLog>>,
        pub(super) on_room_activated: RefCell<Option<RoomActivated>>,
        pub(super) on_show_all_unread: RefCell<Option<ShowAllUnread>>,
        pub(super) space_children: RefCell<Option<SpaceChildren>>,
        pub(super) client_source: RefCell<Option<ClientSource>>,
        /// `None` means every space.
        pub(super) space_filter: RefCell<Option<String>>,
        pub(super) chips_shown: RefCell<Option<(Vec<SpaceTile>, Option<String>)>>,
        /// What the lists show now, so a pass with nothing new builds no row.
        pub(super) dms_shown: RefCell<Shown>,
        pub(super) rooms_shown: RefCell<Shown>,
        pub(super) muted_shown: RefCell<Shown>,
        pub(super) waits: Cell<bool>,
        pub(super) invites: Cell<u32>,
        pub(super) knocks: Cell<usize>,
        pub(super) sort_listener: RefCell<Option<glib::SignalHandlerId>>,
        /// A pass was requested while the page was hidden, so the next map runs it.
        pub(super) stale: Cell<bool>,
        pub(super) greeting_clock: RefCell<Option<glib::SourceId>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for HomeView {
        const NAME: &'static str = "BreveHomeView";
        type Type = super::HomeView;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for HomeView {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            crate::appearance::follow_scale(&*self.quiet_icon, 48, gtk::Image::set_pixel_size);
            obj.connect_map(|home| {
                if home.imp().stale.replace(false) {
                    home.apply();
                }
            });
            greeting::follow(&obj);
            obj.connect_lists();
            obj.connect_sort();
            obj.setup_whats_new();
            self.steps_slot
                .set_child(Some(&crate::onboarding::checklist_card::new(
                    crate::onboarding::checklist_card::Place::Home,
                )));
            obj.connect_map(|home| {
                home.offer_walk();
                home.refresh_requests();
            });
        }

        fn dispose(&self) {
            if let Some(id) = self.sort_listener.take() {
                crate::settings::disconnect(id);
            }
        }
    }
    // A boxed closure can't be `Debug`.
    impl std::fmt::Debug for HomeView {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("HomeView")
        }
    }

    impl WidgetImpl for HomeView {}
    impl BinImpl for HomeView {}
}

glib::wrapper! {
    pub struct HomeView(ObjectSubclass<imp::HomeView>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for HomeView {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl HomeView {
    pub(crate) fn set_roster(&self, roster: &Roster) {
        let imp = self.imp();
        imp.roster.replace(Some(roster.clone()));
        let invites = roster.invites.clone();
        imp.invites_list
            .set_model(Some(&requests::invite_model(&invites)));
        let id = invites.connect_items_changed(weak!(self as home, move |model, _, _, _| {
            home.imp().invites.set(model.n_items());
            home.apply_requests();
        }));
        self.disconnect_on_destroy(invites.upcast_ref(), id);
        imp.invites.set(invites.n_items());

        // The models outlive the page and each handler starts a timer, so disconnect on destroy.
        let pass = self.coalesced_pass();
        let unread = roster.home_unread.clone();
        let id = unread.connect_items_changed(move |_, _, _, _| pass());
        self.disconnect_on_destroy(unread.upcast_ref(), id);
        let pass = self.coalesced_pass();
        let spaces = roster.spaces.clone();
        let id = spaces.connect_items_changed(move |_, _, _, _| pass());
        self.disconnect_on_destroy(spaces.upcast_ref(), id);
        self.apply();
    }

    fn disconnect_on_destroy(&self, model: &gtk::gio::ListModel, id: glib::SignalHandlerId) {
        let model = model.clone();
        crate::support::widgets::on_destroy(self, move || model.disconnect(id));
    }

    pub(crate) fn set_mention_log(&self, mentions: &crate::models::MentionLog) {
        self.imp().mentions.replace(Some(mentions.clone()));
        let pass = self.coalesced_pass();
        let model = mentions.model();
        let id = model.connect_items_changed(move |_, _, _, _| pass());
        // The application owns the mention log, which outlives a window that is reopened.
        crate::support::widgets::on_destroy(self, move || model.disconnect(id));
        self.apply();
    }

    /// Takes the space children from `source`, so Home doesn't walk the hierarchy a second time.
    pub(crate) fn set_space_children_source(
        &self,
        source: impl Fn() -> HashMap<String, HashSet<String>> + 'static,
    ) {
        self.imp().space_children.replace(Some(Box::new(source)));
        self.apply();
    }

    pub(crate) fn set_client_source(&self, source: impl Fn() -> Option<Client> + 'static) {
        self.imp().client_source.replace(Some(Box::new(source)));
        self.refresh_requests();
    }

    pub(crate) fn connect_show_all_unread(&self, callback: impl Fn() + 'static) {
        self.imp()
            .on_show_all_unread
            .replace(Some(Box::new(callback)));
    }

    pub(crate) fn connect_room_activated(&self, callback: impl Fn(RoomObject) + 'static) {
        self.imp()
            .on_room_activated
            .replace(Some(Box::new(callback)));
    }

    /// For a caller with no signal of its own. A hidden page waits for its next map. Requests
    /// aren't re-read here. Knocks reach the page through the buddy list count and the map.
    pub(crate) fn refresh(&self) {
        if !self.is_mapped() {
            self.imp().stale.set(true);
            return;
        }
        self.apply();
    }

    /// Called when the buddy list's request count changes.
    pub(crate) fn refresh_requests(&self) {
        let client = self
            .imp()
            .client_source
            .borrow()
            .as_ref()
            .and_then(|source| source());
        let Some(client) = client else {
            return;
        };
        requests::load_knocks(
            &self.imp().knocks_list,
            &client,
            weak!(self as home, move |knocks| {
                home.imp().knocks.set(knocks);
                home.apply_requests();
            }),
        );
    }

    pub(crate) fn onboarding_target(
        &self,
        step: crate::onboarding::eligibility::CoachStep,
    ) -> Option<gtk::Widget> {
        use crate::onboarding::eligibility::CoachStep;
        let imp = self.imp();
        let widget: gtk::Widget = match step {
            CoachStep::HomeSpaces => imp.space_chips.get().upcast(),
            CoachStep::HomeWaiting => imp.summary_heading.get().upcast(),
            CoachStep::HomePeople => imp.dms_zone.get().upcast(),
            _ => return None,
        };
        (widget.is_mapped() && widget.width() > 0).then_some(widget)
    }

    // Row clicks open the conversation through the buddy list's own path, so Home and the buddy
    // list then stay in sync.
    fn connect_lists(&self) {
        let imp = self.imp();
        for list in [&*imp.dms_list, &*imp.rooms_list, &*imp.muted_list] {
            list.connect_row_activated(weak!(self as home, move |_, row| {
                let room = row
                    .child()
                    .and_downcast::<FeedRow>()
                    .and_then(|row| row.room());
                if let Some(room) = room {
                    home.activate_room(&room);
                }
            }));
        }
        imp.invites_list
            .set_factory(Some(&requests::invite_factory()));
        imp.unread_all
            .connect_clicked(weak!(self as home, move |_| {
                if let Some(callback) = home.imp().on_show_all_unread.borrow().as_ref() {
                    callback();
                }
            }));
        for (heading, name) in [
            (&*imp.requests_heading, gettextrs::gettext("Requests")),
            (&*imp.dms_heading, gettextrs::gettext("Direct Messages")),
            (&*imp.rooms_heading, gettextrs::gettext("Rooms")),
        ] {
            heading.update_property(&[gtk::accessible::Property::Label(&name)]);
        }
    }

    // Follows the setting live, so a choice in one window reaches Home in another.
    fn connect_sort(&self) {
        let imp = self.imp();
        imp.sort_slot.set_child(Some(&sort_control::sort_button(
            crate::settings::catch_up_sort(),
            crate::settings::set_catch_up_sort,
        )));
        let id = crate::settings::connect_changed(
            "home-sort",
            crate::settings::HOME_SORT_KEYS,
            weak!(self as home, move |_| home.apply()),
        );
        imp.sort_listener.replace(id);
    }

    fn activate_room(&self, room: &RoomObject) {
        if let Some(callback) = self.imp().on_room_activated.borrow().as_ref() {
            callback(room.clone());
        }
    }

    // At most once per 200 ms. The ranking reads whole models and can't run per message.
    fn coalesced_pass(&self) -> impl Fn() + 'static {
        crate::support::debounce::coalesce(
            FEED_COALESCE_MS,
            weak!(self as home, move || home.pass_when_seen()),
        )
    }

    fn pass_when_seen(&self) {
        if self.is_mapped() {
            self.apply();
        } else {
            self.imp().stale.set(true);
        }
    }

    fn apply(&self) {
        let imp = self.imp();
        let Some(roster) = imp.roster.borrow().clone() else {
            return;
        };
        let mentions = imp.mentions.borrow().clone().unwrap_or_default();
        let children = imp
            .space_children
            .borrow()
            .as_ref()
            .map(|source| source())
            .unwrap_or_default();
        let candidates = feed::candidates(&roster.home_unread, &mentions.model());
        let tiles = space_filter::tiles(&roster, &children, &candidates);
        // A space with nothing unread has no chip and can't stay selected.
        let chosen = imp
            .space_filter
            .borrow()
            .clone()
            .filter(|id| tiles.iter().any(|tile| &tile.id == id));
        imp.space_filter.replace(chosen.clone());
        self.apply_chips(tiles, chosen.clone());

        let space = chosen.and_then(|id| children.get(&id).cloned());
        let lists = feed::lists(
            &roster,
            &mentions.model(),
            crate::settings::catch_up_sort(),
            space.as_ref(),
        );
        let newest = feed::newest_mentions(&mentions.model());
        let with_mentions = |rooms: Vec<RoomObject>| -> Shown {
            rooms
                .into_iter()
                .map(|room| {
                    let mention = newest.get(&room.room_id()).cloned();
                    (room, mention)
                })
                .collect()
        };
        fill(
            &imp.dms_list,
            &imp.dms_shown,
            with_mentions(lists.direct_rooms),
        );
        fill(
            &imp.rooms_list,
            &imp.rooms_shown,
            with_mentions(lists.rooms),
        );
        fill(
            &imp.muted_list,
            &imp.muted_shown,
            with_mentions(lists.muted),
        );

        let dm_count = imp.dms_shown.borrow().len();
        let rooms = imp.rooms_shown.borrow().len();
        let muted = imp.muted_shown.borrow().len();
        imp.dms_zone.set_visible(dm_count > 0);
        imp.dms_count.set_label(&dm_count.to_string());
        imp.rooms_zone.set_visible(rooms > 0);
        imp.rooms_count.set_label(&rooms.to_string());
        imp.muted_zone.set_visible(muted > 0);
        imp.muted_label
            .set_label(&digest::muted_label(lists.muted_total.max(muted)));
        imp.unread_all.set_visible(lists.overflow);
        imp.unread_open_first.set_visible(lists.waits);
        imp.summary_label
            .set_label(&digest::waiting_label(lists.total));
        // A page with requests alone shows no "0 conversations wait".
        imp.summary_label.set_visible(lists.total > 0);
        imp.waits.set(lists.waits);
        self.apply_requests();
    }

    fn apply_chips(&self, tiles: Vec<SpaceTile>, chosen: Option<String>) {
        let imp = self.imp();
        let key = (tiles, chosen);
        let same_spaces = imp
            .chips_shown
            .borrow()
            .as_ref()
            .is_some_and(|(shown, _)| space_filter::same_spaces(shown, &key.0));
        if imp.chips_shown.borrow().as_ref() == Some(&key) {
            return;
        }
        imp.chips_shown.replace(Some(key.clone()));
        let (tiles, chosen) = key;
        imp.space_chips.set_visible(!tiles.is_empty());
        if same_spaces && !tiles.is_empty() {
            self.restyle_chips(&tiles, chosen.as_deref());
        } else {
            self.rebuild_chips(&tiles, chosen.as_deref());
        }
    }

    fn restyle_chips(&self, tiles: &[SpaceTile], chosen: Option<&str>) {
        let imp = self.imp();
        let wanted = std::iter::once(None).chain(tiles.iter().map(Some));
        for (index, tile) in (0..).zip(wanted) {
            let chip = imp
                .space_chips
                .child_at_index(index)
                .and_then(|child| child.child())
                .and_downcast::<gtk::ToggleButton>();
            if let Some(chip) = chip {
                if let Some(tile) = tile {
                    space_filter::style_chip(&chip, tile);
                }
                chip.set_active(chosen == tile.map(|tile| tile.id.as_str()));
            }
        }
    }

    fn rebuild_chips(&self, tiles: &[SpaceTile], chosen: Option<&str>) {
        let imp = self.imp();
        let had_focus = imp.space_chips.focus_child().is_some();
        imp.space_chips.remove_all();
        if tiles.is_empty() {
            return;
        }
        let every = space_filter::chip(None);
        every.set_active(chosen.is_none());
        self.on_chip(&every, None);
        imp.space_chips.append(&every);
        let mut focus = every.clone();
        for tile in tiles {
            let chip = space_filter::chip(Some(tile));
            chip.set_group(Some(&every));
            if chosen == Some(tile.id.as_str()) {
                chip.set_active(true);
                focus = chip.clone();
            }
            self.on_chip(&chip, Some(tile.id.clone()));
            imp.space_chips.append(&chip);
        }
        if had_focus {
            focus.grab_focus();
        }
    }

    // Runs the pass on idle. It can rebuild the chips, including the clicked one.
    fn on_chip(&self, chip: &gtk::ToggleButton, space: Option<String>) {
        chip.connect_toggled(weak!(self as home, move |chip| {
            if !chip.is_active() {
                return;
            }
            home.imp().space_filter.replace(space.clone());
            glib::idle_add_local_once(glib::clone!(
                #[weak]
                home,
                move || home.apply()
            ));
        }));
    }

    fn apply_requests(&self) {
        let imp = self.imp();
        let requests = imp.invites.get() as usize + imp.knocks.get();
        imp.requests_zone.set_visible(requests > 0);
        imp.requests_count.set_label(&requests.to_string());
        imp.invites_list.set_visible(imp.invites.get() > 0);
        let quiet = !imp.waits.get() && requests == 0;
        imp.quiet_zone.set_visible(quiet);
        imp.summary_heading.set_visible(!quiet);
    }

    // "Close" removes it until the next upgrade.
    fn setup_whats_new(&self) {
        let imp = self.imp();
        let running = crate::config::VERSION;
        let seen = crate::settings::WHATS_NEW_SEEN.get();
        // A fresh install records its version and shows no card, as the tour teaches a new user.
        if seen.is_empty() {
            crate::settings::WHATS_NEW_SEEN.set(running);
        }
        let show = whats_new::should_show(running, &seen);
        imp.whats_new_zone.set_visible(show);
        if !show {
            return;
        }
        imp.whats_new_version
            .set_label(&whats_new::version_label(running));
        imp.whats_new_lines
            .set_label(&whats_new::lines().join("\n"));
        // Group role, which unlike an alert or live region doesn't interrupt.
        imp.whats_new_zone
            .update_property(
                &[gtk::accessible::Property::Label(&whats_new::version_label(
                    running,
                ))],
            );
        imp.whats_new_close
            .connect_clicked(weak!(self as home, move |_| {
                crate::settings::WHATS_NEW_SEEN.set(crate::config::VERSION);
                home.imp().whats_new_zone.set_visible(false);
            }));
        imp.whats_new_all.connect_clicked(|button| {
            button.activate_action("app.release-notes", None).ok();
        });
    }
}

// Nothing new keeps every row. A row follows changes of its room itself.
// Otherwise rows rebind in place so keyboard focus survives.
fn fill(list: &gtk::ListBox, held: &std::cell::RefCell<Shown>, rows: Shown) {
    if *held.borrow() == rows {
        return;
    }
    let mut index = 0;
    for (room, mention) in &rows {
        let row = list
            .row_at_index(index)
            .and_then(|holder| holder.child())
            .and_downcast::<FeedRow>();
        if let Some(row) = row {
            row.bind(room, mention.clone());
        } else {
            // Append first so the row can set the accessible text of the list row that holds it.
            let row = FeedRow::default();
            list.append(&row);
            row.bind(room, mention.clone());
        }
        index += 1;
    }
    let lost_focus = std::iter::from_fn(|| list.row_at_index(index)).fold(false, |was, extra| {
        let focused = was || extra.has_focus() || extra.focus_child().is_some();
        if let Some(row) = extra.child().and_downcast::<FeedRow>() {
            row.unbind();
        }
        list.remove(&extra);
        focused
    });
    if lost_focus && index > 0 {
        if let Some(last) = list.row_at_index(index - 1) {
            last.grab_focus();
        }
    }
    held.replace(rows);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unread(id: &str, name: &str, direct: bool) -> RoomObject {
        let room = glib::Object::new::<RoomObject>();
        room.set_room_id(id);
        room.set_display_name(name);
        room.set_unread_count(2u32);
        room.set_has_unread(true);
        room.set_is_direct(direct);
        room
    }

    #[test]
    fn empty_page_says_so() {
        skip_without_gtk!();
        let home = HomeView::default();
        home.set_roster(&Roster::new());
        let imp = home.imp();
        assert!(imp.quiet_zone.get_visible());
        assert!(!imp.summary_heading.get_visible());
        assert!(!imp.dms_zone.get_visible());
        assert!(!imp.rooms_zone.get_visible());
        assert!(!imp.requests_zone.get_visible());
    }

    #[test]
    fn people_and_rooms_wait_apart() {
        skip_without_gtk!();
        let roster = Roster::new();
        roster.insert_synthetic(&unread("!ana:example.org", "Ana", true));
        roster.insert_synthetic(&unread("!book:example.org", "Book club", false));
        roster.insert_synthetic(&unread("!dev:example.org", "Dev", false));
        let home = HomeView::default();
        home.set_roster(&roster);
        let imp = home.imp();
        assert!(!imp.quiet_zone.get_visible());
        assert_eq!(imp.dms_shown.borrow().len(), 1);
        assert_eq!(imp.rooms_shown.borrow().len(), 2);
        assert_eq!(imp.summary_label.label(), "3 conversations are waiting");
        assert_eq!(imp.dms_count.label(), "1");

        let first = imp.rooms_list.first_child();
        home.apply();
        assert_eq!(imp.rooms_list.first_child(), first, "the rows stay");
    }

    #[test]
    fn waiting_invite_is_request() {
        skip_without_gtk!();
        let roster = Roster::new();
        let invite = glib::Object::new::<RoomObject>();
        invite.set_room_id("!inv:example.org");
        invite.set_is_invite(true);
        roster.insert_synthetic(&invite);
        let home = HomeView::default();
        home.set_roster(&roster);
        let imp = home.imp();
        assert!(imp.requests_zone.get_visible());
        assert_eq!(imp.requests_count.label(), "1");
        assert!(!imp.quiet_zone.get_visible());
    }

    #[test]
    fn muted_room_collapses_one_line() {
        skip_without_gtk!();
        let roster = Roster::new();
        let muted = unread("!m:example.org", "Memes", false);
        muted.set_is_muted(true);
        roster.insert_synthetic(&muted);
        let home = HomeView::default();
        home.set_roster(&roster);
        let imp = home.imp();
        assert!(imp.muted_zone.get_visible());
        assert!(!imp.rooms_zone.get_visible());
        assert!(imp.quiet_zone.get_visible(), "quiet zone shown");
    }

    #[test]
    fn muted_list_capped_counts_all() {
        skip_without_gtk!();
        let roster = Roster::new();
        for n in 0..(digest::FEED_CAP + 8) {
            let muted = unread(&format!("!m{n}:hs"), "Memes", false);
            muted.set_is_muted(true);
            roster.insert_synthetic(&muted);
        }
        let home = HomeView::default();
        home.set_roster(&roster);
        let imp = home.imp();
        assert_eq!(imp.muted_shown.borrow().len(), digest::FEED_CAP);
        assert_eq!(
            imp.muted_label.label(),
            digest::muted_label(digest::FEED_CAP + 8)
        );
    }

    #[test]
    fn hidden_pass_waits_for_map() {
        skip_without_gtk!();
        let roster = Roster::new();
        let home = HomeView::default();
        home.set_roster(&roster);
        roster.insert_synthetic(&unread("!late:example.org", "Late", false));
        home.pass_when_seen();
        assert!(home.imp().stale.get(), "an unmapped page waits");
        assert!(home.imp().rooms_shown.borrow().is_empty());
    }

    #[test]
    fn hidden_refresh_waits_for_map() {
        skip_without_gtk!();
        let roster = Roster::new();
        let home = HomeView::default();
        home.set_roster(&roster);
        roster.insert_synthetic(&unread("!late:example.org", "Late", false));
        home.refresh();
        assert!(home.imp().stale.get(), "an unmapped page waits");
        assert!(home.imp().rooms_shown.borrow().is_empty());
    }

    #[test]
    fn visible_refresh_reads_no_requests() {
        use gtk::prelude::*;

        skip_without_gtk!();
        let roster = Roster::new();
        let home = HomeView::default();
        home.set_roster(&roster);
        let asked = std::rc::Rc::new(std::cell::Cell::new(0_u32));
        let seen = asked.clone();
        home.set_client_source(move || {
            seen.set(seen.get() + 1);
            None
        });
        let window = gtk::Window::new();
        window.set_child(Some(&home));
        window.present();
        assert!(crate::test_support::pump_until(|| home.is_mapped()));
        let before = asked.get();
        home.refresh();
        let after = asked.get();
        window.destroy();
        assert_eq!(after, before, "no refresh request");
    }

    fn watched(model: &gtk::gio::ListModel) -> bool {
        let id =
            glib::subclass::SignalId::lookup("items-changed", gtk::gio::ListModel::static_type())
                .expect("items-changed");
        glib::signal::signal_has_handler_pending(model, id, None, false)
    }

    #[test]
    fn closed_page_drops_model_handlers() {
        skip_without_gtk!();
        let roster = Roster::new();
        let models: [gtk::gio::ListModel; 3] = [
            roster.invites.clone().upcast(),
            roster.home_unread.clone().upcast(),
            roster.spaces.clone().upcast(),
        ];
        let before = models.each_ref().map(watched);
        let home = HomeView::default();
        home.set_roster(&roster);
        assert!(models.iter().all(watched), "the page listens");

        drop(home);
        assert_eq!(models.each_ref().map(watched), before);
    }
}
