//! Encryption page of Settings: E2EE status, key-backup recovery and SAS device verification.
//! Holds the session [`Client`] and calls the GTK-free `crate::matrix` services.

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::Client;

use crate::dialogs::verification::VerificationDialog;
use crate::matrix::{EncryptionError, EncryptionStatus, RecoveryAffordance};
use crate::support::widgets::SetClass;

mod dehydrated;
mod identity_reset;
mod key_files;

mod imp {
    use std::cell::{Cell, RefCell};

    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/ceearrbee/Breve/security.ui")]
    pub struct SecurityPage {
        #[template_child]
        pub session_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub recovery_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub recovery_key_row: TemplateChild<adw::PasswordEntryRow>,
        #[template_child]
        pub restore_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub restore_status: TemplateChild<gtk::Label>,
        #[template_child]
        pub restore_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub verify_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub setup_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub setup_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub setup_button_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub reset_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub reset_identity_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub manage_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub change_key_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub disable_backup_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub key_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub setup_key_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub setup_key_copy_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub setup_status: TemplateChild<gtk::Label>,
        #[template_child]
        pub verify_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub export_keys_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub import_keys_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub verified_only_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub dehydrated_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub dehydrated_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub dehydrated_renew_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub dehydrated_renew_button: TemplateChild<gtk::Button>,
        pub(crate) client: RefCell<Option<Client>>,
        pub(crate) status_watch: RefCell<Option<glib::JoinHandle<()>>>,
        /// Counts delivered statuses. A snapshot that a newer one has passed is ignored.
        pub(crate) watched_statuses: std::cell::Cell<u64>,
        pub(crate) affordance: Cell<RecoveryAffordance>,
        /// Set while a recheck wait is pending, so only one wait runs at a time.
        pub(crate) recheck_due: Cell<bool>,
        /// Set while code changes the dehydrated switch, so the change sends no request.
        pub(crate) dehydrated_busy: Cell<bool>,
    }

    impl std::fmt::Debug for SecurityPage {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("SecurityPage").finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SecurityPage {
        const NAME: &'static str = "SecurityPage";
        type Type = super::SecurityPage;
        type ParentType = adw::PreferencesPage;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for SecurityPage {
        fn dispose(&self) {
            // The receiver is dropped with the task and the tokio side releases the client.
            if let Some(watch) = self.status_watch.take() {
                watch.abort();
            }
        }

        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            // The page says the user can't see a new key again, so clear the key when the page
            // leaves the screen.
            obj.connect_unmap(Self::Type::clear_recovery_key);
            self.restore_button
                .connect_clicked(weak!(obj, move |_| obj.restore()));
            self.recovery_key_row
                .connect_entry_activated(weak!(obj, move |_| obj.restore()));
            self.recovery_key_row.connect_changed(glib::clone!(
                #[weak(rename_to = button)]
                self.restore_button,
                move |row| button
                    .set_sensitive(row.is_sensitive() && !row.text().trim().is_empty())
            ));
            self.restore_button.set_sensitive(false);
            self.setup_button
                .connect_clicked(weak!(obj, move |_| obj.set_up_recovery()));
            self.reset_identity_button
                .connect_clicked(weak!(obj, move |_| obj.reset_identity()));
            self.change_key_button
                .connect_clicked(weak!(obj, move |_| obj.change_recovery_key()));
            self.disable_backup_button
                .connect_clicked(weak!(obj, move |_| obj.disable_recovery()));
            self.setup_key_copy_button
                .connect_clicked(weak!(obj, move |_| obj.copy_recovery_key()));
            self.verify_button
                .connect_clicked(weak!(obj, move |_| obj.verify()));
            self.export_keys_button
                .connect_clicked(weak!(obj, move |_| obj.export_keys()));
            self.import_keys_button
                .connect_clicked(weak!(obj, move |_| obj.import_keys()));
            crate::support::widgets::connect_key_row(
                &self.verified_only_row,
                crate::settings::VERIFIED_DEVICES_ONLY,
            );
            obj.connect_dehydrated();
        }
    }

    impl WidgetImpl for SecurityPage {}
    impl PreferencesPageImpl for SecurityPage {}
}

glib::wrapper! {
    pub struct SecurityPage(ObjectSubclass<imp::SecurityPage>)
        @extends adw::PreferencesPage, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for SecurityPage {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl SecurityPage {
    pub(crate) fn set_client(&self, client: Client) {
        let mut statuses = crate::matrix::watch_encryption_status(&client);
        self.imp().client.replace(Some(client));
        let page = self.downgrade();
        let watch = glib::spawn_future_local(async move {
            while statuses.changed().await.is_ok() {
                let Some(page) = page.upgrade() else {
                    break;
                };
                // Copied out so the watch lock is free while the page fills.
                let status = *statuses.borrow_and_update();
                if let Some(status) = status {
                    let imp = page.imp();
                    imp.watched_statuses.set(imp.watched_statuses.get() + 1);
                    page.populate(status);
                }
            }
        });
        if let Some(old) = self.imp().status_watch.replace(Some(watch)) {
            old.abort();
        }
    }

    pub(super) fn client(&self) -> Option<Client> {
        self.imp().client.borrow().clone()
    }

    pub(super) fn refresh_status(&self) {
        let Some(client) = self.client() else {
            return;
        };
        let started = self.imp().watched_statuses.get();
        crate::support::widgets::on_tokio(
            self,
            async move { crate::matrix::encryption_status(&client).await },
            move |window, status| {
                if window.imp().watched_statuses.get() != started {
                    return;
                }
                match status {
                    Ok(status) => window.populate(status),
                    Err(_) => window.recheck_while_checking(window.imp().affordance.get()),
                }
            },
        );
    }

    fn populate(&self, status: EncryptionStatus) {
        let imp = self.imp();
        imp.session_row.set_subtitle(&if status.session_verified {
            gettextrs::gettext("Verified")
        } else {
            gettextrs::gettext("Not verified")
        });
        imp.verify_group.set_visible(!status.session_verified);
        let affordance = status.affordance();
        imp.recovery_row
            .set_subtitle(&crate::matrix::recovery_subtitle(status.subtitle_status()));

        imp.affordance.set(affordance);
        imp.restore_group
            .set_visible(affordance == RecoveryAffordance::Unlock);
        imp.reset_group
            .set_visible(identity_reset::reset_offered(affordance));
        imp.setup_group.set_visible(matches!(
            affordance,
            RecoveryAffordance::Create | RecoveryAffordance::Reset
        ));
        imp.manage_group
            .set_visible(affordance == RecoveryAffordance::None);
        let copy = setup_copy(affordance);
        imp.setup_group.set_title(&copy.title);
        imp.setup_group.set_description(Some(&copy.body));
        imp.setup_button_label.set_label(&copy.button);
        self.show_dehydrated(affordance == RecoveryAffordance::None);
        self.recheck_while_checking(affordance);
    }

    // A failed check leaves the page at Checking with no state change to follow. Ask
    // again every [`RECHECK_WAIT`] while the page is on screen.
    fn recheck_while_checking(&self, affordance: RecoveryAffordance) {
        if affordance != RecoveryAffordance::Checking || self.imp().recheck_due.replace(true) {
            return;
        }
        let weak = self.downgrade();
        glib::timeout_add_local_once(RECHECK_WAIT, move || {
            let Some(window) = weak.upgrade() else {
                return;
            };
            window.imp().recheck_due.set(false);
            if window.is_mapped() && window.imp().affordance.get() == RecoveryAffordance::Checking {
                window.refresh_status();
            }
        });
    }

    // Asks first where the homeserver holds a backup that this device can't open.
    fn set_up_recovery(&self) {
        match self.imp().affordance.get() {
            RecoveryAffordance::Create => {
                self.run_key_flow(
                    |client| async move { crate::matrix::enable_recovery(&client).await },
                );
                return;
            }
            RecoveryAffordance::Reset => {}
            // While the backup is unknown or present, a setup could overwrite it.
            _ => return,
        }
        self.confirm(
            &gettextrs::gettext("Replace the Backup?"),
            &gettextrs::gettext("The existing key backup can't be unlocked without its original key. Creating a new backup will replace it, and messages stored only in the old backup won't be recoverable."),
            &gettextrs::gettext("Replace"),
            |window| window.run_key_flow(|client| async move {
                crate::matrix::replace_recovery(&client).await
            }),
        );
    }

    fn change_recovery_key(&self) {
        self.confirm(
            &gettextrs::gettext("Change Recovery Key?"),
            &gettextrs::gettext("Creates a new recovery key and invalidates the old one."),
            &gettextrs::gettext("Change"),
            |window| {
                window.run_key_flow(|client| async move {
                    crate::matrix::change_recovery_key(&client).await
                });
            },
        );
    }

    fn disable_recovery(&self) {
        let Some(client) = self.client() else {
            return;
        };
        self.confirm(
            &gettextrs::gettext("Turn Off Recovery?"),
            &gettextrs::gettext("Deletes the key backup on your homeserver. New devices won't be able to read your older encrypted messages."),
            &gettextrs::gettext("Turn Off"),
            move |window| {
                let client = client.clone();
                window.imp().disable_backup_button.set_sensitive(false);
                crate::support::widgets::after_request(
                    window,
                    crate::support::runtime::spawn_tokio_try(async move {
                        crate::matrix::disable_recovery(&client).await
                    }),
                    |window, result| {
                        window.imp().disable_backup_button.set_sensitive(true);
                        if result.is_ok() {
                            window.imp().key_group.set_visible(false);
                        }
                        crate::support::widgets::toast_near(window, &backup_off_message(&result));
                        window.refresh_status();
                    },
                    |result| {
                        show_apart(
                            &gettextrs::gettext("Recovery"),
                            &backup_off_message(&result),
                            None,
                        );
                    },
                );
            },
        );
    }

    fn run_key_flow<F, Fut>(&self, flow: F)
    where
        F: FnOnce(Client) -> Fut + 'static,
        Fut: std::future::Future<Output = Result<String, EncryptionError>> + Send + 'static,
    {
        let Some(client) = self.client() else {
            return;
        };
        let imp = self.imp();
        imp.setup_button.set_sensitive(false);
        imp.change_key_button.set_sensitive(false);
        imp.setup_status.set_visible(false);
        let work = crate::support::runtime::spawn_tokio_try(flow(client));
        // Hold a strong reference. The homeserver has the new key and the user must see it,
        // even if this page closed while the flow ran.
        let page = self.clone();
        glib::spawn_future_local(async move {
            let result = work.await;
            page.key_flow_done(result);
        });
    }

    fn key_flow_done(&self, result: Result<String, EncryptionError>) {
        let imp = self.imp();
        imp.setup_button.set_sensitive(true);
        imp.change_key_button.set_sensitive(true);
        match result {
            // A page that is off screen gets no unmap and nothing clears the key.
            Ok(key) if key_needs_dialog(self.is_mapped()) => {
                show_key_apart(&key);
                self.refresh_status();
            }
            Ok(key) => {
                imp.setup_key_label.set_text(&key);
                imp.key_group.set_visible(true);
                self.refresh_status();
            }
            Err(error) => {
                tracing::warn!(%error, "recovery setup failed");
                self.show_setup_status(&error.message());
                if key_needs_dialog(self.is_mapped()) {
                    show_apart(
                        &gettextrs::gettext("Recovery Failed"),
                        &error.message(),
                        None,
                    );
                } else {
                    crate::support::widgets::toast_near(self, &error.message());
                }
            }
        }
    }

    pub(super) fn confirm(
        &self,
        heading: &str,
        body: &str,
        action: &str,
        on_yes: impl Fn(&Self) + 'static,
    ) {
        crate::support::widgets::confirm(
            self,
            heading,
            body,
            action,
            weak!(self as window, move || on_yes(&window)),
        );
    }

    // The label holds the only copy of the key that the page keeps, and it's selectable.
    fn clear_recovery_key(&self) {
        let imp = self.imp();
        imp.setup_key_label.set_text("");
        imp.key_group.set_visible(false);
    }

    fn copy_recovery_key(&self) {
        let key = self.imp().setup_key_label.text();
        if !key.is_empty() {
            crate::support::widgets::copy_secret(self, &key);
            self.show_setup_status(&gettextrs::gettext("Recovery key copied to clipboard"));
        }
    }

    fn show_setup_status(&self, message: &str) {
        let label = &self.imp().setup_status;
        label.set_label(message);
        label.set_visible(true);
    }

    fn restore(&self) {
        let Some(client) = self.client() else {
            return;
        };
        let key = self.imp().recovery_key_row.text().trim().to_owned();
        if key.is_empty() {
            return;
        }
        let imp = self.imp();
        imp.restore_button.set_sensitive(false);
        imp.recovery_key_row.set_sensitive(false);
        imp.restore_status.set_visible(false);
        crate::support::widgets::on_tokio(
            self,
            async move { crate::matrix::recover(&client, key).await },
            move |window, result| {
                let imp = window.imp();
                imp.recovery_key_row.set_sensitive(true);
                imp.restore_button.set_sensitive(true);
                let Ok(result) = result else { return };
                match result {
                    Ok(()) => {
                        imp.recovery_key_row.set_text("");
                        window.show_restore_status(
                            &gettextrs::gettext(
                                "The key is correct. Breve is decrypting your history…",
                            ),
                            false,
                        );
                        window.refresh_status();
                        // `recover()` turned on the key backup. Retry the loaded UTD messages so
                        // the open history decrypts.
                        crate::logging::warn_err(
                            "failed to start decryption retry",
                            gtk::prelude::WidgetExt::activate_action(
                                window,
                                "app.retry-decryption",
                                None,
                            ),
                        );
                    }
                    Err(error) => {
                        tracing::warn!(%error, "recovery with a key failed");
                        window.show_restore_status(&error.message(), true);
                    }
                }
            },
        );
    }

    fn report(&self, message: &str) {
        crate::support::widgets::toast_near(self, message);
    }

    fn show_restore_status(&self, message: &str, is_error: bool) {
        let label = &self.imp().restore_status;
        label.set_label(message);
        label.set_visible(true);
        label.set_class("error", is_error);
    }

    fn verify(&self) {
        let Some(client) = self.client() else {
            return;
        };
        glib::spawn_future_local(weak!(self as window, async move {
            match crate::support::runtime::spawn_tokio_try(async move {
                crate::matrix::start_self_verification(client).await
            })
            .await
            {
                Ok((updates, control)) => {
                    let dialog = VerificationDialog::default();
                    dialog.start(updates, control);
                    dialog.present(Some(&window));
                }
                Err(error) => {
                    tracing::warn!(%error, "self-verification failed to start");
                    window.report(&error.message());
                }
            }
        }));
    }
}

const RECHECK_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

#[derive(Debug, PartialEq, Eq)]
struct SetupCopy {
    title: String,
    body: String,
    button: String,
}

fn setup_copy(affordance: RecoveryAffordance) -> SetupCopy {
    if affordance == RecoveryAffordance::Reset {
        return SetupCopy {
            title: gettextrs::gettext("Replace recovery"),
            body: gettextrs::gettext("The homeserver has a backup, but this account has no recovery key for it. Replace it with a new backup and a new recovery key."),
            button: gettextrs::gettext("Replace Backup…"),
        };
    }
    SetupCopy {
        title: gettextrs::gettext("Turn on recovery"),
        body: gettextrs::gettext(
            "A backup holds your encrypted history. Your recovery key \
                                  unlocks it.",
        ),
        button: gettextrs::gettext("Turn On Recovery…"),
    }
}

fn key_needs_dialog(page_on_screen: bool) -> bool {
    !page_on_screen
}

fn show_key_apart(key: &str) {
    let label = gtk::Label::builder()
        .label(key)
        .selectable(true)
        .wrap(true)
        .css_classes(["monospace"])
        .build();
    let copy = gtk::Button::with_label(&gettextrs::gettext("Copy"));
    copy.set_halign(gtk::Align::Center);
    let column = gtk::Box::new(gtk::Orientation::Vertical, 12);
    column.append(&label);
    column.append(&copy);
    let key = key.to_owned();
    copy.connect_clicked(move |button| crate::support::widgets::copy_secret(button, &key));
    show_apart(
        &gettextrs::gettext("Your New Recovery Key"),
        &gettextrs::gettext("Keep this key in a safe place. Breve won't show it again."),
        Some(column.upcast_ref()),
    );
}

fn backup_off_message(result: &Result<(), EncryptionError>) -> String {
    match result {
        Ok(()) => gettextrs::gettext("Recovery is off"),
        Err(error) => {
            tracing::warn!(%error, "turning off secure backup failed");
            error.message()
        }
    }
}

/// Alert over the active window, else over any application window, else in a window of
/// its own, so the message survives a closed page.
pub(crate) fn show_apart(heading: &str, body: &str, extra: Option<&gtk::Widget>) {
    let window = gtk::gio::Application::default()
        .and_downcast::<gtk::Application>()
        .and_then(|app| {
            app.active_window()
                .or_else(|| app.windows().into_iter().next())
        });
    let dialog = adw::AlertDialog::builder()
        .heading(heading)
        .body(body)
        .build();
    if let Some(extra) = extra {
        dialog.set_extra_child(Some(extra));
    }
    dialog.add_response("close", &gettextrs::gettext("Close"));
    crate::support::dialog::close_on_ctrl_w(&dialog);
    dialog.present(window.as_ref());
}

#[cfg(test)]
mod tests;
