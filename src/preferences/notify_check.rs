//! Check Notifications on the Notifications page. Facts come from `crate::domain::notify_check`.
//! Each problem gets one sentence, and a button sends a test notification.

use adw::prelude::*;
use gtk::gio;

use crate::domain::notify_check::{all_clear, problems, words, Facts};

const SERVICE: &str = "org.freedesktop.Notifications";

impl super::imp::Preferences {
    pub(super) fn connect_notify_check(&self) {
        let button = gtk::Button::builder()
            .label(gettextrs::gettext("Check"))
            .valign(gtk::Align::Center)
            .build();
        let row = adw::ActionRow::builder()
            .title(gettextrs::gettext("Check notifications"))
            .subtitle(gettextrs::gettext(
                "Find out what blocks notifications, and send a test notification",
            ))
            .activatable_widget(&button)
            .build();
        row.add_suffix(&button);
        self.notifications_group.add(&row);
        button.connect_clicked(|button| {
            let button = button.clone();
            glib::spawn_future_local(async move {
                let facts = collect().await;
                show_result(&button, facts);
            });
        });
    }
}

async fn collect() -> Facts {
    Facts {
        switch_on: crate::settings::NOTIFICATIONS_ENABLED.get(),
        service: service_available().await,
        permitted: crate::support::platform::notifications_allowed(),
        do_not_disturb: crate::support::do_not_disturb::is_on(),
        quits_on_close: crate::settings::close_action() == crate::settings::CloseAction::Quit,
    }
}

// True when a notification service owns its name on the session bus, or the bus can start one.
// `None` on WSL, which posts through a Windows toast.
async fn service_available() -> Option<bool> {
    if crate::support::wsl::is_wsl() {
        return None;
    }
    let bus = gio::bus_get_future(gio::BusType::Session).await.ok()?;
    let ask = |method: &'static str, args: Option<glib::Variant>, reply: &'static str| {
        bus.call_future(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            method,
            args.as_ref(),
            glib::VariantTy::new(reply).ok(),
            gio::DBusCallFlags::NONE,
            2000,
        )
    };
    let owned = ask("NameHasOwner", Some((SERVICE,).to_variant()), "(b)")
        .await
        .ok()?
        .child_value(0)
        .get::<bool>()?;
    if owned {
        return Some(true);
    }
    let names = ask("ListActivatableNames", None, "(as)").await.ok()?;
    let names = names.child_value(0).get::<Vec<String>>()?;
    Some(names.iter().any(|name| name == SERVICE))
}

fn show_result(anchor: &gtk::Button, facts: Facts) {
    let found = problems(facts);
    let body = if found.is_empty() {
        all_clear()
    } else {
        found
            .into_iter()
            .map(words)
            .collect::<Vec<_>>()
            .join("\n\n")
    };
    let dialog = crate::support::widgets::alert(
        Some(&gettextrs::gettext("Notifications")),
        Some(&body),
        &[
            ("close", &gettextrs::gettext("Close")),
            ("test", &gettextrs::gettext("Send Test Notification")),
        ],
    );
    dialog.set_response_appearance("test", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("test"));
    let button = anchor.clone();
    dialog.connect_response(Some("test"), move |_, _| send_test(&button));
    dialog.present(Some(anchor));
}

// Posts a test notification and says so near `near` on failure. The button stays after the dialog
// closes.
fn send_test(near: &gtk::Button) {
    let (clicked, _ignored) = tokio::sync::mpsc::unbounded_channel();
    let summary = gettextrs::gettext("Breve test notification");
    let body = gettextrs::gettext("Desktop notifications are working.");
    let button = gettextrs::gettext("Close");
    crate::support::widgets::on_tokio_ok(
        near,
        async move { crate::matrix::show_action_notice(summary, body, button, clicked).await },
        |near, posted| {
            if let Err(error) = posted {
                tracing::warn!(%error, "test notification failed to post");
                crate::support::widgets::toast_near(
                    near,
                    &gettextrs::gettext("Couldn't send the test notification"),
                );
            }
        },
    );
}
