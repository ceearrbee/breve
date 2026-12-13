//! The wording set of this run, read once at start. Each set other than Matrix is its own gettext
//! domain, `breve-<set>`, in `WORDINGDIR/en/LC_MESSAGES`. GTK's strings keep the user's locale.

use std::path::PathBuf;
use std::sync::OnceLock;

use crate::config::{GETTEXT_PACKAGE, WORDINGDIR};
use crate::settings::{StoredChoice as _, Wording};

static ACTIVE: OnceLock<Wording> = OnceLock::new();

/// Matrix until [`apply`] has run, and wherever the catalog can't apply.
pub(crate) fn active() -> Wording {
    ACTIVE.get().copied().unwrap_or_default()
}

/// Whether an English catalog applies under the message locale `name`, as `setlocale` reports
/// it. Under `C` or `POSIX` gettext reads no catalog at all.
pub(crate) fn applies(name: &str) -> bool {
    name.split(['_', '.', '@']).next() == Some("en")
}

static MESSAGES_LOCALE: OnceLock<Option<String>> = OnceLock::new();

/// Records the message locale `setlocale` took from the environment, or `None` if it failed.
pub(crate) fn note_locale(messages: Option<String>) {
    let _ = MESSAGES_LOCALE.set(messages);
}

/// Whether a catalog applies. The message locale must be set and not C or POSIX, where gettext
/// ignores `LANGUAGE` and reads no catalog, and the first message language must be English.
pub(crate) fn catalog_applies(messages_locale: Option<&str>, first_language: Option<&str>) -> bool {
    let plain = |name: &str| name == "POSIX" || name.split('.').next() == Some("C");
    messages_locale.is_some_and(|name| !plain(name)) && first_language.is_some_and(applies)
}

/// Whether the wording setting can apply in this run. glib reads `LANGUAGE`, `LC_ALL`,
/// `LC_MESSAGES` and `LANG` in gettext's order.
pub(crate) fn available() -> bool {
    let languages = glib::language_names_with_category("LC_MESSAGES");
    let first = languages.first().map(glib::GString::as_str);
    match MESSAGES_LOCALE.get() {
        Some(messages) => catalog_applies(messages.as_deref(), first),
        // Tests and screenshots never set the locale, so the language alone decides.
        None => first.is_some_and(applies),
    }
}

/// Gettext domain of `set`; `None` for Matrix, the default domain.
pub(crate) fn domain(set: Wording) -> Option<String> {
    (set != Wording::Matrix).then(|| format!("{GETTEXT_PACKAGE}-{}", set.as_str()))
}

/// Switches the default domain to the stored set's catalog. Call once, after the profile and
/// the settings are ready and before the first translated string.
pub(crate) fn apply() {
    let set = crate::settings::wording();
    let Some(domain) = domain(set) else {
        let _ = ACTIVE.set(Wording::Matrix);
        return;
    };
    if !available() {
        tracing::info!("wording set applies only to English; Matrix words stay");
        let _ = ACTIVE.set(Wording::Matrix);
        return;
    }
    let dir = catalog_dir();
    if !dir.join(format!("en/LC_MESSAGES/{domain}.mo")).exists() {
        tracing::warn!(set = set.as_str(), "wording catalog missing");
        let _ = ACTIVE.set(Wording::Matrix);
        return;
    }
    let bound = gettextrs::bindtextdomain(domain.as_str(), dir)
        .and_then(|_| gettextrs::textdomain(domain.as_str()));
    match bound {
        Ok(_) => {
            let _ = ACTIVE.set(set);
        }
        Err(error) => {
            tracing::warn!(%error, "wording catalog failed to bind");
            let _ = gettextrs::textdomain(GETTEXT_PACKAGE);
            let _ = ACTIVE.set(Wording::Matrix);
        }
    }
}

// `WORDINGDIR`, or its copy under `APPDIR` in an `AppImage`.
fn catalog_dir() -> PathBuf {
    let absolute = PathBuf::from(WORDINGDIR);
    crate::installed_path(&absolute).unwrap_or(absolute)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_locale_takes_catalog() {
        assert!(applies("en_US.UTF-8"));
        assert!(applies("en_GB"));
        assert!(applies("en"));
        assert!(applies("en@shaw"));
    }

    #[test]
    fn c_or_foreign_locale_skipped() {
        assert!(!applies("C"));
        assert!(!applies("C.UTF-8"));
        assert!(!applies("POSIX"));
        assert!(!applies("de_DE.UTF-8"));
        assert!(!applies("eng"));
        assert!(!applies(""));
    }

    #[test]
    fn catalog_applies_only_with_locale() {
        let us = Some("en_US.UTF-8");
        assert!(catalog_applies(us, Some("en_US.UTF-8")));
        assert!(catalog_applies(Some("de_DE.UTF-8"), Some("en")));
        assert!(!catalog_applies(None, Some("en_US.UTF-8")));
        assert!(!catalog_applies(us, Some("de_DE.UTF-8")));
        assert!(!catalog_applies(us, None));
    }

    #[test]
    fn c_locale_ignores_language() {
        assert!(!catalog_applies(Some("C"), Some("en_US")));
        assert!(!catalog_applies(Some("C.UTF-8"), Some("en_US")));
        assert!(!catalog_applies(Some("POSIX"), Some("en")));
    }

    #[test]
    fn non_matrix_sets_have_domains() {
        assert_eq!(domain(Wording::Matrix), None);
        assert_eq!(domain(Wording::Discord).as_deref(), Some("breve-discord"));
        assert_eq!(domain(Wording::Slack).as_deref(), Some("breve-slack"));
        assert_eq!(domain(Wording::Classic).as_deref(), Some("breve-classic"));
    }

    #[test]
    fn set_is_matrix_before_start() {
        assert_eq!(active(), Wording::Matrix);
    }
}
