//! Account, Devices and Encryption pages of Settings.
//! Profile reads and writes run on the tokio runtime.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gdk, gio};
use matrix_sdk::Client;

mod blocked;
mod contacts;
mod deactivate;
mod link_device;
mod password;
mod phone;
mod room_profiles;
mod sessions;

mod imp {
    use std::cell::RefCell;

    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/ceearrbee/Breve/account_settings.ui")]
    pub struct AccountPages {
        #[template_child]
        pub avatar: TemplateChild<adw::Avatar>,
        #[template_child]
        pub change_avatar_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub display_name_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub user_id_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub time_zone_row: TemplateChild<adw::SwitchRow>,
        /// True while the switch is seeded from stored state. That write isn't a user choice.
        pub(crate) seeding_time_zone: std::cell::Cell<bool>,
        #[template_child]
        pub room_profiles_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub room_profiles_list: TemplateChild<gtk::ListBox>,
        pub(crate) room_profiles_load: crate::support::generation::Generation,
        #[template_child]
        pub devices_page: TemplateChild<adw::PreferencesPage>,
        #[template_child]
        pub sessions_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub sessions_list: TemplateChild<gtk::ListBox>,
        pub(crate) sessions_load: crate::support::generation::Generation,
        pub(crate) contacts_load: crate::support::generation::Generation,
        pub(crate) profile_load: crate::support::generation::Generation,
        /// Stamp of the profile read on screen. A read draws only if it's newer, but an older
        /// success still shows when the newest read fails.
        pub(crate) profile_shown: std::cell::Cell<u64>,
        pub(crate) device_busy: std::cell::RefCell<std::collections::HashSet<String>>,
        #[template_child]
        pub blocked_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub blocked_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub block_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub security_page: TemplateChild<crate::security::SecurityPage>,
        #[template_child]
        pub change_password_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub password_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub account_page_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub email_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub phone_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub phone_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub add_email_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub add_phone_button: TemplateChild<gtk::Button>,
        pub(crate) contacts_oauth: std::cell::Cell<bool>,
        #[template_child]
        pub account_page_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub deactivate_button: TemplateChild<gtk::Button>,
        pub(crate) client: RefCell<Option<Client>>,
        pub(crate) awaiting_browser: std::cell::Cell<bool>,
        pub(crate) loaded: std::cell::Cell<bool>,
        pub(crate) blocked_watch: RefCell<Option<glib::JoinHandle<()>>>,
        pub(crate) room_profiles_watch: RefCell<Option<glib::JoinHandle<()>>>,
    }

    impl std::fmt::Debug for AccountPages {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("AccountPages").finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for AccountPages {
        const NAME: &'static str = "AccountPages";
        type Type = super::AccountPages;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            crate::security::SecurityPage::ensure_type();
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for AccountPages {
        fn dispose(&self) {
            if let Some(watch) = self.blocked_watch.take() {
                watch.abort();
            }
            if let Some(watch) = self.room_profiles_watch.take() {
                watch.abort();
            }
        }

        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            crate::support::widgets::add_copy_suffix(&self.user_id_row);
            obj.connect_add_buttons();
            obj.connect_block_button();
            // Follow every profile write so two windows show one name. The signal lives on the
            // application, and the handler disconnects when this window closes.
            crate::application::listen(
                &*obj,
                crate::application::Signal::Profile,
                weak!(obj, move || obj.refresh_profile()),
            );
            self.display_name_row
                .connect_apply(weak!(obj, move |row| obj.apply_display_name(&row.text())));
            self.time_zone_row
                .connect_active_notify(weak!(obj, move |row| obj.apply_time_zone(row.is_active())));
            crate::appearance::follow_scale(&*self.avatar, 96, adw::Avatar::set_size);
            self.change_avatar_button
                .connect_clicked(weak!(obj, move |_| obj.pick_avatar()));
            self.deactivate_button
                .connect_clicked(weak!(obj, move |_| obj.confirm_deactivate()));
            self.account_page_button
                .connect_clicked(weak!(obj, move |_| obj
                    .open_account_page(crate::matrix::AccountPage::Profile)));
            self.change_password_button
                .connect_clicked(weak!(obj, move |_| obj.prompt_change_password()));
        }
    }

    impl WidgetImpl for AccountPages {}
    impl BinImpl for AccountPages {}
}

glib::wrapper! {
    pub struct AccountPages(ObjectSubclass<imp::AccountPages>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for AccountPages {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl AccountPages {
    pub(crate) fn set_client(&self, client: Client) {
        self.imp().client.replace(Some(client));
        self.imp().loaded.set(false);
    }

    /// Reads the account on the first show of an account page. Later calls do nothing.
    pub(crate) fn load(&self) {
        let Some(client) = self.client() else {
            return;
        };
        if self.imp().loaded.replace(true) {
            return;
        }
        self.imp().security_page.set_client(client.clone());
        self.follow_blocked(&client);
        self.follow_room_profiles(&client);
        self.refresh();
    }

    #[cfg(test)]
    pub(crate) fn loaded(&self) -> bool {
        self.imp().loaded.get()
    }

    pub(crate) fn devices_page(&self) -> adw::PreferencesPage {
        self.imp().devices_page.get()
    }

    pub(crate) fn encryption_page(&self) -> crate::security::SecurityPage {
        self.imp().security_page.get()
    }

    /// Reloads the devices when the window regains focus after a sign-out in the browser.
    pub(crate) fn window_active(&self, active: bool) {
        if active && self.imp().awaiting_browser.replace(false) {
            self.refresh_sessions();
        }
    }

    fn client(&self) -> Option<Client> {
        self.imp().client.borrow().clone()
    }

    fn refresh(&self) {
        self.refresh_sessions();
        self.refresh_account_page();
        self.refresh_blocked();
        self.refresh_time_zone();
        self.refresh_profile();
        self.refresh_contacts();
    }

    // Leaves a name the user is editing alone.
    fn refresh_profile(&self) {
        let Some(client) = self.client() else {
            return;
        };
        // Show the user ID from the session, so a failed profile read doesn't leave it blank.
        if let Some(user_id) = client.user_id() {
            self.imp().user_id_row.set_subtitle(user_id.as_str());
        }
        // A new account name or avatar changes which rooms have their own profile.
        self.refresh_room_profiles();
        let stamp = self.imp().profile_load.bump();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::account_profile(&client).await },
            move |window, profile| window.take_profile(stamp, profile),
        );
    }

    fn mark_profile_reads_stale(&self) {
        let imp = self.imp();
        imp.profile_shown.set(imp.profile_load.current());
    }

    fn take_profile(
        &self,
        stamp: u64,
        profile: Result<crate::matrix::AccountProfile, matrix_sdk::Error>,
    ) {
        let imp = self.imp();
        let profile = match profile {
            Ok(profile) => profile,
            Err(error) => {
                tracing::warn!(%error, "failed to load profile");
                return;
            }
        };
        if stamp <= imp.profile_shown.get() {
            return;
        }
        imp.profile_shown.set(stamp);
        if !imp
            .display_name_row
            .state_flags()
            .contains(gtk::StateFlags::FOCUS_WITHIN)
        {
            imp.display_name_row.set_text(&profile.display_name);
        }
        imp.user_id_row.set_subtitle(&profile.user_id);
        imp.avatar.set_text(Some(&profile.display_name));
        imp.avatar.set_custom_image(None::<&gdk::Paintable>);
        if let Some(bytes) = profile.avatar {
            // The avatar comes from a server, so it decodes off the GTK thread with a size cap.
            let decode = crate::models::decode_avatar(bytes);
            crate::support::widgets::when_ready(self, decode, move |window, picture| {
                if window.imp().profile_shown.get() == stamp {
                    window.imp().avatar.set_custom_image(picture.as_ref());
                }
            });
        }
    }

    fn toast(&self, message: &str) {
        crate::support::widgets::toast_near(self, message);
    }

    // Greyed out unless the homeserver accepts extended-profile writes (MSC4133).
    fn refresh_time_zone(&self) {
        let Some(client) = self.client() else {
            return;
        };
        // A system with only an offset has no IANA name to publish.
        if crate::support::time::local_zone_name().is_none() {
            return;
        }
        crate::support::widgets::on_tokio_ok(
            self,
            async move {
                let supported = crate::matrix::supports_extended_profiles(&client).await;
                let zone = if supported == Some(true) {
                    crate::matrix::my_time_zone(&client).await
                } else {
                    Ok(None)
                };
                (supported, zone)
            },
            |window, (supported, zone)| {
                let imp = window.imp();
                let (sensitive, subtitle) = time_zone_row_state(supported, zone.is_ok());
                imp.time_zone_row.set_visible(true);
                imp.time_zone_row.set_sensitive(sensitive);
                imp.time_zone_row.set_subtitle(&subtitle);
                imp.seeding_time_zone.set(true);
                imp.time_zone_row.set_active(matches!(zone, Ok(Some(_))));
                imp.seeding_time_zone.set(false);
            },
        );
    }

    fn apply_time_zone(&self, share: bool) {
        if self.imp().seeding_time_zone.get() {
            return;
        }
        let Some(client) = self.client() else {
            return;
        };
        let zone = crate::support::time::local_zone_name();
        crate::support::widgets::on_tokio_ok(
            self,
            async move {
                match (share, zone) {
                    (true, Some(zone)) => crate::matrix::set_time_zone(&client, &zone).await,
                    (true, None) => Err("this device has no time-zone name".to_owned()),
                    (false, _) => crate::matrix::clear_time_zone(&client).await,
                }
            },
            move |window, result| match result {
                Ok(()) => window.toast(&if share {
                    gettextrs::gettext("Your time zone is shown on your profile")
                } else {
                    gettextrs::gettext("Your time zone is hidden from your profile")
                }),
                Err(error) => {
                    tracing::warn!(%error, share, "time-zone write failed");
                    window.toast(&gettextrs::gettext(
                        "The homeserver didn't accept the change",
                    ));
                    window.refresh_time_zone();
                }
            },
        );
    }

    // This asks before renaming: the new name applies in every room on every device.
    fn apply_display_name(&self, name: &str) {
        use crate::domain::profile_scope::ProfileChange;

        let name = name.trim().to_owned();
        let change = if name.is_empty() {
            ProfileChange::AccountNameClear
        } else {
            ProfileChange::AccountName(name.clone())
        };
        let confirmed = change.clone();
        crate::chat::confirm_profile_change_on(
            self,
            &change,
            weak!(self as window, move || window
                .write_display_name(&name, &confirmed)),
        );
    }

    fn write_display_name(&self, name: &str, change: &crate::domain::profile_scope::ProfileChange) {
        let Some(client) = self.client() else {
            return;
        };
        let name = name.to_owned();
        let change = change.clone();
        crate::support::widgets::after_request(
            self,
            crate::support::runtime::spawn_tokio_try(async move {
                crate::matrix::set_display_name(&client, &name).await
            }),
            move |window, result| {
                if result.is_ok() {
                    window.mark_profile_reads_stale();
                }
                // No `refresh`: `report` raises `profile-changed`, which reloads this window. A
                // second reload would race the text in the name row.
                window.report(result.map_err(|error| error.to_string()), &change);
            },
            |result| changed_apart(result.is_ok()),
        );
    }

    // Reports `result` and notifies other windows. Silence would look like a change that landed.
    fn report(
        &self,
        result: Result<(), String>,
        change: &crate::domain::profile_scope::ProfileChange,
    ) {
        let message = match result {
            Ok(()) => {
                crate::application::emit(crate::application::Signal::Profile);
                crate::domain::profile_scope::receipt(change)
            }
            Err(error) => {
                tracing::warn!(%error, "profile write failed");
                crate::domain::profile_scope::failure(&error)
            }
        };
        self.toast(&message);
    }

    fn refresh_blocked(&self) {
        let Some(client) = self.client() else {
            return;
        };
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::ignored_users(&client).await },
            AccountPages::populate_blocked,
        );
    }

    fn follow_blocked(&self, client: &Client) {
        let mut changes = client.subscribe_to_ignore_user_list_changes();
        let weak = self.downgrade();
        let watch = glib::spawn_future_local(async move {
            while changes.next().await.is_some() {
                let Some(window) = weak.upgrade() else {
                    return;
                };
                window.refresh_blocked();
            }
        });
        if let Some(old) = self.imp().blocked_watch.replace(Some(watch)) {
            old.abort();
        }
    }

    fn populate_blocked(&self, users: Result<Vec<String>, String>) {
        let list: &gtk::ListBox = &self.imp().blocked_list;
        list.remove_all();
        let users = match users {
            Ok(users) => users,
            Err(error) => {
                tracing::warn!(%error, "failed to load blocked list");
                let row = adw::ActionRow::builder()
                    .title(gettextrs::gettext("Couldn't Load the Blocked Users"))
                    .build();
                list.append(&row);
                return;
            }
        };
        if users.is_empty() {
            let row = adw::ActionRow::builder()
                .title(gettextrs::gettext("No blocked users"))
                .build();
            list.append(&row);
            return;
        }
        // Another client or a bot can fill the list, so it loads a page at a time.
        let weak = self.downgrade();
        crate::support::paged::append_paged(
            list,
            std::rc::Rc::new(users),
            &gettextrs::gettext("Show More People"),
            std::rc::Rc::new(move |user_id: &String| blocked_row(&weak, user_id).upcast()),
        );
    }

    fn unblock(&self, user_id: &str) {
        let Some(client) = self.client() else {
            return;
        };
        let user_id = user_id.to_owned();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::set_ignored(&client, &user_id, false).await },
            |window, ok| {
                if ok {
                    window.refresh_blocked();
                } else {
                    window.toast(&gettextrs::gettext("Breve couldn't unblock this person"));
                }
            },
        );
    }

    fn pick_avatar(&self) {
        let parent = self.root().and_downcast::<gtk::Window>();
        crate::support::files::ask_one(
            parent.as_ref(),
            &gettextrs::gettext("Select a picture"),
            &crate::support::files::Kinds::images(),
            weak!(self as window, move |chosen| {
                let then = glib::clone!(
                    #[weak]
                    window,
                    move |file: gio::File| window.upload_avatar(&file)
                );
                crate::dialogs::crop::offer(
                    &window,
                    &chosen.gio_file(),
                    crate::domain::crop::Aspect::Square,
                    true,
                    then,
                );
            }),
        );
    }

    fn upload_avatar(&self, file: &gio::File) {
        let Some(client) = self.client() else {
            return;
        };
        let file = file.clone();
        crate::dialogs::account_avatar_change::confirm(
            self,
            client,
            true,
            weak!(self as window, move |kept| window.write_avatar(&file, kept)),
        );
    }

    fn write_avatar(&self, file: &gio::File, kept: Vec<crate::matrix::KeptProfile>) {
        let Some(client) = self.client() else {
            return;
        };
        let file = file.clone();
        crate::support::widgets::after_request(
            self,
            async move {
                let Some((data, mime)) = crate::support::files::read_image(&file).await else {
                    return Err(gettextrs::gettext("Breve couldn't read that file"));
                };
                crate::support::runtime::spawn_tokio_try(async move {
                    crate::matrix::set_account_avatar(&client, &mime, data)
                        .await
                        .map_err(|error| error.to_string())?;
                    Ok(crate::dialogs::account_avatar_change::finish(&client, &kept).await)
                })
                .await
            },
            |window, result| {
                // `profile-changed` reloads this window.
                match result {
                    Ok((receipt, missed)) => {
                        crate::application::emit(crate::application::Signal::Profile);
                        window.toast(&receipt);
                        if let Some(missed) = missed {
                            window.toast(&missed);
                        }
                    }
                    Err(error) => window.report(
                        Err(error),
                        &crate::domain::profile_scope::ProfileChange::AccountAvatar,
                    ),
                }
            },
            |result| changed_apart(result.is_ok()),
        );
    }
}

fn blocked_row(window: &glib::WeakRef<AccountPages>, user_id: &str) -> adw::ActionRow {
    let row = adw::ActionRow::new();
    row.set_title(&glib::markup_escape_text(user_id));
    let unblock = gtk::Button::with_label(&gettextrs::gettext("Unblock"));
    unblock.set_valign(gtk::Align::Center);
    unblock.add_css_class("flat");
    // The label says who it applies to, for a screen reader that reads the button alone.
    unblock.update_property(&[gtk::accessible::Property::Label(
        &gettextrs::gettext("Unblock {user}")
            .replace("{user}", crate::support::chars::prefix(user_id, 255)),
    )]);
    let (window, user_id) = (window.clone(), user_id.to_owned());
    unblock.connect_clicked(move |_| {
        if let Some(window) = window.upgrade() {
            window.unblock(&user_id);
        }
    });
    row.add_suffix(&unblock);
    row
}

// A write that landed after the window closed still reaches the roster and other windows.
fn changed_apart(landed: bool) {
    if landed {
        crate::application::emit(crate::application::Signal::Profile);
    }
}

// A zone that failed to load isn't "off". A switch from that state could overwrite the profile,
// so the row waits for a new read. `supported` is `None` when `/versions` failed.
fn time_zone_row_state(supported: Option<bool>, read_ok: bool) -> (bool, String) {
    if supported == Some(false) {
        return (
            false,
            gettextrs::gettext("Your homeserver doesn't support this feature."),
        );
    }
    if supported.is_some() && read_ok {
        (
            true,
            gettextrs::gettext("Share this device's time zone on your profile"),
        )
    } else {
        (false, gettextrs::gettext("Couldn't get your time zone."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page_contains(page: &impl IsA<gtk::Widget>, widget: &impl IsA<gtk::Widget>) -> bool {
        widget.as_ref().is_ancestor(page)
    }

    #[test]
    fn older_profile_read_shows_nothing() {
        skip_without_gtk!();
        let page = AccountPages::default();
        let profile = |name: &str| crate::matrix::AccountProfile {
            display_name: name.to_owned(),
            user_id: "@me:example.org".to_owned(),
            avatar: None,
        };
        let old = page.imp().profile_load.bump();
        let new = page.imp().profile_load.bump();
        page.take_profile(new, Ok(profile("New")));
        page.take_profile(old, Ok(profile("Old")));
        assert_eq!(page.imp().display_name_row.text(), "New");
    }

    #[test]
    fn pre_save_read_shows_nothing() {
        skip_without_gtk!();
        let page = AccountPages::default();
        let before = page.imp().profile_load.bump();
        page.imp().display_name_row.set_text("Saved");
        page.mark_profile_reads_stale();
        page.take_profile(
            before,
            Ok(crate::matrix::AccountProfile {
                display_name: "Old".to_owned(),
                user_id: "@me:example.org".to_owned(),
                avatar: None,
            }),
        );
        assert_eq!(page.imp().display_name_row.text(), "Saved");
    }

    #[test]
    fn older_read_survives_newest_failure() {
        skip_without_gtk!();
        let page = AccountPages::default();
        let old = page.imp().profile_load.bump();
        let new = page.imp().profile_load.bump();
        page.take_profile(
            old,
            Ok(crate::matrix::AccountProfile {
                display_name: "Old".to_owned(),
                user_id: "@me:example.org".to_owned(),
                avatar: None,
            }),
        );
        page.take_profile(new, Err(matrix_sdk::Error::UnknownError("down".into())));
        assert_eq!(page.imp().display_name_row.text(), "Old");
    }

    #[test]
    fn account_page_has_profile_contacts() {
        skip_without_gtk!();
        let page = AccountPages::default();
        let imp = page.imp();
        assert_eq!(imp.display_name_row.title(), "Display name");
        assert!(imp.client.borrow().is_none());
        assert!(page_contains(&page, &*imp.display_name_row));
        assert!(page_contains(&page, &*imp.email_list));
        assert!(page_contains(&page, &*imp.change_password_button));
        assert!(page_contains(&page, &*imp.deactivate_button));
        assert!(page_contains(&page, &*imp.room_profiles_list));
        assert!(!imp.room_profiles_group.is_visible(), "group hidden");
    }

    #[test]
    fn sessions_sit_on_devices_page() {
        skip_without_gtk!();
        let page = AccountPages::default();
        let imp = page.imp();
        assert!(page_contains(&page.devices_page(), &*imp.sessions_list));
        assert!(
            page_contains(&page, &*imp.blocked_list),
            "blocked list on Account"
        );
        assert!(!page_contains(&page.encryption_page(), &*imp.blocked_list));
        assert!(!page_contains(&page, &*imp.sessions_list));
    }

    fn rows(list: &gtk::ListBox) -> usize {
        let mut count = 0;
        let mut child = list.first_child();
        while let Some(widget) = child {
            child = widget.next_sibling();
            count += 1;
        }
        count
    }

    #[test]
    fn blocked_list_loads_by_page() {
        use crate::domain::paging::PAGE;
        skip_without_gtk!();
        let window = AccountPages::default();
        let users: Vec<String> = (0..PAGE * 2)
            .map(|n| format!("@u{n}:example.org"))
            .collect();
        window.populate_blocked(Ok(users));
        assert_eq!(rows(&window.imp().blocked_list), PAGE + 1);
        window.populate_blocked(Ok(vec!["@one:example.org".to_owned()]));
        assert_eq!(rows(&window.imp().blocked_list), 1);
        window.populate_blocked(Ok(Vec::new()));
        assert_eq!(rows(&window.imp().blocked_list), 1, "empty-list note");
    }

    #[test]
    fn failed_blocked_list_shows_error() {
        skip_without_gtk!();
        let window = AccountPages::default();
        window.populate_blocked(Err("store".to_owned()));
        let row = window
            .imp()
            .blocked_list
            .row_at_index(0)
            .and_downcast::<adw::ActionRow>()
            .expect("a row");
        assert_eq!(row.title(), "Couldn't Load the Blocked Users");
    }

    #[test]
    fn sessions_come_page_at_time() {
        use crate::domain::paging::PAGE;
        skip_without_gtk!();
        let window = AccountPages::default();
        let device = |n: usize| crate::matrix::DeviceInfo {
            id: format!("DEV{n}"),
            display_name: String::new(),
            is_current: false,
            verified: false,
            last_seen_ms: None,
            stale: false,
        };
        window.populate_sessions((0..PAGE * 2).map(device).collect());
        assert_eq!(rows(&window.imp().sessions_list), PAGE + 1);
        window.populate_sessions(vec![device(0)]);
        assert_eq!(rows(&window.imp().sessions_list), 1);
    }
}

#[cfg(test)]
mod time_zone_tests {
    use super::time_zone_row_state;

    #[test]
    fn unsupported_server_greys_row() {
        let (sensitive, note) = time_zone_row_state(Some(false), true);
        assert!(!sensitive);
        assert!(note.contains("doesn't support"), "{note}");
        assert!(time_zone_row_state(Some(true), true).0);
        assert!(
            !time_zone_row_state(Some(true), false).0,
            "failed read waits"
        );
    }

    #[test]
    fn unknown_support_not_blamed() {
        let (sensitive, note) = time_zone_row_state(None, true);
        assert!(!sensitive);
        assert!(note.contains("Couldn't get"), "{note}");
    }
}

#[cfg(test)]
mod profile_tests {
    use super::*;

    #[test]
    fn id_shows_on_profile_failure() {
        skip_without_gtk!();
        let (_server, client) =
            glib::MainContext::new().block_on(crate::test_support::on_runtime(async {
                let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
                let client = server.client_builder().build().await;
                (server, client)
            }));
        let expected = client.user_id().expect("a signed-in mock").to_string();
        let pages = AccountPages::default();
        pages.set_client(client);
        pages.refresh_profile();
        assert_eq!(
            pages.imp().user_id_row.subtitle().as_deref(),
            Some(expected.as_str())
        );
    }
}
