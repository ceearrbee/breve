//! GIF search through KLIPY or GIPHY (see [`provider`]). A chosen GIF is downloaded and sent as a
//! normal `m.image`. API keys are never committed. [`key`] and [`baked`] say where they come from.

mod baked;
mod giphy;
pub(crate) mod key;
mod klipy;
pub(crate) mod provider;
pub(crate) mod saved;
#[cfg(test)]
mod seal;

pub(crate) use key::api_key;
use provider::Provider;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Gif {
    /// The provider's own id, which a GIPHY saved list keeps. Blank for KLIPY.
    pub id: String,
    pub title: String,
    pub preview_url: String,
    pub full_url: String,
    /// Who made it, which the GIPHY terms ask the grid to show.
    pub creator: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyCheck {
    Works,
    Refused,
    NoAnswer,
}

// The result for an HTTP status, or for no response. A rejected request means the key was
// rejected. A rate limit or a server error gives no answer.
fn key_check_of(status: Option<u16>) -> KeyCheck {
    match status {
        Some(200..=299) => KeyCheck::Works,
        Some(429 | 500..) | None => KeyCheck::NoAnswer,
        Some(_) => KeyCheck::Refused,
    }
}

pub(crate) fn active() -> &'static Provider {
    provider::active_id(&crate::settings::GIF_PROVIDER.get(), |p| {
        api_key(p).is_some()
    })
}

/// Searches `provider` for `query`, or for the trending GIFs if blank. The key goes in the request
/// and is never logged. The system's language and country go along for regional results.
pub(crate) async fn search(
    provider: &Provider,
    key: &str,
    query: &str,
) -> Result<Vec<Gif>, String> {
    let (language, country) = locale_parts(&glib::language_names());
    match provider.kind {
        provider::Kind::Giphy => giphy::search(key, query, language.as_deref()).await,
        provider::Kind::Klipy => klipy::search(key, query, country.as_deref()).await,
    }
}

pub(crate) fn has_consent(provider: &Provider) -> bool {
    consented(
        &crate::settings::gif_consents(),
        crate::settings::GIF_CONSENT.get(),
        provider.id,
    )
}

pub(crate) fn give_consent(provider: &Provider) {
    crate::settings::add_gif_consent(provider.id);
}

// Whether the consents in `list` include the provider `id`. The older `legacy` switch
// counts as consent to KLIPY, and nothing is written on first start.
fn consented(list: &[String], legacy: bool, id: &str) -> bool {
    list.iter().any(|kept| kept == id) || (legacy && id == provider::KLIPY.id)
}

pub(crate) use giphy::by_ids as giphy_gifs;

const UPLOAD_NAME_MAX: usize = 80;

/// The file name stem for uploading `gif`: its title without path separators, control
/// characters or hidden characters, or `None` for a blank title.
pub(crate) fn upload_name(gif: &Gif) -> Option<String> {
    let dashed: String = gif
        .title
        .trim()
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\') || c.is_control() {
                '-'
            } else {
                c
            }
        })
        .collect();
    // Cut after cleaning, so a hidden character then takes no space.
    let stem: String = crate::support::chars::visible(&dashed)
        .chars()
        .take(UPLOAD_NAME_MAX)
        .collect();
    let stem = stem.trim();
    (!stem.is_empty()).then(|| stem.to_owned())
}

pub(crate) async fn check_key(provider: &Provider, key: &str) -> KeyCheck {
    match provider.id {
        "giphy" => giphy::check_key(key).await,
        _ => klipy::check_key(key).await,
    }
}

/// The language (ISO 639-1) and country (ISO 3166-1, lower case) of the first locale name with a
/// language, such as `en_US.UTF-8`. `C` and `POSIX` give neither.
pub(crate) fn locale_parts(names: &[impl AsRef<str>]) -> (Option<String>, Option<String>) {
    let two_letters = |part: &str| {
        (part.len() == 2 && part.bytes().all(|b| b.is_ascii_alphabetic()))
            .then(|| part.to_ascii_lowercase())
    };
    names
        .iter()
        .find_map(|name| {
            let base = name.as_ref().split(['.', '@']).next()?;
            let mut parts = base.split('_');
            let language = two_letters(parts.next()?)?;
            Some((Some(language), parts.next().and_then(two_letters)))
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_reports_key_check() {
        assert_eq!(key_check_of(Some(200)), KeyCheck::Works);
        assert_eq!(key_check_of(Some(401)), KeyCheck::Refused);
        assert_eq!(key_check_of(Some(403)), KeyCheck::Refused);
        assert_eq!(key_check_of(Some(404)), KeyCheck::Refused);
        assert_eq!(key_check_of(Some(429)), KeyCheck::NoAnswer);
        assert_eq!(key_check_of(Some(503)), KeyCheck::NoAnswer);
        assert_eq!(key_check_of(None), KeyCheck::NoAnswer);
    }

    #[test]
    fn consent_is_per_provider() {
        let list = ["giphy".to_owned()];
        assert!(consented(&list, false, "giphy"));
        assert!(!consented(&list, false, "klipy"));
        assert!(consented(&[], true, "klipy"));
        assert!(!consented(&[], true, "giphy"));
        assert!(!consented(&[], false, "klipy"));
    }

    #[test]
    fn upload_name_no_hidden_chars() {
        let gif = |title: &str| Gif {
            id: String::new(),
            title: title.to_owned(),
            preview_url: String::new(),
            full_url: String::new(),
            creator: None,
        };
        assert_eq!(
            upload_name(&gif("Dog\u{202E}fig.exe\u{200B}")).as_deref(),
            Some("Dogfig.exe")
        );
        assert_eq!(upload_name(&gif("\u{200B}\u{202E}")), None);
        assert_eq!(upload_name(&gif("\u{3164}")), None);
    }

    #[test]
    fn upload_is_named_from_title() {
        let gif = |title: &str| Gif {
            id: String::new(),
            title: title.to_owned(),
            preview_url: String::new(),
            full_url: String::new(),
            creator: None,
        };
        assert_eq!(
            upload_name(&gif(" Happy Dog GIF by Some Studio ")).as_deref(),
            Some("Happy Dog GIF by Some Studio")
        );
        assert_eq!(
            upload_name(&gif("AC/DC\\..\tx")).as_deref(),
            Some("AC-DC-..-x")
        );
        assert_eq!(
            upload_name(&gif(&"x".repeat(200))).map(|n| n.len()),
            Some(80)
        );
        assert_eq!(upload_name(&gif("  ")), None);
    }

    #[test]
    fn locale_gives_language_and_country() {
        let parts = |names: &[&str]| locale_parts(names);
        let both = (Some("en".to_owned()), Some("us".to_owned()));
        assert_eq!(parts(&["en_US.UTF-8", "en_US", "en", "C"]), both);
        assert_eq!(
            parts(&["sr_RS@latin"]),
            (Some("sr".to_owned()), Some("rs".to_owned()))
        );
        assert_eq!(parts(&["de.UTF-8", "C"]), (Some("de".to_owned()), None));
        assert_eq!(
            parts(&["C", "fr_CA"]),
            (Some("fr".to_owned()), Some("ca".to_owned()))
        );
        assert_eq!(parts(&["fil_PH"]), (None, None));
        assert_eq!(parts(&["C", "POSIX"]), (None, None));
        assert_eq!(parts(&[]), (None, None));
    }
}
