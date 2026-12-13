//! Hourly check for a newer published build. It emits `update-available` for each main menu.
//! It lives on the application, as windows come and go.

use super::*;
use crate::shell::updates::Release;

pub(crate) enum UpdateOutcome {
    Available(Release),
    /// The published version is the running one, or older.
    Current,
    /// The check didn't finish or the answer was unreadable. The reason goes to the log
    /// (untranslated).
    Failed,
}

impl MatrixClientApplication {
    /// Starts the update checks and registers the notification button's action, which needs no
    /// open window.
    pub(super) fn start_update_checks(&self) {
        self.setup_download_update_action();

        glib::timeout_add_seconds_local_once(
            crate::shell::updates::FIRST_CHECK_DELAY_SECONDS,
            weak!(self as app, move || app.check_for_update_quietly()),
        );

        glib::timeout_add_seconds_local(
            crate::shell::updates::CHECK_INTERVAL_SECONDS,
            glib::clone!(
                #[weak(rename_to = app)]
                self,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move || {
                    app.check_for_update_quietly();
                    glib::ControlFlow::Continue
                }
            ),
        );
    }

    // Both the notification button and the main menu item run it.
    fn setup_download_update_action(&self) {
        let action = gio::SimpleAction::new("download-update", None);
        action.connect_activate(weak!(self as app, move |_, _| {
            crate::support::uri::open(&crate::shell::updates::download_url());
            app.clear_latest_release();
            for window in app.windows() {
                if let Some(window) = window.downcast_ref::<crate::window::MatrixClientWindow>() {
                    window.show_update_in_menu(None);
                }
            }
        }));
        self.add_action(&action);
    }

    // Fails silently, as this is the scheduled path and the user didn't ask for the check.
    fn check_for_update_quietly(&self) {
        if !crate::settings::UPDATE_CHECK.get() {
            return;
        }
        glib::spawn_future_local(weak!(self as app, async move {
            app.check_for_update().await;
        }));
    }

    /// The Check button in Settings waits for the result and ignores the setting. The user asked.
    pub(crate) async fn check_for_update(&self) -> UpdateOutcome {
        tracing::debug!("checking for newer published version");
        match crate::support::runtime::spawn_tokio_try(crate::shell::updates::fetch()).await {
            Ok(Some(release)) => {
                if crate::shell::updates::is_newer(
                    &release.version,
                    &crate::shell::updates::running_version(),
                ) {
                    self.announce_update(&release);
                    UpdateOutcome::Available(release)
                } else {
                    UpdateOutcome::Current
                }
            }
            Ok(None) => {
                tracing::debug!("update file names no version");
                UpdateOutcome::Failed
            }
            Err(reason) => {
                tracing::debug!(%reason, "update check didn't finish");
                UpdateOutcome::Failed
            }
        }
    }

    // Shows one desktop notification, the first time this device sees the version.
    fn announce_update(&self, release: &Release) {
        tracing::info!(version = %release.version, "newer version published");
        self.imp().latest_release.replace(Some(release.clone()));
        self.emit_by_name::<()>(super::UPDATE_AVAILABLE, &[&release.version]);

        if crate::settings::UPDATE_ANNOUNCED.get() == release.version {
            return;
        }
        crate::settings::UPDATE_ANNOUNCED.set(&release.version);

        self.post_update_notice(release);
    }

    // Uses D-Bus instead of `GNotification`, which needs an installed desktop file that an
    // `AppImage` lacks. The button opens the link.
    fn post_update_notice(&self, release: &Release) {
        let (title, button) = crate::shell::updates::banner_copy(&release.version);
        let body = crate::shell::updates::notice_body(release);
        let (pressed, mut press) = tokio::sync::mpsc::unbounded_channel();
        crate::support::runtime::spawn_detached(async move {
            if let Err(error) =
                crate::matrix::show_action_notice(title, body, button, pressed).await
            {
                tracing::debug!(%error, "failed to show update notification");
            }
        });
        // An async `#[weak]` upgrades before the first await, so this upgrades after it.
        let app = self.downgrade();
        glib::spawn_future_local(async move {
            if press.recv().await.is_some() {
                if let Some(app) = app.upgrade() {
                    app.activate_action("download-update", None);
                }
            }
        });
    }

    /// The newest release a check found, for a window created after the check finished.
    pub(crate) fn latest_release(&self) -> Option<Release> {
        self.imp().latest_release.borrow().clone()
    }

    // Keeps the menu item from coming back this session once the user follows the link.
    fn clear_latest_release(&self) {
        self.imp().latest_release.replace(None);
    }
}

pub(crate) fn latest_release() -> Option<Release> {
    super::instance().and_then(|app| app.latest_release())
}
