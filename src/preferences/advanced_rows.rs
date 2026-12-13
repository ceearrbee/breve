//! Feedback and Developer groups of the Advanced page, built in code to keep the template
//! under its line cap. `row_setup.rs` connects the rows.

use adw::prelude::*;
use gettextrs::gettext;

impl super::imp::Preferences {
    pub(super) fn build_advanced_rows(&self) {
        let feedback = adw::PreferencesGroup::builder()
            .title(gettext("Feedback"))
            .description(gettext(
                "Ask a question, report a bug or share an idea in Breve's Matrix room.",
            ))
            .build();
        self.support_open_button.set_label(&gettext("Open"));
        self.support_open_button.set_valign(gtk::Align::Center);
        self.support_open_button.add_css_class("flat");
        // The subtitle is set in `row_setup.rs`, from `config::SUPPORT_ROOM_URI`.
        self.support_row.set_title(&gettext("Breve room"));
        self.support_row.add_suffix(&self.support_open_button);
        self.support_row
            .set_activatable_widget(Some(&self.support_open_button));
        feedback.add(&self.support_row);
        self.diagnostics_page.insert(&feedback, 0);

        let developer = adw::PreferencesGroup::builder()
            .title(gettext("Developer"))
            .build();
        self.message_source_row.set_title(&gettext("View Source"));
        self.message_source_row.set_subtitle(&gettext(
            "Show the event ID and raw JSON of a message in its menu",
        ));
        developer.add(&self.message_source_row);
        self.diagnostics_page.add(&developer);
        self.diagnostics_page.add(&reset_group());
    }
}

fn reset_group() -> adw::PreferencesGroup {
    let button = gtk::Button::builder()
        .label(gettext("Reset…"))
        .valign(gtk::Align::Center)
        .css_classes(["destructive-action"])
        .build();
    let row = adw::ActionRow::builder()
        .title(gettext("Reset to defaults"))
        .subtitle(gettext(
            "Reset appearance, behavior, and keyboard shortcuts. Privacy and network settings won't change.",
        ))
        .activatable_widget(&button)
        .build();
    row.add_suffix(&button);
    button.connect_clicked(ask_reset);
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Reset"))
        .build();
    group.add(&row);
    group
}

// With Sync Settings on, the user picks between this device and every device.
fn ask_reset(button: &gtk::Button) {
    use crate::settings::Reach;
    let body = gettext(
        "Resets appearance, behavior, and keyboard shortcuts to defaults. Your account, conversations, per-room settings, and privacy/network settings won't change. Some changes apply after restart.",
    );
    let heading = gettext("Reset All Settings?");
    let near = button.clone();
    if !crate::settings::SYNC_SETTINGS.get() {
        crate::support::widgets::confirm(button, &heading, &body, &gettext("Reset"), move || {
            apply_reset(&near, Reach::ThisDevice);
        });
        return;
    }
    let body = format!(
        "{body}\n\n{}",
        gettext("Sync Settings is on. Reset only this device, or all synced devices?")
    );
    let dialog = crate::support::widgets::alert(
        Some(&heading),
        Some(&body),
        &[
            ("cancel", &gettext("Cancel")),
            ("this", &gettext("This Device")),
            ("all", &gettext("All Devices")),
        ],
    );
    dialog.set_response_appearance("this", adw::ResponseAppearance::Destructive);
    dialog.set_response_appearance("all", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.connect_response(None, move |_, response| match response {
        "this" => apply_reset(&near, Reach::ThisDevice),
        "all" => apply_reset(&near, Reach::AllDevices),
        _ => {}
    });
    dialog.present(Some(button));
}

// Open rows hold the values they read at open, so a reset reopens Settings.
fn apply_reset(near: &gtk::Button, reach: crate::settings::Reach) {
    crate::settings::reset_to_defaults(reach);
    // Settings closes and reopens after the question's response handler returns.
    let near = near.clone();
    glib::idle_add_local_once(move || {
        super::settings_file::apply_imported(&near, &gettext("Settings reset to defaults."));
    });
}
