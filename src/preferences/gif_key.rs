//! GIF search rows of the Privacy page.
//! One set of key rows follows the provider row.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gettextrs::gettext;

use crate::gif::provider::{Provider, GIPHY, PROVIDERS};
use crate::gif::KeyCheck;

impl super::imp::Preferences {
    pub(super) fn connect_gif_key_rows(&self) {
        let obj = self.obj();
        let model = gtk::StringList::new(&[]);
        for provider in PROVIDERS {
            model.append(provider.name);
        }
        self.gif_provider_row.set_model(Some(&model));
        let active = crate::gif::active();
        let index = PROVIDERS
            .iter()
            .position(|p| p.id == active.id)
            .unwrap_or(0);
        self.gif_provider_row
            .set_selected(u32::try_from(index).unwrap_or(0));
        obj.show_gif_provider(index);
        // A provider is written only when the user picks one, and `auto` stays until then.
        self.gif_provider_row
            .connect_selected_notify(weak!(obj, move |row| obj
                .switch_gif_provider(row.selected() as usize)));
        self.gif_key_row
            .connect_apply(weak!(obj, move |row| obj.save_gif_key(&row.text())));
        self.gif_key_test_button
            .connect_clicked(weak!(obj, move |_| obj.test_gif_key()));
        self.gif_key_get_row
            .connect_activated(weak!(obj, move |row| crate::support::uri::open_from(
                row,
                obj.gif_provider().keys_url
            )));
        // Save a typed key that was never applied before the window closes.
        obj.connect_close_request(|prefs| {
            if let Some(key) = prefs.unsaved_gif_key() {
                prefs.save_gif_key(&key);
            }
            glib::Propagation::Proceed
        });
    }
}

// Key to write for `typed`, or `None` when the field still holds `seed` or the kept key (no edit).
// A blank field that held a key deletes it.
fn key_to_keep(typed: &str, seed: &str, kept: Option<&str>) -> Option<String> {
    let typed = typed.trim();
    let edited = typed != seed.trim() && typed != kept.unwrap_or_default().trim();
    edited.then(|| typed.to_owned())
}

// Typed key to save after a passing test, only if it is the key that was tested.
fn tested_key_to_save(unsaved: Option<String>, tested: &str) -> Option<String> {
    unsaved.filter(|key| !key.is_empty() && key == tested)
}

struct RowTexts {
    key_title: String,
    test_subtitle: String,
    get_subtitle: String,
}

// `baked` says this build has a key for the provider.
fn row_texts(provider: &Provider, baked: bool) -> RowTexts {
    let name = |text: String| text.replace("{provider}", provider.name);
    let steps = if provider.id == GIPHY.id {
        gettext("Sign in to the GIPHY developer dashboard, create an API app, and copy its key")
    } else {
        gettext(
            "Sign in to the KLIPY partner panel, add a platform, and create a key. Keep \
             ads turned off for the key",
        )
    };
    let get_subtitle = if baked {
        format!(
            "{} {steps}",
            name(gettext(
                "This build has a {provider} key. A key you add replaces it."
            ))
        )
    } else {
        steps
    };
    RowTexts {
        key_title: name(gettext("{provider} API key")),
        test_subtitle: name(gettext(
            "Send one request to {provider} with the key. No search terms are sent",
        )),
        get_subtitle,
    }
}

impl super::Preferences {
    fn gif_provider(&self) -> &'static Provider {
        PROVIDERS
            .get(self.imp().gif_provider_shown.get())
            .copied()
            .unwrap_or(PROVIDERS[0])
    }

    fn show_gif_provider(&self, index: usize) {
        let imp = self.imp();
        imp.gif_provider_shown.set(index);
        let provider = self.gif_provider();
        let texts = row_texts(provider, crate::gif::key::baked(provider));
        imp.gif_key_row.set_title(&texts.key_title);
        imp.gif_key_test_row.set_subtitle(&texts.test_subtitle);
        imp.gif_key_get_row.set_subtitle(&texts.get_subtitle);
        // The saved key shows masked. A key from the environment, a file or the build isn't the one
        // to edit here.
        let seed = crate::gif::key::stored(provider).unwrap_or_default();
        imp.gif_key_row.set_text(&seed);
        imp.gif_key_seed.replace(seed);
    }

    // Shows the provider at `index` and makes it the one in use. Saves a key typed for the
    // previous provider first.
    fn switch_gif_provider(&self, index: usize) {
        if index == self.imp().gif_provider_shown.get() {
            return;
        }
        if let Some(key) = self.unsaved_gif_key() {
            self.save_gif_key(&key);
        }
        self.show_gif_provider(index);
        crate::settings::GIF_PROVIDER.set(self.gif_provider().id);
    }

    fn unsaved_gif_key(&self) -> Option<String> {
        let imp = self.imp();
        key_to_keep(
            &imp.gif_key_row.text(),
            &imp.gif_key_seed.borrow(),
            crate::gif::key::stored(self.gif_provider()).as_deref(),
        )
    }

    // A blank `key` deletes the kept key.
    fn save_gif_key(&self, key: &str) {
        let key = key.trim().to_owned();
        let deleted = key.is_empty();
        let provider = self.gif_provider();
        let applied = key.clone();
        let hold = crate::support::quit::hold();
        let work = async move {
            let saved = crate::support::runtime::spawn_tokio_try(async move {
                crate::gif::key::save(provider, &key).await
            })
            .await;
            drop(hold);
            saved
        };
        crate::support::widgets::when_ready(self, work, move |prefs, result| {
            if result.is_ok() {
                prefs.note_applied_gif_key(provider, &applied);
            }
            let message = match result {
                Ok(()) if deleted => gettext("Key deleted"),
                Ok(()) => gettext("Key saved"),
                Err(error) => {
                    tracing::warn!(%error, "failed to save GIF key");
                    gettext("Couldn't save the key")
                }
            };
            prefs
                .imp()
                .toasts
                .add_toast(crate::support::widgets::plain_toast(&message));
        });
    }

    // Asks the shown provider once with the key in the field, or the key in use when it is empty.
    fn test_gif_key(&self) {
        let imp = self.imp();
        let provider = self.gif_provider();
        let typed = imp.gif_key_row.text().trim().to_owned();
        let Some(key) = Some(typed)
            .filter(|key| !key.is_empty())
            .or_else(|| crate::gif::api_key(provider))
        else {
            imp.gif_key_test_row
                .set_subtitle(&gettext("Enter a key first"));
            return;
        };
        imp.gif_key_test_button.set_sensitive(false);
        imp.gif_key_test_row
            .set_subtitle(&gettext("Testing the key…"));
        let tested = key.clone();
        let work = crate::support::runtime::spawn_tokio(async move {
            crate::gif::check_key(provider, &key).await
        });
        crate::support::widgets::when_ready(self, work, move |prefs, check| {
            prefs.show_key_check(provider, &tested, check.unwrap_or(KeyCheck::NoAnswer));
        });
    }

    // A result for a provider the rows no longer show changes no text.
    fn show_key_check(&self, provider: &'static Provider, tested: &str, check: KeyCheck) {
        let imp = self.imp();
        imp.gif_key_test_button.set_sensitive(true);
        if self.gif_provider().id != provider.id {
            return;
        }
        imp.gif_key_test_row
            .set_subtitle(&key_check_words(provider, check));
        if check == KeyCheck::Works {
            if let Some(key) = tested_key_to_save(self.unsaved_gif_key(), tested) {
                self.save_gif_key(&key);
            }
        }
    }

    // Records a keyring-stored key as the field's seed if the rows still show `provider`.
    fn note_applied_gif_key(&self, provider: &'static Provider, key: &str) {
        if self.gif_provider().id == provider.id {
            self.imp().gif_key_seed.replace(key.to_owned());
        }
    }
}

fn key_check_words(provider: &Provider, check: KeyCheck) -> String {
    match check {
        KeyCheck::Works => gettext("API key is valid"),
        KeyCheck::Refused => gettext("{provider} rejected the key. Check it, or create a new one"),
        KeyCheck::NoAnswer => gettext("{provider} didn't answer. Try again in a moment"),
    }
    .replace("{provider}", provider.name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gif::provider::KLIPY;

    #[test]
    fn key_checks_have_unique_text() {
        let words = [KeyCheck::Works, KeyCheck::Refused, KeyCheck::NoAnswer]
            .map(|check| key_check_words(&GIPHY, check));
        assert_ne!(words[0], words[1]);
        assert_ne!(words[1], words[2]);
        assert_ne!(words[0], words[2]);
        assert!(words[1].starts_with("GIPHY"));
    }

    #[test]
    fn providers_have_unique_row_text() {
        let klipy = row_texts(&KLIPY, false);
        let giphy = row_texts(&GIPHY, false);
        assert_eq!(klipy.key_title, "KLIPY API key");
        assert_eq!(giphy.key_title, "GIPHY API key");
        assert_ne!(klipy.test_subtitle, giphy.test_subtitle);
        assert_ne!(klipy.get_subtitle, giphy.get_subtitle);
        assert!(klipy.get_subtitle.contains("ads"), "keep the ads off");
        let baked = row_texts(&GIPHY, true);
        assert!(baked
            .get_subtitle
            .starts_with("This build has a GIPHY key."));
        assert!(baked.get_subtitle.ends_with(&giphy.get_subtitle));
    }

    #[test]
    fn settings_open_named_page() {
        skip_without_gtk!();
        let prefs = crate::preferences::Preferences::default();
        prefs.show_page("privacy");
        let imp = prefs.imp();
        assert_eq!(imp.stack.visible_child_name().as_deref(), Some("privacy"));
    }

    #[test]
    fn only_changed_key_kept() {
        assert_eq!(key_to_keep("abc", "", None).as_deref(), Some("abc"));
        assert_eq!(
            key_to_keep(" abc\n", "old", Some("old")).as_deref(),
            Some("abc")
        );
        assert_eq!(key_to_keep("abc ", "abc", Some("abc")), None);
        assert_eq!(key_to_keep("", "abc", Some("abc")).as_deref(), Some(""));
        assert_eq!(key_to_keep("  ", "", None), None);
    }

    // The keyring can answer after the window opens with an empty field. A field that was never
    // touched then deletes nothing.
    #[test]
    fn late_key_is_not_deleted() {
        assert_eq!(key_to_keep("", "", Some("late-key")), None);
        assert_eq!(
            key_to_keep("typed", "", Some("late-key")).as_deref(),
            Some("typed")
        );
        assert_eq!(key_to_keep("late-key", "", Some("late-key")), None);
    }

    #[test]
    fn typed_key_waits_for_close() {
        skip_without_gtk!();
        let prefs = crate::preferences::Preferences::default();
        let kept = crate::gif::key::stored(prefs.gif_provider());
        assert_eq!(prefs.unsaved_gif_key(), None);
        prefs.imp().gif_key_row.set_text("typed-key");
        let expected = (kept.as_deref() != Some("typed-key")).then(|| "typed-key".to_owned());
        assert_eq!(prefs.unsaved_gif_key(), expected);
    }

    #[test]
    fn applied_key_becomes_seed() {
        skip_without_gtk!();
        let prefs = crate::preferences::Preferences::default();
        prefs.imp().gif_key_seed.replace("A".to_owned());
        prefs.note_applied_gif_key(prefs.gif_provider(), "B");
        prefs.imp().gif_key_row.set_text("A");
        let kept = crate::gif::key::stored(prefs.gif_provider());
        let expected = (kept.as_deref() != Some("A")).then(|| "A".to_owned());
        assert_eq!(prefs.unsaved_gif_key(), expected);
    }

    #[test]
    fn late_test_ignores_other_provider() {
        skip_without_gtk!();
        let prefs = crate::preferences::Preferences::default();
        prefs.show_gif_provider(1);
        let imp = prefs.imp();
        imp.gif_key_test_button.set_sensitive(false);
        let before = imp.gif_key_test_row.subtitle();
        prefs.show_key_check(&KLIPY, "k", KeyCheck::Works);
        assert_eq!(imp.gif_key_test_row.subtitle(), before);
        assert!(imp.gif_key_test_button.is_sensitive());
    }

    #[test]
    fn only_tested_key_is_saved() {
        assert_eq!(tested_key_to_save(Some("new".to_owned()), "old"), None);
        assert_eq!(
            tested_key_to_save(Some("k".to_owned()), "k").as_deref(),
            Some("k")
        );
        assert_eq!(tested_key_to_save(None, "k"), None);
        assert_eq!(tested_key_to_save(Some(String::new()), ""), None);
    }

    #[test]
    fn combo_retitles_key_rows() {
        skip_without_gtk!();
        let prefs = crate::preferences::Preferences::default();
        let imp = prefs.imp();
        let model = imp.gif_provider_row.model().expect("a model");
        assert_eq!(model.n_items() as usize, PROVIDERS.len());
        prefs.show_gif_provider(0);
        assert_eq!(imp.gif_key_row.title(), "KLIPY API key");
        imp.gif_key_row.set_text("typed-for-klipy");
        prefs.show_gif_provider(1);
        assert_eq!(imp.gif_key_row.title(), "GIPHY API key");
        assert_eq!(prefs.gif_provider().id, GIPHY.id);
        let kept = crate::gif::key::stored(&GIPHY).unwrap_or_default();
        assert_eq!(imp.gif_key_row.text(), kept);
        assert!(imp.gif_key_get_row.is_activatable());
    }
}
