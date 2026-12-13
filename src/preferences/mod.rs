//! App-wide preferences as a dedicated top-level window.

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::Client;

mod account_pages;
pub(crate) use account_pages::close_signed_in;
#[cfg(test)]
mod account_tests;
mod advanced_rows;
mod close_action;
mod font_rows;
mod gif_key;
mod homeserver_row;
mod imp;
mod keyring_row;
mod layout_page;
mod listings;
mod mapping;
mod media_rows;
mod notify_check;
mod notify_layout;
mod notify_rules;
mod page_previews;
mod performance_row;
pub(crate) mod preview;
mod proxy_rows;
mod row_setup;
mod search;
mod server_rules;
mod settings_file;

glib::wrapper! {
    pub struct Preferences(ObjectSubclass<imp::Preferences>)
        @extends adw::Window, gtk::Window, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget,
            gtk::Native, gtk::Root, gtk::ShortcutManager;
}

impl Default for Preferences {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl Preferences {
    // Copies the app version, the system and the end of the log to the clipboard. The log holds no
    // message content or secrets.
    fn copy_diagnostics(&self) {
        let memory = crate::support::metrics::diagnostics_line();
        let text = crate::support::runtime::spawn_blocking_tokio(move || {
            crate::logging::diagnostics::report(&memory, crate::logging::log_file_path().as_deref())
        });
        crate::support::widgets::when_ready(self, text, move |window, text| {
            let Ok(text) = text else {
                return;
            };
            window.clipboard().set_text(&text);
            window.toast(&gettextrs::gettext("Diagnostics copied to clipboard"));
        });
    }

    pub(crate) fn toast(&self, text: &str) {
        self.imp()
            .toasts
            .add_toast(crate::support::widgets::plain_toast(text));
    }

    /// Shows the settings window over `parent`. It isn't modal, which keeps the app visible and
    /// applies changes live.
    pub(crate) fn present_for(&self, parent: &impl IsA<gtk::Window>) {
        self.set_transient_for(Some(parent));
        self.set_modal(false);
        // The `app.*` actions of the Account and Security rows resolve only in an application
        // window. The application hook also fits the window on screen.
        crate::support::platform::join_application(self, Some(parent.as_ref()));
        self.present();
    }

    pub(crate) fn show_page(&self, name: &str) {
        let imp = self.imp();
        let index = crate::dialogs::sidebar_window::page_index(&imp.stack, name);
        if let Some(row) = index.and_then(|index| imp.sidebar_list.row_at_index(index)) {
            imp.sidebar_list.select_row(Some(&row));
        }
    }

    pub(crate) fn has_client(&self) -> bool {
        self.imp().client.borrow().is_some()
    }

    pub(crate) fn has_session_of(&self, client: &Client) -> bool {
        self.imp().client.borrow().as_ref().is_some_and(|held| {
            held.user_id() == client.user_id() && held.device_id() == client.device_id()
        })
    }

    pub(crate) fn set_client(&self, client: Client) {
        self.add_homeserver_row(&client);
        self.imp().client.replace(Some(client.clone()));
        self.imp().show_account_pages(client);
        self.show_session_groups(true);
        self.refresh_keywords();
        self.connect_notify_rules();
        self.refresh_notify_rules();
        self.connect_media_rows();
    }

    // Groups that read or write the account (server rules and keywords).
    fn show_session_groups(&self, shown: bool) {
        let imp = self.imp();
        imp.server_rules_group.set_visible(shown);
        imp.keywords_group.set_visible(shown);
    }

    fn client(&self) -> Option<Client> {
        self.imp().client.borrow().clone()
    }

    fn refresh_keywords(&self) {
        let Some(client) = self.client() else {
            return;
        };
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::keywords(&client).await },
            move |prefs, keywords| {
                prefs.populate_keywords(keywords);
            },
        );
    }

    fn populate_keywords(&self, keywords: Vec<String>) {
        let imp = self.imp();
        // Take the rows first, as a removal is a GTK call and no borrow can span it.
        let old: Vec<_> = imp.keyword_rows.borrow_mut().drain(..).collect();
        for row in old {
            imp.keywords_group.remove(&row);
        }
        for keyword in keywords {
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(&keyword))
                .build();
            let remove = gtk::Button::from_icon_name("user-trash-symbolic");
            remove.set_valign(gtk::Align::Center);
            remove.add_css_class("flat");
            crate::support::widgets::name_control(&remove, &gettextrs::gettext("Remove keyword"));
            remove.connect_clicked(glib::clone!(
                #[weak(rename_to = prefs)]
                self,
                #[strong]
                keyword,
                move |_| prefs.remove_keyword(&keyword)
            ));
            row.add_suffix(&remove);
            imp.keywords_group.add(&row);
            imp.keyword_rows.borrow_mut().push(row);
        }
    }

    fn add_keyword_from_entry(&self) {
        let entry = &self.imp().keyword_entry;
        let keyword = entry.text().trim().to_owned();
        if keyword.is_empty() {
            return;
        }
        entry.set_text("");
        self.mutate_keyword(keyword, true);
    }

    fn remove_keyword(&self, keyword: &str) {
        self.mutate_keyword(keyword.to_owned(), false);
    }

    fn mutate_keyword(&self, keyword: String, add: bool) {
        let Some(client) = self.client() else {
            return;
        };
        let stamp = self.imp().keyword_generation.bump();
        let typed = add.then(|| keyword.clone());
        crate::support::widgets::on_tokio_ok(
            self,
            async move {
                if add {
                    crate::matrix::add_keyword(&client, keyword).await
                } else {
                    crate::matrix::remove_keyword(&client, keyword).await
                }
            },
            move |prefs, result| match result {
                Ok(keywords) => {
                    if prefs.imp().keyword_generation.is_current(stamp) {
                        prefs.populate_keywords(keywords);
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "failed to update keyword");
                    // The keyword that wasn't sent goes back to the field for another try.
                    let entry = &prefs.imp().keyword_entry;
                    if let Some(typed) = typed.filter(|_| entry.text().is_empty()) {
                        entry.set_text(&typed);
                    }
                    prefs.toast(&gettextrs::gettext(
                        "Breve can't change the keywords. Try again.",
                    ));
                    prefs.refresh_keywords();
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_builds_its_template() {
        skip_without_gtk!();
        let prefs = Preferences::default();
        assert_eq!(
            prefs.imp().show_room_names_row.title(),
            "Show room names in links"
        );
    }

    // An emoji font has no letters. Its button writes its name in the text font, and the text-font
    // button previews its font.
    #[test]
    fn emoji_font_skips_preview() {
        skip_without_gtk!();
        let prefs = Preferences::default();
        assert!(!prefs.imp().emoji_font_button.uses_font());
        assert!(prefs.imp().font_button.uses_font());
    }

    // A home path can contain `&` or `<`, so the log-file row must not use markup.
    #[test]
    fn log_path_is_text() {
        skip_without_gtk!();
        let prefs = Preferences::default();
        assert!(!prefs.imp().logs_row.uses_markup());
    }

    #[test]
    fn text_size_offers_platform_range() {
        skip_without_gtk!();
        let prefs = Preferences::default();
        let imp = prefs.imp();
        let adjustment = imp.text_scale_row.adjustment();
        assert!((adjustment.lower() - crate::appearance::MIN_SCALE * 100.0).abs() < f64::EPSILON);
        assert!((adjustment.upper() - crate::appearance::MAX_SCALE * 100.0).abs() < f64::EPSILON);
        let presets = imp
            .text_scale_presets_button
            .menu_model()
            .expect("the sizes")
            .n_items();
        let within = super::mapping::presets_within(crate::appearance::MAX_SCALE * 100.0);
        assert_eq!(usize::try_from(presets).unwrap(), within);
    }

    #[test]
    fn media_rows_seed_from_settings() {
        use crate::settings::{ANIMATION_AUTOPLAY, ANIMATION_HOVER, IMAGE_REACTIONS_ENABLED};

        skip_without_gtk!();
        // The switches start off, so a stored true value shows that the rows read it.
        for key in [ANIMATION_AUTOPLAY, ANIMATION_HOVER, IMAGE_REACTIONS_ENABLED] {
            key.set(true);
        }
        let prefs = Preferences::default();
        let imp = prefs.imp();
        let seeded = [
            imp.animation_autoplay_row.is_active(),
            imp.animation_hover_row.is_active(),
            imp.image_reactions_row.is_active(),
        ];
        for key in [ANIMATION_AUTOPLAY, ANIMATION_HOVER, IMAGE_REACTIONS_ENABLED] {
            key.set(false);
        }
        assert_eq!(seeded, [true; 3]);
    }

    #[test]
    fn settings_opens_on_appearance() {
        skip_without_gtk!();
        let prefs = Preferences::default();
        let imp = prefs.imp();
        assert_eq!(
            imp.stack.visible_child_name().as_deref(),
            Some("appearance")
        );
        assert_eq!(imp.content_page.title(), "Appearance");
    }

    #[test]
    fn sidebar_lists_every_stack_page() {
        skip_without_gtk!();
        let prefs = Preferences::default();
        let imp = prefs.imp();
        let pages = crate::dialogs::sidebar_window::visible_pages(&imp.stack).len();
        assert_eq!(pages, 7);
        let pages = u32::try_from(pages).unwrap_or(0);

        let mut rows = 0;
        let mut next = imp.sidebar_list.first_child();
        while let Some(row) = next {
            next = row.next_sibling();
            rows += 1;
        }
        assert_eq!(rows, pages);

        let last = imp
            .sidebar_list
            .row_at_index(i32::try_from(pages).unwrap_or(0) - 1)
            .expect("last row");
        imp.sidebar_list.select_row(Some(&last));
        assert_eq!(imp.content_page.title(), "Advanced");
    }
}
