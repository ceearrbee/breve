//! Installed fonts, and the emoji fonts among them. An emoji font the system lacks draws nothing.
//! The text font is a chooser family or an old named stack (see [`super::sheets::font_css`]).

use gtk::prelude::*;

/// `"Cantarell 11"` gives `"Cantarell"`. The result is empty if Pango finds no family.
pub(crate) fn family_of(font_name: &str) -> String {
    gtk::pango::FontDescription::from_string(font_name)
        .family()
        .map(|family| family.to_string())
        .unwrap_or_default()
}

/// Family the font chooser shows for the stored `family`. The platform default shows `system`
/// (the desktop family), and an old stack shows the font or generic family it stands for.
pub(crate) fn shown_family(family: &str, system: &str) -> String {
    match family {
        "" | "system" => system.to_owned(),
        "atkinson" => "Atkinson Hyperlegible".to_owned(),
        "sans" => "Sans".to_owned(),
        "serif" => "Serif".to_owned(),
        "mono" => "Monospace".to_owned(),
        other => other.to_owned(),
    }
}

/// Emoji family the chooser shows for the stored `family`, from the `installed` emoji fonts. The
/// system choice shows the font fontconfig picks on most desktops, if it is installed.
pub(crate) fn shown_emoji_family(family: &str, installed: &[String]) -> Option<String> {
    if !family.is_empty() {
        return Some(family.to_owned());
    }
    installed
        .iter()
        .find(|name| name.as_str() == "Noto Color Emoji")
        .or_else(|| installed.first())
        .cloned()
}

/// Matches by name: Pango reports no emoji flag, and every common emoji font says "emoji".
pub(crate) fn is_emoji_family(name: &str) -> bool {
    name.to_lowercase().contains("emoji")
}

fn emoji_families(names: impl Iterator<Item = String>) -> Vec<String> {
    let mut found: Vec<String> = names.filter(|name| is_emoji_family(name)).collect();
    found.sort_unstable();
    found.dedup();
    found
}

pub(crate) fn installed_emoji_families(widget: &impl IsA<gtk::Widget>) -> Vec<String> {
    let Some(map) = widget.as_ref().pango_context().font_map() else {
        return Vec::new();
    };
    emoji_families(
        map.list_families()
            .iter()
            .map(|family| family.name().to_string()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_name_gives_its_family() {
        assert_eq!(family_of("Cantarell 11"), "Cantarell");
        assert_eq!(family_of("Noto Color Emoji Bold 12"), "Noto Color Emoji");
        assert_eq!(family_of(""), "");
    }

    #[test]
    fn chooser_shows_family_per_value() {
        assert_eq!(shown_family("system", "Cantarell"), "Cantarell");
        assert_eq!(shown_family("", "Inter"), "Inter");
        assert_eq!(
            shown_family("atkinson", "Cantarell"),
            "Atkinson Hyperlegible"
        );
        assert_eq!(shown_family("mono", "Cantarell"), "Monospace");
        assert_eq!(shown_family("Fira Sans", "Cantarell"), "Fira Sans");
    }

    #[test]
    fn emoji_chooser_shows_stored_family() {
        let installed = ["Twemoji".to_owned(), "Noto Color Emoji".to_owned()];
        assert_eq!(
            shown_emoji_family("Twemoji", &installed).as_deref(),
            Some("Twemoji")
        );
        assert_eq!(
            shown_emoji_family("", &installed).as_deref(),
            Some("Noto Color Emoji")
        );
        assert_eq!(
            shown_emoji_family("", &installed[..1]).as_deref(),
            Some("Twemoji")
        );
        assert_eq!(shown_emoji_family("", &[]), None);
    }

    #[test]
    fn emoji_font_detected_by_name() {
        assert!(is_emoji_family("Noto Color Emoji"));
        assert!(is_emoji_family("twemoji EMOJI"));
        assert!(!is_emoji_family("Cantarell"));
    }

    #[test]
    fn only_emoji_faces_offered() {
        let installed = [
            "Cantarell",
            "Noto Color Emoji",
            "DejaVu Sans",
            "Twemoji",
            "noto color emoji",
            "Noto Color Emoji",
        ];
        let found = emoji_families(installed.iter().map(|name| (*name).to_owned()));
        assert_eq!(
            found,
            vec![
                "Noto Color Emoji".to_owned(),
                "Twemoji".to_owned(),
                "noto color emoji".to_owned(),
            ],
            "emoji faces, deduped"
        );
        assert!(emoji_families(["Cantarell".to_owned()].into_iter()).is_empty());
    }
}
