//! Settings window of one room, with one module per page and one window per room (`pages.rs`).

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gio;

use crate::matrix::NotifMode;
use crate::models::RoomObject;

mod imp {
    use std::cell::{Cell, OnceCell, RefCell};

    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/ceearrbee/Breve/room_settings.ui")]
    pub struct RoomSettingsWindow {
        #[template_child]
        pub name_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub topic_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub room_id_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub earlier_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub earlier_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub members_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub bridges_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub encryption_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub retention_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub notif_default: TemplateChild<gtk::CheckButton>,
        #[template_child]
        pub notif_all: TemplateChild<gtk::CheckButton>,
        #[template_child]
        pub notif_mentions: TemplateChild<gtk::CheckButton>,
        #[template_child]
        pub notif_mute: TemplateChild<gtk::CheckButton>,
        #[template_child]
        pub text_zoom_row: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub event_choices_group: TemplateChild<adw::PreferencesGroup>,
        pub(super) event_rows: RefCell<Vec<(u8, adw::ComboRow)>>,
        pub(super) event_open_row: RefCell<Option<adw::SwitchRow>>,
        // Handler on the process-wide `gio::Settings`. `dispose` disconnects it.
        pub(super) event_watch: RefCell<Option<glib::SignalHandlerId>>,
        // Waits for the focus to leave the Access page after a skipped reload.
        pub(super) access_reload: RefCell<Option<glib::SignalHandlerId>>,
        #[template_child]
        pub link_previews_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub appearance_page: TemplateChild<adw::PreferencesPage>,
        #[template_child]
        pub access_page: TemplateChild<adw::PreferencesPage>,
        #[template_child]
        pub room_events_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub caps_group: TemplateChild<adw::PreferencesGroup>,
        // What `set_capabilities` added, removed on its next run.
        pub(super) caps_rows: RefCell<Vec<gtk::Widget>>,
        // Only users who can ban see the moderation groups.
        pub(super) moderation_shown: Cell<bool>,
        #[template_child]
        pub settings_search: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub search_results: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub search_empty: TemplateChild<gtk::Label>,
        #[template_child]
        pub permissions_page: TemplateChild<adw::PreferencesPage>,
        #[template_child]
        pub banned_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub avatar: TemplateChild<adw::Avatar>,
        #[template_child]
        pub change_avatar_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub remove_avatar_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub my_nick_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub my_avatar_change_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub my_avatar_clear_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub export_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub report_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub leave_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub forget_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub room_page: TemplateChild<adw::PreferencesPage>,
        #[template_child]
        pub profile_head_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub name_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub about_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub spaces_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub place_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub receipts_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub favourite_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub low_priority_row: TemplateChild<adw::SwitchRow>,
        // Rows of `spaces_group`. Each load removes them.
        pub(crate) space_rows: RefCell<Vec<gtk::Widget>>,
        // True while the code fills the place switches, so handlers write nothing.
        pub(crate) filling_place: Cell<bool>,
        #[template_child]
        pub name_text: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub topic_text: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub main_alias_text: TemplateChild<adw::ActionRow>,
        pub(super) room_head: OnceCell<super::head::Head>,
        pub(super) profile_head: OnceCell<super::head::Head>,
        pub(super) access_head: OnceCell<super::head::Head>,
        pub(super) permissions_head: OnceCell<super::head::Head>,
        pub(super) gates: Cell<super::room_page::Gates>,
        pub(super) room_loaded: Cell<bool>,
        pub(super) retry_room: RefCell<Option<matrix_sdk::Room>>,
        pub(super) room_events: RefCell<Vec<(String, String)>>,
        pub(super) room_events_source: RefCell<Option<super::reading::RoomEventsSource>>,
        pub(super) room_events_list: RefCell<Option<gtk::ListBox>>,
        #[template_child]
        pub toasts: TemplateChild<adw::ToastOverlay>,
        pub appearance_groups: RefCell<Vec<adw::PreferencesGroup>>,
        pub(super) access_built: RefCell<super::access_built::Built>,
        // Title of the row to focus once the page is enabled again after a write.
        pub(super) access_focus: RefCell<Option<String>>,
        // The newest load of Access, so an older answer builds nothing.
        pub(crate) access_load: crate::support::generation::Generation,
        // Counts Access writes in flight, and the page stays disabled until each one ends.
        pub(crate) access_writes: std::cell::Cell<u32>,
        pub moderation_groups: RefCell<Vec<adw::PreferencesGroup>>,
        // Shown only with a bot account.
        pub(super) bot_health: RefCell<std::rc::Weak<super::bot_health::Health>>,
        pub permission_groups: RefCell<Vec<adw::PreferencesGroup>>,
        pub(crate) permissions: RefCell<Option<crate::matrix::power::view::Permissions>>,
        pub earlier_connected: Cell<bool>,
        pub cue_row: RefCell<Option<adw::ComboRow>>,
        #[template_child]
        pub room_keywords_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub room_keyword_entry: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub room_keyword_add: TemplateChild<gtk::Button>,
        pub(crate) keyword_rows: RefCell<Vec<adw::ActionRow>>,
        // Newest keyword read or write. An older answer is ignored.
        pub(crate) keywords_load: crate::support::generation::Generation,
        #[template_child]
        pub sound_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub split: TemplateChild<adw::NavigationSplitView>,
        #[template_child]
        pub sidebar_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub walk_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub content_page: TemplateChild<adw::NavigationPage>,
        #[template_child]
        pub stack: TemplateChild<adw::ViewStack>,
        pub(crate) room: RefCell<Option<RoomObject>>,
        pub(crate) banned_load: crate::support::generation::Generation,
        // A change that lands makes any store read that started before it stale.
        pub(crate) permissions_load: crate::support::generation::Generation,
        // Newest read of the room's spaces. An older answer is ignored.
        pub(crate) spaces_load: crate::support::generation::Generation,
        // True while the rows are filled, as filling must write nothing.
        pub(crate) populating: Cell<bool>,
        pub(crate) can_edit_avatar: Cell<bool>,
        pub(crate) has_avatar: Cell<bool>,
    }

    impl std::fmt::Debug for RoomSettingsWindow {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("RoomSettingsWindow").finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RoomSettingsWindow {
        const NAME: &'static str = "RoomSettingsWindow";
        type Type = super::RoomSettingsWindow;
        type ParentType = adw::Window;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl RoomSettingsWindow {
        pub(super) fn notif_buttons(&self) -> [gtk::CheckButton; 4] {
            [
                self.notif_default.get(),
                self.notif_all.get(),
                self.notif_mentions.get(),
                self.notif_mute.get(),
            ]
        }
    }

    impl ObjectImpl for RoomSettingsWindow {
        fn constructed(&self) {
            self.parent_constructed();
            crate::support::widgets::close_on_ctrl_w(&*self.obj());
            crate::support::widgets::close_on_escape(&*self.obj());
            crate::appearance::follow_scale(&*self.avatar, 96, adw::Avatar::set_size);
            let obj = self.obj();
            obj.connect_sidebar();
            obj.refresh_sidebar();
            obj.connect_search();
            crate::support::widgets::add_copy_suffix(&self.room_id_row);
            for (cell, page) in [
                (&self.room_head, &self.room_page),
                (&self.access_head, &self.access_page),
                (&self.permissions_head, &self.permissions_page),
            ] {
                let _ = cell.set(super::head::Head::new(page));
            }
            obj.connect_room_page();
            let _ = self
                .profile_head
                .set(super::head::Head::in_group(&self.profile_head_group));
            obj.connect_profile_page();
            for (index, button) in (0u32..).zip(self.notif_buttons()) {
                button.connect_toggled(weak!(obj, move |button| {
                    if button.is_active() {
                        obj.apply_notif(index);
                    }
                }));
            }
            self.text_zoom_row
                .connect_value_notify(weak!(obj, move |row| obj.apply_text_zoom(row.value())));
            obj.build_event_rows();
            obj.connect_link_previews();
            obj.build_cue_row();
            obj.connect_room_keywords();
            self.change_avatar_button
                .connect_clicked(weak!(obj, move |_| obj.pick_avatar()));
            self.remove_avatar_button
                .connect_clicked(weak!(obj, move |_| obj.remove_avatar()));
        }

        fn dispose(&self) {
            if let Some(id) = self.event_watch.take() {
                crate::settings::disconnect(id);
            }
        }
    }

    impl WidgetImpl for RoomSettingsWindow {}
    impl WindowImpl for RoomSettingsWindow {}
    impl AdwWindowImpl for RoomSettingsWindow {}
}

glib::wrapper! {
    pub struct RoomSettingsWindow(ObjectSubclass<imp::RoomSettingsWindow>)
        @extends adw::Window, gtk::Window, gtk::Widget,
        @implements gio::ActionGroup, gio::ActionMap, gtk::Accessible, gtk::Buildable,
                    gtk::ConstraintTarget, gtk::Native, gtk::Root, gtk::ShortcutManager;
}

mod access;
mod access_built;
mod acl_edit;
mod alias_list;
mod appearance;
mod banned;
mod bot;
mod bot_health;
mod bot_room;
mod caps;
mod cue;
mod earlier;
mod event_choices;
mod head;
mod join_spaces;
mod keywords;
mod leave;
mod pages;
mod permissions;
mod previews;
mod profile;
mod reading;
mod room_avatars;
mod room_page;
mod servers;
mod spaces;

impl Default for RoomSettingsWindow {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl RoomSettingsWindow {
    fn connect_sidebar(&self) {
        let imp = self.imp();
        crate::dialogs::sidebar_window::connect_sidebar(
            &imp.sidebar_list,
            &imp.stack,
            &imp.content_page,
            &imp.split,
        );
    }

    fn connect_search(&self) {
        let imp = self.imp();
        let parts = crate::dialogs::sidebar_search::Parts {
            entry: imp.settings_search.get(),
            stack: imp.stack.get(),
            pages: imp.sidebar_list.get(),
            results: imp.search_results.get(),
            empty: imp.search_empty.get(),
        };
        let window = self.downgrade();
        crate::dialogs::sidebar_search::connect_search(&parts, move |page| {
            let Some(window) = window.upgrade() else {
                return;
            };
            if let Some(page) = page.child().downcast_ref::<adw::PreferencesPage>() {
                window.select_page(page);
            }
            window.imp().split.set_show_content(true);
        });
    }

    pub(crate) fn refresh_sidebar(&self) {
        let imp = self.imp();
        crate::dialogs::sidebar_window::refresh_sidebar(&imp.sidebar_list, &imp.stack, 0);
    }

    /// Reuses the window already open for this room.
    pub(crate) fn present(&self, parent: &impl IsA<gtk::Widget>, room: &RoomObject) {
        self.open(parent, room);
    }

    pub(crate) fn open(&self, parent: &impl IsA<gtk::Widget>, room: &RoomObject) -> Self {
        if let Some(open) = pages::open_window(&room.room_id(), self) {
            let events = self.imp().room_events.take();
            if let Some(source) = self.imp().room_events_source.take() {
                open.set_room_events_source(source);
            } else if open.imp().room_events.borrow().is_empty() && !events.is_empty() {
                open.set_room_events(events);
            }
            gtk::prelude::GtkWindowExt::present(&open);
            self.destroy();
            return open;
        }
        let imp = self.imp();
        crate::onboarding::walks::watch_sidebar(
            crate::onboarding::walks::WalkId::RoomSettings,
            &imp.sidebar_list,
            &imp.stack,
            &imp.split,
            &imp.walk_button,
        );
        imp.room.replace(Some(room.clone()));
        let kind = crate::shell::leave::LeaveKind::of(room);
        imp.leave_row.set_title(&kind.menu_label());
        imp.report_row.set_title(&kind.report_label());
        imp.forget_row.set_title(&kind.forget_label());
        let title = kind.settings_label().replace('_', "");
        self.set_title(Some(&title));
        if let Some(page) = imp.split.sidebar() {
            page.set_title(&title);
        }
        self.build_appearance_page(room);
        self.build_moderation_page(room);
        self.show_cue(&room.room_id());
        self.show_room_keywords();
        self.show_event_choices(&room.room_id());
        self.refresh_room_events();
        self.show_earlier_room();
        let parent_window = parent.root().and_downcast::<gtk::Window>();
        imp.avatar.set_text(Some(&room.display_name()));
        imp.avatar.set_custom_image(room.avatar().as_ref());
        // Gates stay closed until the power levels arrive.
        self.show_gates(room_page::Gates::default());
        if let Some(sdk_room) = room.room() {
            self.load_access();
            self.load_link_previews(&sdk_room);
            self.load_details(sdk_room.clone());
            self.load_capabilities(sdk_room.clone());
            imp.permissions_page.set_visible(true);
            self.load_permissions();
            self.watch_power_gates(sdk_room.clone());
            self.watch_power_levels(sdk_room);
        }
        self.refresh_sidebar();
        // The window is transient but not modal, so the room behind it stays readable.
        if let Some(parent_window) = &parent_window {
            self.set_transient_for(Some(parent_window));
        }
        // A window without an application can't resolve `app.*` actions. The hook also fits the
        // window on screen.
        crate::support::platform::join_application(self, parent_window.as_ref());
        self.set_modal(false);
        // Qualified so it doesn't resolve to the inherent `present` above.
        gtk::prelude::GtkWindowExt::present(self);
        self.clone()
    }

    fn apply_notif(&self, index: u32) {
        if self.imp().populating.get() {
            return;
        }
        let Some(room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        let mode = NotifMode::from_index(index);
        crate::shell::room_prefs::set_notif(self, room, mode, |window, held| {
            let imp = window.imp();
            let buttons = imp.notif_buttons();
            imp.populating.set(true);
            if let Some(button) = buttons.get(usize::try_from(held.index()).unwrap_or(0)) {
                button.set_active(true);
            }
            imp.populating.set(false);
        });
    }

    // `revert` restores only the row that was written. No row keeps a refused value, and text
    // typed in another row stays.
    fn with_room<F, Fut>(&self, op: F, revert: impl FnOnce(&Self, &matrix_sdk::Room) + 'static)
    where
        F: FnOnce(matrix_sdk::Room) -> Fut + 'static,
        Fut: std::future::Future<Output = Result<(), crate::matrix::RoomSettingsError>>
            + Send
            + 'static,
    {
        self.write_room(op, move |window, room, worked| {
            if !worked {
                let imp = window.imp();
                imp.populating.set(true);
                revert(window, room);
                imp.populating.set(false);
            }
        });
    }
}

pub(super) fn group_index(
    page: &adw::PreferencesPage,
    group: &adw::PreferencesGroup,
) -> Option<i32> {
    (0u32..)
        .map_while(|index| page.group(index).map(|found| (index, found)))
        .find(|(_, found)| found == group)
        .and_then(|(index, _)| i32::try_from(index).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_does_not_hold_parent() {
        skip_without_gtk!();
        let dialog = RoomSettingsWindow::default();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        let parent = gtk::Window::new();
        let weak = parent.downgrade();
        dialog.present(&parent, &room);
        parent.destroy();
        drop(parent);
        let gone = crate::test_support::pump_until(|| weak.upgrade().is_none());
        dialog.destroy();
        assert!(gone);
    }

    #[test]
    fn dialog_builds_its_template() {
        skip_without_gtk!();
        let dialog = RoomSettingsWindow::default();
        let imp = dialog.imp();
        assert_eq!(imp.name_row.title(), "Name");
        assert_eq!(imp.topic_row.title(), "Topic");
        assert!(imp.notif_default.is_active() || !imp.notif_all.is_active());
    }

    #[test]
    fn room_id_row_is_text() {
        skip_without_gtk!();
        let dialog = RoomSettingsWindow::default();
        assert!(!dialog.imp().room_id_row.uses_markup());
    }

    #[test]
    fn notification_choices_are_one_group() {
        skip_without_gtk!();
        let dialog = RoomSettingsWindow::default();
        let buttons = dialog.imp().notif_buttons();
        buttons[0].set_active(true);
        buttons[3].set_active(true);
        let active: Vec<bool> = buttons.iter().map(gtk::CheckButton::is_active).collect();
        assert_eq!(active, [false, false, false, true]);
    }

    #[test]
    fn present_bare_room_no_panic() {
        skip_without_gtk!();
        let dialog = RoomSettingsWindow::default();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        // A bare `RoomObject` has no SDK room and `present` loads nothing.
        let window = gtk::Window::new();
        dialog.present(&window, &room);
        assert!(dialog.imp().room.borrow().is_some());
    }
}

#[cfg(test)]
#[path = "pages_tests.rs"]
mod pages_tests;
