//! Typed access to the appearance settings. Without the schema each read gives the default.

use glib::prelude::ToVariant as _;
use gtk::prelude::SettingsExt as _;

use super::keys::{
    AVATAR_SIZE_KEY, COLOR_SCHEME, FONT_FAMILY, LINE_WIDTH, MESSAGE_STYLE, PERFORMANCE_MODE,
    ROSTER_IDENTITY_COLOUR, TAB_GROUPING, TAB_POSITION, TAB_TINY_AFTER, UI_DENSITY, WORDING,
};
use super::{
    AvatarSize, ColorScheme, Density, LineWidth, MessageStyle, PerformanceMode, Settings,
    StoredChoice, TabGrouping, TabPosition, Wording, SETTINGS,
};

pub(crate) fn performance_mode() -> PerformanceMode {
    SETTINGS.with(|s| s.choice(PERFORMANCE_MODE))
}

pub(crate) fn set_performance_mode(value: PerformanceMode) {
    SETTINGS.with(|s| s.set_choice(PERFORMANCE_MODE, value));
}

pub(crate) fn tab_position() -> TabPosition {
    SETTINGS.with(|s| s.choice(TAB_POSITION))
}

pub(crate) fn set_tab_position(value: TabPosition) {
    SETTINGS.with(|s| s.set_choice(TAB_POSITION, value));
}

pub(crate) fn color_scheme() -> ColorScheme {
    SETTINGS.with(|s| s.choice(COLOR_SCHEME))
}

pub(crate) fn set_color_scheme(value: ColorScheme) {
    SETTINGS.with(|s| s.set_choice(COLOR_SCHEME, value));
}

/// A row reads it on each bind and it comes from the choice cache after the first read.
pub(crate) fn line_width() -> LineWidth {
    cached(LINE_WIDTH, || SETTINGS.with(|s| s.choice(LINE_WIDTH)))
}

pub(crate) fn set_line_width(value: LineWidth) {
    super::forget_cached_choices();
    SETTINGS.with(|s| s.set_choice(LINE_WIDTH, value));
}

pub(crate) fn ui_density() -> Density {
    themed_choice(UI_DENSITY, |m| m.default_density)
}

pub(crate) fn set_ui_density(value: Density) {
    SETTINGS.with(|s| s.set_choice(UI_DENSITY, value));
}

pub(crate) fn avatar_size_choice() -> AvatarSize {
    SETTINGS.with(|s| s.choice(AVATAR_SIZE_KEY))
}

pub(crate) fn set_avatar_size_choice(value: AvatarSize) {
    SETTINGS.with(|s| s.set_choice(AVATAR_SIZE_KEY, value));
}

/// A family name, `system`, or an old stack name.
pub(crate) fn font_family() -> String {
    FONT_FAMILY.get()
}

/// Whether the user chose a font. A skin that has its own font uses it only while this is false.
pub(crate) fn font_family_chosen() -> bool {
    SETTINGS.with(|s| s.is_user_set(FONT_FAMILY.name))
}

pub(crate) fn set_font_family(value: &str) {
    FONT_FAMILY.set(value);
}

pub(crate) fn reset_font_family() {
    SETTINGS.with(|s| s.reset(FONT_FAMILY.name));
}

/// Falls back to the active theme's default. Cached: a row reads it on each bind.
pub(crate) fn message_style() -> MessageStyle {
    cached(MESSAGE_STYLE, || {
        themed_choice(MESSAGE_STYLE, |m| m.default_message_style)
    })
}

/// The cache keeps the choice for the whole run when no schema stores it, as in a test.
pub(crate) fn set_message_style(value: MessageStyle) {
    super::forget_cached_choices();
    SETTINGS.with(|s| s.set_choice(MESSAGE_STYLE, value));
    super::cache_choice(MESSAGE_STYLE, value);
}

/// This is the stored choice. The running catalog is read once at start, in `support::wording`.
pub(crate) fn wording() -> Wording {
    SETTINGS.with(|s| s.choice(WORDING))
}

pub(crate) fn set_wording(value: Wording) {
    SETTINGS.with(|s| s.set_choice(WORDING, value));
}

/// Open tabs above which the tab strip shrinks (0 = never). Follows the theme until chosen.
pub(crate) fn tab_tiny_after() -> i32 {
    themed_int(TAB_TINY_AFTER, |m| m.default_tab_tiny_after)
}

pub(crate) fn set_tab_tiny_after(value: i32) {
    SETTINGS.with(|s| s.set_int(TAB_TINY_AFTER, value));
}

pub(crate) fn tab_grouping() -> TabGrouping {
    SETTINGS.with(|s| s.choice(TAB_GROUPING))
}

pub(crate) fn set_tab_grouping(value: TabGrouping) {
    SETTINGS.with(|s| s.set_choice(TAB_GROUPING, value));
}

pub(crate) fn roster_identity_colour() -> bool {
    themed_bool(ROSTER_IDENTITY_COLOUR, |m| m.default_roster_identity_colour)
}

pub(crate) fn set_roster_identity_colour(value: bool) {
    SETTINGS.with(|s| s.set_bool(ROSTER_IDENTITY_COLOUR, value));
}

fn cached<C: StoredChoice>(key: &'static str, read: impl FnOnce() -> C) -> C {
    if let Some(value) = super::cached_choice(key) {
        return value;
    }
    let value = read();
    super::cache_choice(key, value);
    value
}

fn resolve_themed<C: StoredChoice>(user: Option<&str>, theme_default: C) -> C {
    user.and_then(C::parse).unwrap_or(theme_default)
}

// `user_value` stays `Some` after any write, even a write of the default, which lets a chosen
// density survive a theme change.
fn themed_choice<C: StoredChoice>(
    key: &str,
    theme_default: fn(&crate::appearance::ThemeMetrics) -> C,
) -> C {
    let user = SETTINGS.with(|s| s.user_string(key));
    resolve_themed(
        user.as_deref(),
        theme_default(&crate::appearance::metrics()),
    )
}

fn themed_bool(
    key: &'static str,
    theme_default: fn(&crate::appearance::ThemeMetrics) -> bool,
) -> bool {
    if let Some(cached) = super::cached_bool(key) {
        return cached;
    }
    let value = SETTINGS
        .with(|s| s.user_bool(key))
        .unwrap_or_else(|| theme_default(&crate::appearance::metrics()));
    super::cache_bool(key, value);
    value
}

fn themed_int(key: &str, theme_default: fn(&crate::appearance::ThemeMetrics) -> i32) -> i32 {
    SETTINGS
        .with(|s| s.user_int(key))
        .unwrap_or_else(|| theme_default(&crate::appearance::metrics()))
}

impl Settings {
    pub(super) fn user_string(&self, key: &str) -> Option<String> {
        self.inner
            .as_ref()?
            .user_value(key)
            .and_then(|value| value.get::<String>())
    }

    pub(super) fn user_bool(&self, key: &str) -> Option<bool> {
        self.inner.as_ref()?.user_value(key)?.get::<bool>()
    }

    fn user_int(&self, key: &str) -> Option<i32> {
        self.inner.as_ref()?.user_value(key)?.get::<i32>()
    }

    pub(super) fn set_double(&self, key: &str, value: f64) {
        self.write(key, &value.to_variant());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearance::native_metrics;

    #[test]
    fn chosen_style_holds_for_run() {
        for style in [
            MessageStyle::Irc,
            MessageStyle::Bubbles,
            MessageStyle::Warm,
            MessageStyle::Rows,
        ] {
            set_message_style(style);
            assert_eq!(message_style(), style);
        }
    }

    #[test]
    fn theme_defaults_yield_to_choice() {
        let m = native_metrics();
        assert_eq!(resolve_themed(None, m.default_density), m.default_density);
        assert_eq!(
            resolve_themed(Some("dense"), m.default_density),
            Density::Dense
        );
        assert_eq!(
            resolve_themed(None, m.default_message_style),
            m.default_message_style
        );
        assert_eq!(
            resolve_themed(Some("bubbles"), m.default_message_style),
            MessageStyle::Bubbles
        );
    }

    #[test]
    fn unknown_choice_reads_theme_default() {
        let m = native_metrics();
        assert_eq!(
            resolve_themed(Some("roomy"), m.default_density),
            Density::Compact
        );
        assert_eq!(
            resolve_themed(Some("compact"), m.default_message_style),
            MessageStyle::Warm
        );
    }
}
