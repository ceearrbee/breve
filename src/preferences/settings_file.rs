//! Export Settings and Import Settings on Diagnostics, which move the settings to another
//! computer in a file that `crate::settings::transfer` reads and writes.

use adw::prelude::*;
use gtk::gio;

impl super::imp::Preferences {
    pub(super) fn connect_settings_file(&self) {
        let Some(group) = self
            .platform_limits_row
            .ancestor(adw::PreferencesGroup::static_type())
            .and_downcast::<adw::PreferencesGroup>()
        else {
            return;
        };
        let export = row(
            &gettextrs::gettext("Export settings"),
            &gettextrs::gettext("Save customized settings to a file"),
            &gettextrs::gettext("Export…"),
        );
        let import = row(
            &gettextrs::gettext("Import settings"),
            &gettextrs::gettext("Import settings from a file"),
            &gettextrs::gettext("Import…"),
        );
        group.add(&export.0);
        group.add(&import.0);
        export.1.connect_clicked(ask_export);
        import.1.connect_clicked(ask_import);
    }
}

fn row(title: &str, subtitle: &str, label: &str) -> (adw::ActionRow, gtk::Button) {
    let button = gtk::Button::builder()
        .label(label)
        .valign(gtk::Align::Center)
        .build();
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle(subtitle)
        .activatable_widget(&button)
        .build();
    row.add_suffix(&button);
    (row, button)
}

fn parent_of(button: &gtk::Button) -> Option<gtk::Window> {
    button.root().and_downcast::<gtk::Window>()
}

const SETTINGS_FILE_BUDGET: u64 = 1024 * 1024;

fn ask_export(button: &gtk::Button) {
    let Some(text) = crate::settings::transfer::export() else {
        crate::support::widgets::toast_near(
            button,
            &gettextrs::gettext("Breve can't read its settings"),
        );
        return;
    };
    let near = button.downgrade();
    crate::support::files::ask_save(
        parent_of(button).as_ref(),
        &gettextrs::gettext("Export Settings"),
        "breve-settings.json",
        move |chosen| {
            glib::spawn_future_local(async move {
                let written = chosen.write(text.into_bytes()).await.is_ok();
                if let Some(near) = near.upgrade() {
                    let words = if written {
                        gettextrs::gettext("Settings exported to the file")
                    } else {
                        gettextrs::gettext("Breve couldn't write the file")
                    };
                    crate::support::widgets::toast_near(&near, &words);
                }
            });
        },
    );
}

fn import_words(read: Result<Vec<u8>, crate::support::files::Unreadable>) -> (usize, String) {
    use crate::support::files::Unreadable;
    match read {
        Ok(bytes) => match crate::settings::transfer::import(&String::from_utf8_lossy(&bytes)) {
            Ok(count) => (
                count,
                gettextrs::ngettext(
                    "{n} setting changed",
                    "{n} settings changed",
                    u32::try_from(count).unwrap_or(u32::MAX),
                )
                .replace("{n}", &count.to_string()),
            ),
            Err(_) => (0, gettextrs::gettext("This isn't a Breve settings file")),
        },
        Err(Unreadable::TooLarge) => (
            0,
            gettextrs::gettext("This file is too large to be a Breve settings file"),
        ),
        Err(Unreadable::Failed) => (0, gettextrs::gettext("Breve couldn't read the file")),
    }
}

fn ask_import(button: &gtk::Button) {
    let near = button.downgrade();
    crate::support::files::ask_open(
        parent_of(button).as_ref(),
        &gettextrs::gettext("Import Settings"),
        &crate::support::files::Kinds::any(),
        false,
        move |chosen| {
            let Some(file) = chosen.first().map(crate::support::files::Chosen::gio_file) else {
                return;
            };
            glib::spawn_future_local(async move {
                let read = crate::support::files::read_within(&file, SETTINGS_FILE_BUDGET).await;
                let (count, words) = import_words(read);
                let Some(near) = near.upgrade() else {
                    return;
                };
                if count == 0 {
                    crate::support::widgets::toast_near(&near, &words);
                    return;
                }
                apply_imported(&near, &words);
            });
        },
    );
}

/// Applies the imported appearance now and reopens Settings, as each row of the open window
/// holds the value it read at its start.
pub(super) fn apply_imported(near: &gtk::Button, words: &str) {
    crate::appearance::apply_all_live();
    if let Some(window) = parent_of(near) {
        window.close();
    }
    if let Some(app) = gio::Application::default() {
        app.activate_action("preferences-page", Some(&"diagnostics".to_variant()));
    }
    if let Some(prefs) = crate::support::one_window::find::<super::Preferences>("settings") {
        crate::support::widgets::toast_near(&prefs, words);
    } else {
        tracing::debug!("no Settings window after an import");
    }
}

#[cfg(test)]
mod tests {
    use crate::support::files::Unreadable;

    #[test]
    fn unreadable_settings_file_imports_nothing() {
        let (count, large) = super::import_words(Err(Unreadable::TooLarge));
        assert_eq!(count, 0);
        let (count, failed) = super::import_words(Err(Unreadable::Failed));
        assert_eq!(count, 0);
        assert_ne!(large, failed);
        let (count, _) = super::import_words(Ok(b"not json".to_vec()));
        assert_eq!(count, 0);
    }
}
