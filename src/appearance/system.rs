//! Maps the stored color scheme to libadwaita's. A scheme the user chose overrides the system's.
//! libadwaita reads the system's scheme and accent itself, through the portal.

use crate::settings::ColorScheme;

/// Following the system returns `Default`, which makes libadwaita follow the system.
pub(crate) fn scheme(stored: ColorScheme) -> adw::ColorScheme {
    match stored {
        ColorScheme::Light => adw::ColorScheme::ForceLight,
        ColorScheme::Dark => adw::ColorScheme::ForceDark,
        ColorScheme::System => adw::ColorScheme::Default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chosen_scheme_overrides_system() {
        assert_eq!(scheme(ColorScheme::Light), adw::ColorScheme::ForceLight);
        assert_eq!(scheme(ColorScheme::Dark), adw::ColorScheme::ForceDark);
    }

    // A stored string that no Breve build writes also follows the system.
    #[test]
    fn system_and_unknown_map_to_default() {
        use crate::settings::StoredChoice as _;
        assert_eq!(scheme(ColorScheme::System), adw::ColorScheme::Default);
        for stored in ["system", "", "sepia"] {
            let choice = ColorScheme::parse(stored).unwrap_or_default();
            assert_eq!(scheme(choice), adw::ColorScheme::Default, "{stored}");
        }
    }
}
