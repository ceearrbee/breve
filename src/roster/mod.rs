//! The buddy list is a spaces icon strip plus the room list, as grouped sections or one list by
//! activity. Binds to the [`Roster`] model, which the room-list sync stream feeds.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gdk;
use matrix_sdk::Client;

use crate::matrix::{mark_read, mark_unread, NotifMode};
use crate::models::{RoomObject, Roster, SortMode, ThreadObject, ViewMode};
use crate::room_settings::RoomSettingsWindow;

type RoomActivatedCallback = Box<dyn Fn(RoomObject)>;

// Called on a collapse change so the window can move the divider.
type CollapseCallback = Box<dyn Fn(crate::domain::layout::Collapse)>;

mod imp;
mod step;

glib::wrapper! {
    pub struct RosterView(ObjectSubclass<imp::RosterView>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for RosterView {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl RosterView {
    // Records each user scroll, so an update doesn't snap a scroll started at the top back up.
    fn watch_scrolls(&self) {
        let scrolls = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        scrolls.set_propagation_phase(gtk::PropagationPhase::Capture);
        let note = weak!(self as view, move || view
            .imp()
            .last_scroll_us
            .set(glib::monotonic_time()));
        let on_scroll = note.clone();
        scrolls.connect_scroll(move |_, _, _| {
            on_scroll();
            glib::Propagation::Proceed
        });
        let on_end = note.clone();
        scrolls.connect_scroll_end(move |_| on_end());
        scrolls.connect_decelerate(move |_, _, _| note());
        self.imp().list_scroller.add_controller(scrolls);
    }

    fn refresh_room_threads(&self, room: &RoomObject) {
        let Some(sdk_room) = room.room() else {
            return;
        };
        // Shares the minimum gap with the chat view poll. An open room doesn't page again.
        if !crate::matrix::thread_poll_due(sdk_room.room_id()) {
            return;
        }
        let room_id = room.room_id();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::room_threads(sdk_room).await },
            move |view, infos| {
                let Some(roster) = view.imp().roster.get() else {
                    return;
                };
                let threads: Vec<ThreadObject> = infos
                    .iter()
                    .map(|info| {
                        glib::Object::builder()
                            .property("root-event-id", &info.root_event_id)
                            .property("root-preview", &info.root_preview)
                            .property("latest-preview", &info.latest_preview)
                            .property("updated", &info.updated)
                            .property("reply-count", info.reply_count)
                            .build()
                    })
                    .collect();
                roster.set_room_threads(&room_id, &threads);
            },
        );
    }

    pub(crate) fn touch_room(&self, room: &RoomObject) {
        if let Some(roster) = self.imp().roster.get() {
            roster.touch(room);
        }
    }

    /// Retries avatars that failed to load. The Help page calls it.
    pub(crate) fn reload_avatars(&self) {
        if let Some(roster) = self.imp().roster.get() {
            roster.reload_avatars();
        }
    }

    pub(crate) fn follow_invite_avatar_setting(&self) {
        let Some(roster) = self.imp().roster.get() else {
            return;
        };
        let invites = roster.invites.clone();
        for index in 0..invites.n_items() {
            if let Some(room) = invites.item(index).and_downcast::<RoomObject>() {
                room.follow_invite_avatar_setting();
            }
        }
    }

    pub(crate) fn clear(&self) {
        self.stop_diffs();
        self.stop_recovery_watch();
        self.imp().space.forget_pending();
        if let Some(roster) = self.imp().roster.get() {
            roster.clear();
        }
        // The invite list emptied and counted down to 0, which isn't an arrival.
        self.imp().counts.invite_baseline.set(None);
    }

    pub(crate) fn connect_room_activated(&self, callback: impl Fn(RoomObject) + 'static) {
        self.imp()
            .on_room_activated
            .replace(Some(Box::new(callback)));
    }

    /// Widget for the onboarding pointer of `step`. `None` if this view doesn't own it, or if
    /// the widget isn't on screen with a width above zero.
    pub(crate) fn onboarding_target(
        &self,
        step: crate::onboarding::eligibility::CoachStep,
    ) -> Option<gtk::Widget> {
        use crate::onboarding::eligibility::CoachStep;
        let widget: gtk::Widget = match step {
            CoachStep::BuddyList => self.imp().list_scroller.get().upcast(),
            CoachStep::IconStrip => self.imp().icon_strip.get().upcast(),
            CoachStep::SortOrder => self.imp().sort_button.get().upcast(),
            CoachStep::Presence => self.imp().presence_button.get().upcast(),
            CoachStep::IdentityHeader => self.imp().identity_card.get().upcast(),
            CoachStep::RecoveryKey => self.imp().recovery_note.get().upcast(),
            CoachStep::SearchField => self.imp().search_entry.get().upcast(),
            CoachStep::NewConversation => self.imp().compose_button.get().upcast(),
            _ => return None,
        };
        (widget.is_mapped() && widget.width() > 0).then_some(widget)
    }

    pub(crate) fn focus_search(&self) {
        self.imp().search_entry.grab_focus();
    }

    /// `(space_id, space_name)` of the room's primary parent space.
    pub(crate) fn parent_of(&self, room_id: &str) -> Option<(String, String)> {
        self.imp().roster.get().and_then(|r| r.parent_of(room_id))
    }

    pub(crate) fn open_room_ids_set(&self) -> std::collections::HashSet<String> {
        self.imp()
            .roster
            .get()
            .map(Roster::open_room_ids)
            .unwrap_or_default()
    }

    pub(crate) fn room_objects(
        &self,
        ids: &std::collections::HashSet<String>,
    ) -> std::collections::HashMap<String, RoomObject> {
        self.imp()
            .roster
            .get()
            .map(|roster| roster.objects_among(ids))
            .unwrap_or_default()
    }

    /// Sets `.room-open` on open rooms, `.room-open-apart` on those in their own window and
    /// `.room-current` on the current room.
    pub(crate) fn set_open_state(
        &self,
        open: &std::collections::HashSet<String>,
        apart: &std::collections::HashSet<String>,
        current: Option<&str>,
    ) {
        if let Some(roster) = self.imp().roster.get() {
            if roster.set_open_state(open, apart, current) {
                if crate::settings::layout_toggles().home_surface {
                    self.refresh_home();
                }
                // The tree keeps a branch with an open room expanded.
                self.rebuild_tree();
            }
        }
    }

    pub(crate) fn mark_mentions(&self, unseen: bool) {
        let button = &self.imp().mentions_button;
        button.set_class("has-mentions", unseen);
    }

    /// Reads the Home model, which no space or search narrows. The order matches Home.
    pub(crate) fn catch_up(&self) {
        let Some(roster) = self.imp().roster.get() else {
            return;
        };
        let model = roster.home_unread.clone();
        let rooms: Vec<RoomObject> =
            crate::support::list_model::items::<RoomObject>(&model).collect();
        let feed: Vec<crate::home::digest::FeedRoom> =
            rooms.iter().map(crate::home::feed::feed_room).collect();
        let Some(target) = crate::home::digest::catch_up_target(&feed) else {
            return;
        };
        let Some(room) = rooms.iter().find(|room| room.room_id() == target) else {
            return;
        };
        if let Some(callback) = self.imp().on_room_activated.borrow().as_ref() {
            callback(room.clone());
        }
    }

    fn row_activated(&self, list: &gtk::ListView, position: u32) {
        let Some(list_row) = list
            .model()
            .and_then(|model| model.item(position))
            .and_downcast::<gtk::TreeListRow>()
        else {
            return;
        };
        if list_row.item().is_some_and(|item| grouped::toggle(&item)) {
            return;
        }
        if tree::toggle_space(&list_row) {
            return;
        }
        // A room row opens its room. A thread child row opens its parent room.
        let room = list_row.item().and_downcast::<RoomObject>().or_else(|| {
            list_row
                .parent()
                .and_then(|p| p.item().and_downcast::<RoomObject>())
        });
        if let Some(room) = room {
            self.refresh_room_threads(&room);
            if let Some(callback) = self.imp().on_room_activated.borrow().as_ref() {
                callback(room);
            }
        }
    }
}

fn bind_section(
    list: &gtk::ListView,
    model: &gtk::FilterListModel,
    factory: &gtk::SignalListItemFactory,
    stores: &std::rc::Rc<
        std::cell::RefCell<std::collections::HashMap<String, gtk::gio::ListStore>>,
    >,
) {
    // A tree lets a room row expand to its threads. A thread row is a leaf.
    let stores = stores.clone();
    let tree = gtk::TreeListModel::new(model.clone(), false, false, move |item| {
        item.downcast_ref::<RoomObject>().map(|room| {
            stores
                .borrow_mut()
                .entry(room.room_id())
                .or_insert_with(gtk::gio::ListStore::new::<ThreadObject>)
                .clone()
                .upcast::<gtk::gio::ListModel>()
        })
    });
    list.set_model(Some(&gtk::NoSelection::new(Some(tree))));
    list.set_factory(Some(factory));
    list.set_single_click_activate(true);
}

// Menu or Shift+F10 on the focused row opens the room menu, and Alt+Return opens its settings.
// Add this once per list, as a layout change rebinds the list.
fn add_menu_keys(list: &gtk::ListView) {
    crate::support::keys::on_menu_key(list, |list| {
        let Some(row) = list.focus_child().as_ref().and_then(descendant_room_row) else {
            return false;
        };
        row.show_context_menu();
        true
    });
    crate::support::keys::on_settings_key(list, |list| {
        if let Some(row) = list.focus_child().as_ref().and_then(descendant_room_row) {
            row.open_settings();
        }
    });
}

// A late resolve of space A must not replace the filter of space B.
fn resolve_applies(current: Option<&str>, resolved: &str) -> bool {
    current == Some(resolved)
}

// Quiet period after a user scroll, in µs, as a kinetic scroll continues past its last event.
const SCROLL_QUIET_US: i64 = 1_500_000;

// Away from the top, the list's anchor keeps the visible rows in place.
fn is_settled_at_top(value: f64, since_scroll_us: i64) -> bool {
    value < 1.0 && since_scroll_us >= SCROLL_QUIET_US
}

// Depth-first. The list item wraps the row.
fn descendant_room_row(widget: &gtk::Widget) -> Option<row::RoomRow> {
    if let Some(row) = widget.downcast_ref::<row::RoomRow>() {
        return Some(row.clone());
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        if let Some(found) = descendant_room_row(&current) {
            return Some(found);
        }
        child = current.next_sibling();
    }
    None
}

// Shown in any layout, but only when `chat-navigation=roster` hides the tab strip.
fn open_section_visible(chat_navigation: crate::settings::ChatNavigation, open_count: u32) -> bool {
    chat_navigation == crate::settings::ChatNavigation::Roster && open_count > 0
}

// `populate_spaces` activates "All" only with no space to reopen and not on Home. It
// moves the content stack off Home.
fn should_default_to_all(reopen_present: bool, on_home: bool) -> bool {
    !reopen_present && !on_home
}

fn row_factory() -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();

    factory.connect_setup(|_, item| {
        list_item(item).set_child(Some(&RoomTreeRow::default()));
    });
    factory.connect_bind(|_, item| {
        let item = list_item(item);
        if let (Some(tree_row), Some(list_row)) = (
            item.child().and_downcast::<RoomTreeRow>(),
            item.item().and_downcast::<gtk::TreeListRow>(),
        ) {
            tree_row.bind(item, &list_row);
        }
    });
    factory.connect_unbind(|_, item| {
        if let Some(tree_row) = list_item(item).child().and_downcast::<RoomTreeRow>() {
            tree_row.unbind();
        }
    });

    factory
}

mod collapse;
mod connection;
mod feed;
mod grouped;
mod header_layout;
mod home;
mod identity;
mod mentions;
pub(crate) use mentions::RoomOf;
mod bulk_read;
mod onboarding;
mod open_threads;
mod rail_keys;
mod recovery_offer;
mod requests_count;
mod session_reset;
mod space_home;
mod space_menu;
pub(crate) mod space_view;
mod spaces;
pub(crate) use bulk_read::mark_all_read;

pub(crate) mod liveliness;

pub(crate) mod hover;
mod hover_message;
#[cfg(test)]
mod open_tests;
pub(crate) mod row;
#[cfg(test)]
mod row_geometry_tests;
mod row_menu;
#[cfg(test)]
mod row_tests;
mod tree;

use row::RoomRow;
use tree_row::RoomTreeRow;

mod tree_row;

pub(crate) mod invite;

use crate::support::widgets::list_item;
use crate::support::widgets::SetClass;
use invite::InviteRow;

#[cfg(test)]
mod tests {
    use adw::subclass::prelude::*;

    use super::RosterView;

    #[test]
    fn saved_name_sort_applies_at_start() {
        if !crate::test_support::use_build_schema() {
            return;
        }
        skip_without_gtk!();
        crate::settings::set_roster_sort(crate::models::SortMode::Name);
        let view = RosterView::default();
        assert_eq!(view.imp().sort_button.label().as_deref(), Some("Name"));
        let picked = gtk::prelude::WidgetExt::activate_action(
            &view,
            "roster.sort",
            Some(&gtk::prelude::ToVariant::to_variant("activity")),
        );
        assert!(picked.is_ok(), "the sort action");
        assert_eq!(view.imp().sort_button.label().as_deref(), Some("Activity"));
        crate::settings::set_roster_sort(crate::models::SortMode::Activity);
    }

    #[test]
    fn active_sort_item_ignored() {
        use gtk::prelude::*;

        if !crate::test_support::use_build_schema() {
            return;
        }
        skip_without_gtk!();
        crate::settings::set_roster_sort(crate::models::SortMode::Activity);
        let view = RosterView::default();
        // A write behind the action's back shows whether the active item applied again.
        crate::settings::ROSTER_SORT.set("name");
        view.activate_action("roster.sort", Some(&"activity".to_variant()))
            .expect("the sort action");
        assert_eq!(crate::settings::ROSTER_SORT.get(), "name");
        view.activate_action("roster.sort", Some(&"name".to_variant()))
            .expect("the sort action");
        assert_eq!(view.imp().sort_button.label().as_deref(), Some("Name"));
        crate::settings::set_roster_sort(crate::models::SortMode::Activity);
    }

    #[test]
    fn scroll_pins_only_at_top() {
        let quiet = super::SCROLL_QUIET_US;
        assert!(super::is_settled_at_top(0.0, quiet));
        assert!(super::is_settled_at_top(0.4, quiet), "under a pixel");
        assert!(!super::is_settled_at_top(1.0, quiet));
        assert!(
            !super::is_settled_at_top(480.0, quiet),
            "scrolled, anchor keeps place"
        );
    }

    // A scroll started at the top reads 0 in its first frames, so an update must not snap it back.
    #[test]
    fn recent_scroll_releases_top_hold() {
        assert!(!super::is_settled_at_top(0.0, 0));
        assert!(!super::is_settled_at_top(0.0, super::SCROLL_QUIET_US - 1));
        // The first update of a session has no scroll yet and a large clock.
        assert!(super::is_settled_at_top(0.0, glib::monotonic_time()));
    }

    #[test]
    fn open_section_only_in_switcher() {
        assert!(super::open_section_visible(
            crate::settings::ChatNavigation::Roster,
            1
        ));
        assert!(!super::open_section_visible(
            crate::settings::ChatNavigation::Roster,
            0
        ));
        // Every other value shows the tabs. The section must not repeat them.
        assert!(!super::open_section_visible(
            crate::settings::ChatNavigation::Tabs,
            3
        ));
    }

    #[test]
    fn default_all_unless_home_or_reopen() {
        assert!(super::should_default_to_all(false, false)); // no reopen, not home -> default to All
        assert!(!super::should_default_to_all(false, true)); // on Home -> leave it
        assert!(!super::should_default_to_all(true, false)); // reopening a space -> not All
    }

    #[test]
    fn badge_enters_zero_to_unread() {
        assert!(super::row::badge_enters(0, 1));
        assert!(super::row::badge_enters(0, 7));
        assert!(!super::row::badge_enters(1, 2));
        assert!(!super::row::badge_enters(3, 0));
        assert!(!super::row::badge_enters(0, 0));
    }

    #[test]
    fn recency_tint_follows_age() {
        use gtk::prelude::*;

        skip_without_gtk!();
        let room: crate::models::RoomObject = glib::Object::new();
        room.set_last_ts(u64::try_from(glib::real_time() / 1000).unwrap_or(0));
        let row = super::row::RoomRow::default();
        row.bind(&room);
        assert!(row.has_css_class("recency-tint"));
        assert!(row.has_css_class("activity-step-0"));
        room.set_last_ts(1);
        row.unbind();
        row.bind(&room);
        assert!(!row.has_css_class("activity-step-0"));
    }

    #[test]
    fn thread_reply_marks_preview() {
        use gtk::prelude::*;

        skip_without_gtk!();
        let room: crate::models::RoomObject = glib::Object::new();
        room.set_last_ts(u64::try_from(glib::real_time() / 1000).unwrap_or(0));
        room.set_last_message("dustin: in the thread".to_owned());
        room.set_last_in_thread(true);
        // Unread keeps the row in full mode.
        room.set_has_unread(true);
        let row = super::row::RoomRow::default();
        row.bind(&room);
        let imp = row.imp();
        assert!(imp.preview_label.is_visible());
        assert!(imp.preview_line.is_visible());
        assert!(imp.thread_mark.is_visible());

        room.set_last_in_thread(false);
        assert!(!imp.thread_mark.is_visible());

        room.set_last_in_thread(true);
        // Line 2 also holds the badge, but with nothing unread it holds only the preview.
        room.set_has_unread(false);
        imp.preview_label.set_visible(false);
        assert!(!imp.preview_line.is_visible(), "no mark without preview");
    }

    #[test]
    fn resting_rows_wake_on_unread() {
        use gtk::prelude::*;

        skip_without_gtk!();
        let room: crate::models::RoomObject = glib::Object::new();
        room.set_last_ts(1); // ancient activity, long past the living window
        let row = super::row::RoomRow::default();
        row.bind(&room);

        assert!(row.has_css_class("resting"));
        assert_eq!(row.imp().avatar.size(), 24);
        assert!(!row.imp().preview_label.is_visible());

        room.set_last_message("dustin: hello".to_owned());
        room.set_has_unread(true);
        assert!(!row.has_css_class("resting"));
        assert!(row.has_css_class("waking"));
        assert_eq!(row.imp().avatar.size(), 24);
    }

    #[test]
    fn names_stage_hides_message_preview() {
        use gtk::prelude::*;

        skip_without_gtk!();
        super::liveliness::set_row_stage(super::liveliness::RowStage::Names);
        let room: crate::models::RoomObject = glib::Object::new();
        let row = super::row::RoomRow::default();
        row.bind(&room);
        room.set_last_message("dustin: hello".to_owned());
        let shown = row.imp().preview_label.is_visible() || row.imp().preview_line.is_visible();
        super::liveliness::set_row_stage(super::liveliness::RowStage::Rows);
        assert!(!shown);
    }

    #[test]
    fn resolved_name_leaves_preview_hidden() {
        use gtk::prelude::*;

        skip_without_gtk!();
        let room: crate::models::RoomObject = glib::Object::new();
        room.set_last_ts(1);
        let row = super::row::RoomRow::default();
        row.bind(&room);
        assert!(row.has_css_class("resting"));
        room.set_last_message("Mira: hello".to_owned());
        assert!(!row.imp().preview_label.is_visible());
    }

    // A row is recycled across stages. The count binding must read the stage.
    #[test]
    fn icons_stage_shows_avatar_count() {
        use gtk::prelude::*;

        skip_without_gtk!();
        let room: crate::models::RoomObject = glib::Object::new();
        room.set_display_name("Matrix United".to_owned());
        room.set_last_message("dustin: hello".to_owned());
        room.set_has_unread(true);
        room.set_unread_count(3);

        super::liveliness::set_row_stage(super::liveliness::RowStage::Icons);
        let row = super::row::RoomRow::default();
        row.bind(&room);
        let imp = row.imp();
        assert!(imp.avatar_frame.is_visible(), "avatar is the row");
        assert!(!imp.name_label.is_visible());
        assert!(!imp.preview_label.is_visible());
        assert!(!imp.time_label.is_visible());
        assert!(!imp.space_chip.is_visible());
        assert!(imp.avatar_badge.is_visible());
        assert_eq!(imp.avatar_badge.label(), "3");
        assert!(!imp.badge_label.is_visible());

        room.set_has_unread(false);
        assert!(!imp.avatar_badge.is_visible());
        room.set_has_unread(true);
        assert!(imp.avatar_badge.is_visible());
        assert!(!imp.badge_label.is_visible());

        super::liveliness::set_row_stage(super::liveliness::RowStage::Rows);
        let row = super::row::RoomRow::default();
        row.bind(&room);
        let imp = row.imp();
        assert!(imp.name_label.is_visible());
        assert!(imp.badge_label.is_visible());
        assert!(!imp.avatar_badge.is_visible());
        super::liveliness::set_row_stage(super::liveliness::RowStage::Rows);
    }

    #[test]
    fn recycled_row_follows_new_room() {
        skip_without_gtk!();
        let first: crate::models::RoomObject = glib::Object::new();
        first.set_display_name("Reading".to_owned());
        let second: crate::models::RoomObject = glib::Object::new();
        second.set_display_name("Cooking".to_owned());
        second.set_unread_count(2);
        second.set_has_unread(true);
        let row = super::row::RoomRow::default();
        row.bind(&first);
        assert_eq!(row.imp().name_label.label(), "Reading");

        row.unbind();
        row.bind(&second);
        let imp = row.imp();
        assert_eq!(imp.name_label.label(), "Cooking");
        assert_eq!(imp.badge_label.label(), "2");
        first.set_display_name("Renamed".to_owned());
        assert_eq!(imp.name_label.label(), "Cooking");
        second.set_display_name("Baking".to_owned());
        assert_eq!(imp.name_label.label(), "Baking");
    }

    #[test]
    fn muted_room_no_mention_badge() {
        use gtk::prelude::*;

        skip_without_gtk!();
        let room: crate::models::RoomObject = glib::Object::new();
        let row = super::row::RoomRow::default();
        row.bind(&room);
        let classes = || row.imp().badge_label.css_classes();

        room.set_has_mention(true);
        assert!(classes().iter().any(|c| c == "mention"));

        room.set_is_muted(true);
        assert!(!classes().iter().any(|c| c == "mention"));

        room.set_is_muted(false);
        assert!(classes().iter().any(|c| c == "mention"));
    }

    #[test]
    fn roster_view_builds_model() {
        skip_without_gtk!();
        let view = RosterView::default();
        assert!(view.imp().roster.get().is_some());
    }

    #[test]
    fn selecting_space_shows_details_button() {
        use super::ViewMode;
        use gtk::prelude::*;

        skip_without_gtk!();
        let view = RosterView::default();
        let space: crate::models::RoomObject = glib::Object::new();
        space.set_room_id("!space:example.org");
        let room: crate::models::RoomObject = glib::Object::new();
        room.set_room_id("!room:example.org");
        view.imp()
            .roster
            .get()
            .expect("roster")
            .insert_synthetic(&room);
        // With a resolved child set the filter reads the cache.
        view.imp().space.children.borrow_mut().insert(
            space.room_id(),
            std::collections::HashSet::from([room.room_id()]),
        );

        space.set_display_name("Calgary");
        view.select_space(&space);
        assert_eq!(
            view.imp().space.selected.borrow().as_deref(),
            Some("!space:example.org")
        );
        assert!(view.imp().space_details_button.is_visible());
        assert_eq!(view.imp().space_heading_name.label(), "Calgary");
        assert_eq!(
            view.imp().content_stack.visible_child_name().as_deref(),
            Some("rooms")
        );

        view.show_filter_view(ViewMode::All);
        assert!(view.imp().space.selected.borrow().is_none());
        assert!(!view.imp().space_details_button.is_visible());
    }

    #[test]
    fn unjoined_space_opens_its_page() {
        skip_without_gtk!();
        let view = RosterView::default();
        let space: crate::models::RoomObject = glib::Object::new();
        space.set_room_id("!space:example.org");
        view.imp().space.children.borrow_mut().insert(
            space.room_id(),
            std::collections::HashSet::from(["!unjoined:example.org".to_owned()]),
        );

        view.select_space(&space);

        assert_eq!(
            view.imp().space.opened_home.borrow().as_deref(),
            Some("!space:example.org")
        );
        assert_eq!(
            view.imp().content_stack.visible_child_name().as_deref(),
            Some("rooms")
        );
        crate::shell::space_window::close_all();
    }

    #[test]
    fn unheld_space_waits_for_tile() {
        skip_without_gtk!();
        let view = RosterView::default();

        view.open_space_by_id("!new:example.org");
        assert_eq!(
            view.imp().space.pending.borrow().as_deref(),
            Some("!new:example.org")
        );
        view.open_space_by_id("!newer:example.org");
        assert_eq!(
            view.imp().space.pending.borrow().as_deref(),
            Some("!newer:example.org")
        );
        view.clear();
        assert!(view.imp().space.pending.borrow().is_none());
    }

    #[test]
    fn count_change_reuses_tree() {
        skip_without_gtk!();
        let view = RosterView::default();
        let imp = view.imp();
        let roster = imp.roster.get().expect("roster").clone();
        let room: crate::models::RoomObject = glib::Object::new();
        room.set_room_id("!room:example.org");
        room.set_display_name("Room");
        roster.insert_synthetic(&room);
        imp.apply_roster_layout(crate::settings::RosterLayout::Tree, &roster);
        let installed = imp.unified_list.model();

        room.set_unread_count(4);
        view.rebuild_tree_for(crate::settings::RosterLayout::Tree);

        assert_eq!(imp.unified_list.model(), installed);
        let total: u32 = imp
            .tree
            .nodes
            .borrow()
            .iter()
            .map(super::tree::SpaceNodeObject::unread_count)
            .sum();
        assert_eq!(total, 4);
    }

    #[test]
    fn renamed_space_rebuilds_icon_strip() {
        skip_without_gtk!();
        let view = RosterView::default();
        let imp = view.imp();
        let roster = imp.roster.get().expect("roster").clone();
        let space: crate::models::RoomObject = glib::Object::new();
        space.set_room_id("!space:example.org");
        space.set_is_space(true);
        space.set_display_name("Old");
        roster.insert_synthetic(&space);
        let hierarchy = [("!space:example.org".to_owned(), 0)];
        view.populate_spaces(&hierarchy);
        assert_eq!(
            *imp.space.icon_strip_shown.borrow(),
            view.icon_strip_key(&hierarchy)
        );

        space.set_display_name("New");

        assert_ne!(
            *imp.space.icon_strip_shown.borrow(),
            view.icon_strip_key(&hierarchy)
        );
    }

    // The tree layout needs a new model to rebind rows. Its factory is fixed.
    #[test]
    fn metric_refresh_rebinds_tree_rows() {
        skip_without_gtk!();
        let view = RosterView::default();
        let imp = view.imp();
        let roster = imp.roster.get().expect("roster").clone();
        let room: crate::models::RoomObject = glib::Object::new();
        room.set_room_id("!room:example.org");
        roster.insert_synthetic(&room);
        imp.apply_roster_layout(crate::settings::RosterLayout::Tree, &roster);
        imp.applied_layout.set(crate::settings::RosterLayout::Tree);
        let installed = imp.unified_list.model();

        imp.refresh_row_metrics();

        assert_ne!(imp.unified_list.model(), installed);
    }

    // A sort move builds a new `RoomObject` for the same room, so the tree must take the new one.
    #[test]
    fn rebuilt_room_replaces_tree_entry() {
        use gtk::prelude::*;

        skip_without_gtk!();
        let view = RosterView::default();
        let imp = view.imp();
        let roster = imp.roster.get().expect("roster").clone();
        let room = || {
            let room: crate::models::RoomObject = glib::Object::new();
            room.set_room_id("!room:example.org");
            room.set_display_name("Room");
            room
        };
        roster.insert_synthetic(&room());
        imp.apply_roster_layout(crate::settings::RosterLayout::Tree, &roster);
        let installed = imp.unified_list.model();

        let rebuilt = room();
        roster.clear();
        roster.insert_synthetic(&rebuilt);
        view.rebuild_tree_for(crate::settings::RosterLayout::Tree);

        assert_eq!(imp.unified_list.model(), installed);
        let tree = imp.tree.installed.borrow().clone().expect("a tree");
        let held: Vec<crate::models::RoomObject> = (0..tree.model().n_items())
            .filter_map(|position| tree.child_row(position)?.children())
            .flat_map(|rooms| {
                (0..rooms.n_items())
                    .filter_map(move |i| rooms.item(i).and_downcast::<crate::models::RoomObject>())
            })
            .collect();
        assert_eq!(held, vec![rebuilt]);
    }

    #[test]
    fn leaving_tree_restores_activity_list() {
        use gtk::prelude::*;

        skip_without_gtk!();
        let view = RosterView::default();
        let imp = view.imp();
        let roster = imp.roster.get().expect("roster").clone();

        // The model behind the shared list, unwrapped past selection + tree.
        let inner = || {
            imp.unified_list
                .model()
                .and_downcast::<gtk::NoSelection>()
                .and_then(|sel| sel.model())
                .and_downcast::<gtk::TreeListModel>()
                .map(|tree| tree.model())
        };

        imp.apply_roster_layout(crate::settings::RosterLayout::Tree, &roster);
        // The tree's root level is its own space-node store, not a room filter.
        assert!(inner().and_downcast::<gtk::FilterListModel>().is_none());

        imp.apply_roster_layout(crate::settings::RosterLayout::Unified, &roster);
        let flat = inner()
            .and_downcast::<gtk::FilterListModel>()
            .expect("flat activity model restored");
        assert_eq!(flat, roster.unified.clone());
    }

    #[test]
    fn stale_space_resolve_is_ignored() {
        assert!(super::resolve_applies(
            Some("!a:example.org"),
            "!a:example.org"
        ));
        // Space B is selected now. Ignore the resolve of A.
        assert!(!super::resolve_applies(
            Some("!b:example.org"),
            "!a:example.org"
        ));
        // Back to All before A resolved. Ignore the resolve.
        assert!(!super::resolve_applies(None, "!a:example.org"));
    }
}
