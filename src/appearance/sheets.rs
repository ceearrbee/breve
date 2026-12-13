//! Stylesheet for each appearance setting.

use crate::settings::Density;
use crate::support::i18n::N_;

/// Compact emits no table: the base stylesheet is already compact.
pub(super) fn density_css(density: Density) -> String {
    let table = gnome_density_css(density);
    format!("{table}{IRC_ROW_SPACING}{AUX_ROW_SPACING}")
}

// IRC style limits each row to 1px at every density. It loads in the density provider after the
// table. GTK sorts providers by priority before specificity.
const IRC_ROW_SPACING: &str = "\
.style-irc .message-row,\n\
.style-irc .message-row:not(.grouped) { padding-top: 1px; padding-bottom: 1px; }\n";

// Even gaps between timeline groups. A row without a message has no message padding, and a
// leader row under a break keeps a small gap. Loads last, in the provider named at IRC_ROW_SPACING.
const AUX_ROW_SPACING: &str = "\
.message-row.aux-row { padding-top: 0; padding-bottom: 0; }\n\
.message-row.has-gap:not(.grouped) { padding-top: calc(2px * var(--breve-scale, 1)); }\n";

fn gnome_density_css(density: Density) -> &'static str {
    match density {
        Density::Comfortable => {
            "\
.navigation-sidebar row { padding: calc(6px * var(--breve-scale, 1)) calc(8px * var(--breve-scale, 1)); }\n\
.navigation-sidebar.room-list > row { padding: 0; }\n\
.room-row-content { margin: calc(6px * var(--breve-scale, 1)) calc(8px * var(--breve-scale, 1)); }\n\
.message-row:not(.grouped) { padding-top: calc(18px * var(--breve-scale, 1)); }\n\
.message-row { padding-bottom: calc(3px * var(--breve-scale, 1)); }\n\
.identity-card { padding: calc(12px * var(--breve-scale, 1)) calc(8px * var(--breve-scale, 1)) calc(12px * var(--breve-scale, 1)) calc(14px * var(--breve-scale, 1)); }\n\
.search-bar { padding: calc(9px * var(--breve-scale, 1)) calc(8px * var(--breve-scale, 1)); }\n"
        }
        Density::Dense => {
            "\
.navigation-sidebar row { padding: calc(2px * var(--breve-scale, 1)) calc(6px * var(--breve-scale, 1)); }\n\
.navigation-sidebar.room-list > row { padding: 0; }\n\
.room-row-content { margin: calc(2px * var(--breve-scale, 1)) calc(6px * var(--breve-scale, 1)); }\n\
.message-row:not(.grouped) { padding-top: calc(6px * var(--breve-scale, 1)); }\n\
.message-row { padding-bottom: 1px; }\n\
.identity-card { padding: calc(6px * var(--breve-scale, 1)) calc(8px * var(--breve-scale, 1)) calc(6px * var(--breve-scale, 1)) calc(14px * var(--breve-scale, 1)); }\n\
.search-bar { padding: calc(3px * var(--breve-scale, 1)) calc(8px * var(--breve-scale, 1)); }\n"
        }
        Density::Compact => "",
    }
}

/// Dark-mode CSS, empty in light mode: the dark palette of each skin, then the staging sheet that
/// flattens bevels and gloss. A skin with its own dark palette gets no staging. High contrast keeps
/// only the ink and dim level. Every dark palette loads: a room can have its own skin.
pub(super) fn dark_css(skin: &str, is_dark: bool, high_contrast: bool) -> String {
    // Lighter ink, as libadwaita derives it, and a lower dim level.
    const INK: &str = "@define-color breve_ink oklab(from @breve_fill max(l, 0.85) a b);\n\
                       @define-color breve_ink_fg RGB(0 0 6 / 85%);\n\
                       :root { --dim-opacity: 62%; }\n";
    match (is_dark, high_contrast) {
        (false, _) => String::new(),
        (true, true) => INK.to_owned(),
        (true, false) => {
            let palettes: String = SKIN_DARK.iter().map(|(_, css)| *css).collect();
            let staging = if SKIN_DARK.iter().any(|(id, _)| *id == skin) {
                ""
            } else {
                include_str!("../style-dark.css")
            };
            format!(
                "{INK}{palettes}{staging}{}",
                crate::domain::space_color::sender_tokens_css(
                    &crate::domain::space_color::SENDER_DARK
                )
            )
        }
    }
}

/// One file per surface, in cascade order.
pub(crate) const STYLE: &str = concat!(
    include_str!("../style/tokens.css"),
    include_str!("../style/roster.css"),
    include_str!("../style/log.css"),
    include_str!("../style/composer.css"),
    include_str!("../style/onboarding.css"),
    include_str!("../style/list.css"),
    include_str!("../style/home.css"),
    include_str!("../style/about.css"),
);

static SPLIT: std::sync::LazyLock<(String, String)> =
    std::sync::LazyLock::new(|| super::skin_styles::split(STYLE));

/// Structure half of the static stylesheet, after the light sender palette and composer swatches.
/// Every skin loads it, and the GNOME skin loads nothing more.
pub(crate) fn base_css() -> String {
    format!(
        "{}{}{}",
        crate::domain::space_color::sender_tokens_css(&crate::domain::space_color::SENDER_LIGHT),
        crate::domain::space_color::swatch_css(),
        SPLIT.0,
    )
}

/// Skin styles of the static stylesheet for `app_skin`. A styled skin (one of [`SKIN_IDS`]) gets the
/// chrome half on the window. The conversation half is scoped under each styled skin's class. A
/// GNOME room therefore stays stock in a Breve window, and a Breve room keeps its skin.
pub(super) fn skin_styles_css(app_skin: &str) -> String {
    let (chrome, chat) = super::skin_css::partition_skin(&SPLIT.1);
    let rules = format!("{}{chat}", super::skin_css::control_rules(&chrome));
    let scoped: String = SKIN_IDS
        .iter()
        .map(|id| super::skin_css::scope_css(&rules, &format!(".room-skin-{id}")))
        .collect();
    if SKIN_IDS.contains(&app_skin) {
        format!("{chrome}{scoped}")
    } else {
        scoped
    }
}

pub(super) fn hc_css(high_contrast: bool) -> &'static str {
    if high_contrast {
        include_str!("../style-hc.css")
    } else {
        ""
    }
}

/// Bundled skins as name and CSS. A new skin is one `.css` file and one row here.
/// [`PLAIN_SKIN`] is the base look and has no row.
pub(super) const SKINS: &[(&str, &str)] = &[
    ("breve", include_str!("../skins/breve.css")),
    ("aero", include_str!("../skins/aero.css")),
];

/// Stock libadwaita, with no skin class and no skin styles.
pub(crate) const PLAIN_SKIN: &str = "gnome";

/// Maps a stored value to a current skin. Older builds wrote `soft` for the plain look, and the
/// `terminal` skin became `breve`.
pub(crate) fn canonical_skin(stored: &str) -> &str {
    match stored {
        "soft" => PLAIN_SKIN,
        "terminal" => "breve",
        other => other,
    }
}

/// `None` means the room follows the application, as an old `terminal` room does.
pub(crate) fn canonical_room_skin(stored: &str) -> Option<&str> {
    match stored {
        "terminal" => None,
        other => Some(canonical_skin(other)),
    }
}

/// Dark palette of each skin that has one, replacing the staging sheet. Holds only `@define-color`
/// lines and therefore loads for every room at once.
pub(super) const SKIN_DARK: &[(&str, &str)] = &[("aero", include_str!("../skins/aero-dark.css"))];

/// Skins that show a room's image in the conversation header. Each defines `<skin>_scene_fade`,
/// the color the image fades to.
pub(super) const SCENE_SKINS: &[&str] = &["aero", "breve"];

/// Skins whose look depends on depth (gradients, bevels, gloss). Under high contrast they emit no
/// rule, which leaves libadwaita's high-contrast look.
pub(super) const YIELDS_TO_HIGH_CONTRAST: &[&str] = &["aero"];

/// Skins that a conversation can have. [`PLAIN_SKIN`] isn't listed. The plain look is the absence of
/// a class, which keeps a plain room plain in a skinned window.
pub(crate) const SKIN_IDS: &[&str] = &["breve", "aero"];

/// CSS class for skin `id` in one conversation. `None` for the plain look or an unknown ID.
pub(crate) fn room_skin_class(id: &str) -> Option<String> {
    SKIN_IDS
        .iter()
        .find(|skin| **skin == id)
        .map(|skin| format!("room-skin-{skin}"))
}

/// The room's override, else the application skin. `None` for the plain look or an unknown ID.
pub(crate) fn effective_room_skin<'a>(
    override_id: Option<&'a str>,
    app_skin: &'a str,
) -> Option<&'a str> {
    let wanted = override_id.unwrap_or(app_skin);
    SKIN_IDS.iter().find(|id| **id == wanted).copied()
}

/// Palette of every skin, then the chrome half of skin `name` (buddy list, icon strip, Home, tab
/// bar, header). The conversation half comes from the room provider. [`PLAIN_SKIN`], an unknown
/// name, or a skin in [`YIELDS_TO_HIGH_CONTRAST`] under high contrast returns only the palettes.
pub(super) fn skin_css(name: &str, high_contrast: bool) -> String {
    let palettes = super::skin_css::palettes_css();
    if high_contrast && YIELDS_TO_HIGH_CONTRAST.contains(&name) {
        return palettes;
    }
    let chrome = SKINS
        .iter()
        .find(|(id, _)| *id == name)
        .map_or_else(String::new, |(_, css)| {
            super::skin_css::partition_skin(css).0
        });
    format!("{palettes}{chrome}")
}

/// Colors a conversation can use, as ID and label. `GSettings` stores the ID, which lets [`STYLE`]
/// change a hue without losing the user's choice.
pub(crate) const ROOM_TINTS: &[(&str, &str)] = &[
    ("blue", N_("Blue")),
    ("teal", N_("Teal")),
    ("green", N_("Green")),
    ("yellow", N_("Yellow")),
    ("orange", N_("Orange")),
    ("red", N_("Red")),
    ("pink", N_("Pink")),
    ("purple", N_("Purple")),
];

/// `None` for no tint and for an ID this build doesn't know (a newer build can write one).
pub(crate) fn tint_class(id: &str) -> Option<String> {
    ROOM_TINTS
        .iter()
        .find(|(tint, _)| *tint == id)
        .map(|(tint, _)| format!("room-tint-{tint}"))
}

// The setting is free text, so this keeps only characters valid in a family name. None can break
// out of a double-quoted string (no quote, backslash, brace, semicolon or colon).
fn css_family(name: &str) -> String {
    name.chars()
        .filter(|glyph| {
            glyph.is_alphanumeric()
                || matches!(
                    glyph,
                    ' ' | '-' | '_' | '.' | '+' | '(' | ')' | '&' | '\'' | ','
                )
        })
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Font-family rule for `family`, plus the `emoji` font and the desktop `system_family`. `family`
/// is a chooser family name, `system`, or an old stack name. Each stack ends in a generic family.
/// The emoji font goes before the generic family, and Pango reads the list per character.
/// The platform default with no emoji font emits nothing.
pub(super) fn font_css(family: &str, emoji: &str, system_family: &str) -> String {
    let emoji = css_family(emoji);
    let chosen = css_family(family);
    let (faces, generic) = match family {
        "atkinson" => (
            "\"Atkinson Hyperlegible\", \"Cantarell\"".to_owned(),
            "sans-serif",
        ),
        "selawik" => ("\"Selawik\", \"Segoe UI\"".to_owned(), "sans-serif"),
        "sans" => ("\"Cantarell\", \"Trebuchet MS\"".to_owned(), "sans-serif"),
        "serif" => (
            "\"Iowan Old Style\", \"Palatino\", Georgia".to_owned(),
            "serif",
        ),
        "mono" => (
            "ui-monospace, \"Cascadia Code\", \"DejaVu Sans Mono\"".to_owned(),
            "monospace",
        ),
        "system" => return system_css(&emoji, system_family),
        _ if chosen.is_empty() => return system_css(&emoji, system_family),
        _ => (format!("\"{chosen}\""), "sans-serif"),
    };
    if emoji.is_empty() {
        return format!("window {{ font-family: {faces}, {generic}; }}\n");
    }
    format!("window {{ font-family: {faces}, \"{emoji}\", {generic}; }}\n")
}

// Keeps the platform's font and adds an emoji font only if the desktop names the family.
fn system_css(emoji: &str, system_family: &str) -> String {
    let system = css_family(system_family);
    if emoji.is_empty() || system.is_empty() {
        return String::new();
    }
    format!("window {{ font-family: \"{system}\", \"{emoji}\"; }}\n")
}

const SKIN_FONT_FAMILIES: &[(&str, &str)] = &[("aero", "selawik")];

/// The skin's font until the user chooses one, then the chosen family.
pub(super) fn effective_font<'a>(skin: &str, family: &'a str, chosen: bool) -> &'a str {
    if chosen {
        return family;
    }
    SKIN_FONT_FAMILIES
        .iter()
        .find(|(id, _)| *id == skin)
        .map_or(family, |(_, face)| face)
}

/// Kill-switch CSS: no rule when motion is on, a rule that stops all motion when it's off. The rule
/// includes the hover transform of buddy-list rows.
pub(super) fn motion_css(enabled: bool) -> &'static str {
    if enabled {
        ""
    } else {
        "* { transition: none; animation: none; }\n\
         .navigation-sidebar row:hover,\n\
         .navigation-sidebar row:active { transform: none; }\n"
    }
}

#[cfg(test)]
mod tests;
