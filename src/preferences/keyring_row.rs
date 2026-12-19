//! Keyring row of Diagnostics: whether Breve found a keyring, with the steps to take if it didn't.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::Preferences;

impl Preferences {
    pub(super) fn add_keyring_row(&self) {
        // The steps are for a Secret Service, which these systems don't use.
        if cfg!(any(target_os = "macos", windows)) {
            return;
        }
        let imp = self.imp();
        let Some(group) = imp
            .platform_limits_row
            .ancestor(adw::PreferencesGroup::static_type())
            .and_downcast::<adw::PreferencesGroup>()
        else {
            return;
        };
        let (row, button) = keyring_row();
        group.add(&row);
        glib::spawn_future_local(glib::clone!(
            #[weak]
            row,
            #[weak]
            button,
            async move {
                let facts = crate::shell::keyring_setup::probe().await;
                show_facts(&row, &button, facts);
            }
        ));
    }
}

fn keyring_row() -> (adw::ActionRow, gtk::Button) {
    let button = gtk::Button::builder()
        .label(gettextrs::gettext("Set Up a Keyring…"))
        .valign(gtk::Align::Center)
        .action_name("app.keyring-setup")
        .visible(false)
        .css_classes(["flat"])
        .build();
    let row = adw::ActionRow::builder()
        .title(gettextrs::gettext("Keyring"))
        .subtitle(gettextrs::gettext(
            "Stores your session in the system keyring",
        ))
        .build();
    row.add_suffix(&button);
    (row, button)
}

fn show_facts(
    row: &adw::ActionRow,
    button: &gtk::Button,
    facts: crate::domain::keyring_setup::Facts,
) {
    row.set_subtitle(&crate::shell::keyring_setup::status_line(facts));
    button.set_visible(!crate::domain::keyring_setup::ready(facts));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::keyring_setup::{Facts, Package};

    #[test]
    fn missing_keyring_shows_steps_button() {
        skip_without_gtk!();
        let (row, button) = keyring_row();
        show_facts(&row, &button, Facts::default());
        assert!(button.get_visible());
        assert_eq!(button.action_name().as_deref(), Some("app.keyring-setup"));
        let ready = Facts {
            package: Package::AppImage,
            bus: true,
            secret_service: true,
            ..Facts::default()
        };
        show_facts(&row, &button, ready);
        assert!(!button.get_visible());
        assert_eq!(row.subtitle().as_deref(), Some("Found"));
    }
}
