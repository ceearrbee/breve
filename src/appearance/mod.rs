//! Skin, accent, font, text zoom and density settings. Each owns a `CssProvider` at its own
//! priority (see `providers`) and reloads alone. `zoom` drives `gtk-xft-dpi` and has no CSS.

mod accent;
mod background;
#[cfg(test)]
pub(crate) mod figures;
pub(crate) mod fonts;
#[cfg(test)]
mod icon_tests;
mod providers;
#[cfg(test)]
mod rtl_marks;
mod scale;
#[cfg(test)]
mod sheet_motion;
mod sheets;
mod skin_css;
mod skin_styles;
pub(crate) mod system;
mod theme;
mod zoom;

use glib::prelude::ObjectExt as _;
use providers::{install, Layer};

use crate::settings::Density;

pub(crate) use accent::fill_rgba as accent_fill;
pub(crate) use background::{
    apply_room_backgrounds, background_class, backgrounds_dir, fit_image, FITS,
};
pub(crate) use scale::{follow_scale, interface_scale, scale_px, scaled};
pub(crate) use sheets::{
    base_css, canonical_room_skin, canonical_skin, effective_room_skin, room_skin_class,
    tint_class, PLAIN_SKIN, ROOM_TINTS, SKIN_IDS,
};
#[cfg(test)]
pub(crate) use theme::native_metrics;
pub(crate) use theme::{avatar_sizes, metrics, ThemeMetrics};
#[cfg(test)]
pub(crate) use zoom::room_zoom_of;
pub(crate) use zoom::{
    accumulate_zoom_scroll, apply_text_scale, clamp_room_scale, install_app_zoom,
    reset_app_text_scale, room_zoom_class, set_room_zoom, zoom_actions, zoom_key, zoom_label,
    zoomed, ZoomKey, MAX_SCALE, MIN_SCALE, ZOOM_SAVE_AFTER_MS, ZOOM_STEP,
};

fn markup_look() -> crate::models::Look {
    if !gtk::is_initialized() || !adw::is_initialized() {
        return crate::models::Look::default();
    }
    let manager = adw::StyleManager::default();
    crate::models::Look {
        high_contrast: manager.is_high_contrast(),
        dark: manager.is_dark(),
    }
}

pub(crate) fn apply() {
    crate::models::set_look_source(markup_look);
    // The reload runs first and installs the skin, density and dark sheets.
    reload_sheets();
    apply_accent(&crate::settings::ACCENT.get());
    apply_text_scale(crate::settings::TEXT_SCALE.get());
    apply_font(
        &crate::settings::font_family(),
        &crate::settings::EMOJI_FONT.get(),
    );
    apply_motion(crate::settings::MOTION_ENABLED.get());
    apply_high_contrast(adw::StyleManager::default().is_high_contrast());
    apply_room_backgrounds();
}

/// Reapplies everything after many settings changed at once, such as an import or a sync.
pub(crate) fn apply_all_live() {
    crate::application::apply_color_scheme(crate::settings::color_scheme());
    apply();
    apply_room_looks();
}

// Reloads the skin, density and dark sheets, which change with high contrast.
fn reload_sheets() {
    // A themed key with no user value reads its default from the metrics again.
    crate::settings::forget_themed_values();
    apply_skin(&crate::settings::skin());
    apply_density(crate::settings::ui_density());
}

/// Every bundled skin under its class, then the colors. A room's look change only swaps its class.
/// Skins and colors share one provider. Source order breaks ties, which makes the colors win.
pub(crate) fn apply_room_looks() {
    let css = format!(
        "{}{}",
        skin_css::scoped_skins_css(adw::StyleManager::default().is_high_contrast()),
        include_str!("../style-tint.css")
    );
    install(Layer::Tint, &css);
}

fn apply_high_contrast(high_contrast: bool) {
    install(Layer::HighContrast, sheets::hc_css(high_contrast));
}

pub(crate) fn watch_high_contrast() {
    adw::StyleManager::default().connect_high_contrast_notify(|manager| {
        apply_high_contrast(manager.is_high_contrast());
        // A glass skin leaves the per-room sheet under high contrast too.
        apply_room_looks();
        reload_sheets();
        crate::application::emit(crate::application::Signal::Look);
    });
}

fn apply_dark_tone(is_dark: bool) {
    let hc = adw::StyleManager::default().is_high_contrast();
    install(Layer::Dark, &sheets::dark_css(&app_skin(), is_dark, hc));
}

pub(crate) fn watch_color_scheme() {
    adw::StyleManager::default().connect_dark_notify(|manager| {
        apply_dark_tone(manager.is_dark());
        crate::application::emit(crate::application::Signal::Look);
    });
}

pub(crate) fn app_skin() -> String {
    look_skin(&crate::settings::skin())
}

fn look_skin(stored: &str) -> String {
    if crate::support::performance::active() {
        LOW_PERFORMANCE_SKIN.to_owned()
    } else {
        canonical_skin(stored).to_owned()
    }
}

// Skin of low-performance mode: no image, no glass, no shadow.
const LOW_PERFORMANCE_SKIN: &str = PLAIN_SKIN;

/// Loads the chrome part of the application skin. [`PLAIN_SKIN`] or an unknown name emits nothing.
/// The conversation part goes through [`apply_room_looks`]. The dark sheet and avatar reload too.
/// Low-performance mode loads [`PLAIN_SKIN`] instead of `name`.
pub(crate) fn apply_skin(name: &str) {
    let name = &look_skin(name);
    let manager = adw::StyleManager::default();
    install(Layer::SkinStyles, &sheets::skin_styles_css(name));
    install(
        Layer::Skin,
        &sheets::skin_css(name, manager.is_high_contrast()),
    );
    apply_dark_tone(manager.is_dark());
    apply_font(
        &crate::settings::font_family(),
        &crate::settings::EMOJI_FONT.get(),
    );
    apply_accent(&crate::settings::ACCENT.get());
}

/// `"auto"` emits nothing and the system accent shows. A named hue or a `#hex` redefines the three
/// `accent_*` tokens. The GNOME skin always takes the desktop accent.
pub(crate) fn apply_accent(spec: &str) {
    // Reads the stored skin even in low-performance mode. An accent costs nothing.
    let skin = crate::settings::skin();
    install(
        Layer::Accent,
        &accent::accent_css(effective_accent(&skin, spec)),
    );
}

fn effective_accent<'a>(skin: &str, spec: &'a str) -> &'a str {
    if skin == PLAIN_SKIN {
        "auto"
    } else {
        spec
    }
}

/// Loads the font sheet. `system` with no emoji font emits nothing. The desktop family from
/// `GtkSettings` comes first to keep the user's font. The emoji font follows the text fonts
/// (Pango reads the list per character). A skin font applies until the user selects one.
pub(crate) fn apply_font(family: &str, emoji: &str) {
    let family = sheets::effective_font(&app_skin(), family, crate::settings::font_family_chosen());
    install(
        Layer::Font,
        &sheets::font_css(family, emoji, &system_font_family()),
    );
}

pub(crate) fn system_font_family() -> String {
    gtk::Settings::default()
        .and_then(|settings| settings.gtk_font_name())
        .map(|name| fonts::family_of(&name))
        .unwrap_or_default()
}

// Needs `user_enabled`, the desktop's animation and reduced-motion settings, and low-performance
// mode off.
fn motion_allowed_with(user_enabled: bool) -> bool {
    let desktop_allows = gtk::Settings::default()
        .is_none_or(|settings| settings.is_gtk_enable_animations() && !reduced_motion(&settings));
    user_enabled && desktop_allows && !crate::support::performance::active()
}

// GTK 4.22 and later. The crate builds against an older GTK, so the property is read by name.
const REDUCED_MOTION: &str = "gtk-interface-reduced-motion";

fn reduced_motion(settings: &gtk::Settings) -> bool {
    settings.find_property(REDUCED_MOTION).is_some_and(|_| {
        let value = settings.property_value(REDUCED_MOTION);
        glib::EnumValue::from_value(&value).is_some_and(|(_, value)| value.nick() == "reduce")
    })
}

/// Whether motion runs now. Widgets that animate in code check this. The motion sheet covers CSS.
pub(crate) fn motion_allowed() -> bool {
    motion_allowed_with(crate::settings::MOTION_ENABLED.get())
}

pub(crate) fn apply_motion(user_enabled: bool) {
    let allowed = motion_allowed_with(user_enabled);
    install(Layer::Motion, sheets::motion_css(allowed));
    crate::models::set_avatar_motion(allowed);
    if allowed {
        let waiting = MOTION_WAITERS.take();
        for waiter in waiting {
            if let Some(widget) = waiter.widget.upgrade() {
                (waiter.then)(widget);
            }
        }
    }
}

struct MotionWaiter {
    id: u64,
    widget: glib::WeakRef<gtk::Widget>,
    then: Box<dyn FnOnce(gtk::Widget)>,
}

thread_local! {
    static MOTION_WAITERS: std::cell::RefCell<Vec<MotionWaiter>> =
        const { std::cell::RefCell::new(Vec::new()) };
    static NEXT_WAITER: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Runs `then` with `widget` once, the next time [`apply_motion`] allows motion, if `widget` still
/// exists. Disposing `widget` drops `then` and what it holds.
pub(crate) fn when_motion_allowed(widget: &gtk::Widget, then: impl FnOnce(gtk::Widget) + 'static) {
    use gtk::prelude::ObjectExt as _;
    let id = NEXT_WAITER.replace(NEXT_WAITER.get().wrapping_add(1));
    MOTION_WAITERS.with_borrow_mut(|waiters| {
        waiters.push(MotionWaiter {
            id,
            widget: widget.downgrade(),
            then: Box::new(then),
        });
    });
    // No handle is kept. The callback runs once, when the widget is disposed.
    let _ = widget.add_weak_ref_notify_local(move || drop_waiter(id));
}

// Drops waiter `id` outside the borrow. Freeing its closure can dispose a widget that waits too.
fn drop_waiter(id: u64) {
    let gone = MOTION_WAITERS.with_borrow_mut(|waiters| {
        waiters
            .iter()
            .position(|waiter| waiter.id == id)
            .map(|at| waiters.remove(at))
    });
    drop(gone);
}

/// Follows the desktop's reduced-motion preference live. Call once at startup.
pub(crate) fn watch_reduced_motion() {
    if let Some(settings) = gtk::Settings::default() {
        settings.connect_gtk_enable_animations_notify(|_| {
            apply_motion(crate::settings::MOTION_ENABLED.get());
        });
        if settings.find_property(REDUCED_MOTION).is_some() {
            settings.connect_notify_local(Some(REDUCED_MOTION), |_, _| {
                apply_motion(crate::settings::MOTION_ENABLED.get());
            });
        }
    }
}

pub(crate) fn apply_density(density: Density) {
    install(Layer::Density, &sheets::density_css(density));
}

#[cfg(test)]
mod tests {
    #[test]
    fn reduced_motion_stops_motion() {
        use glib::prelude::ObjectExt as _;
        skip_without_gtk!();
        let settings = gtk::Settings::default().expect("a display");
        let Some(spec) = settings.find_property(super::REDUCED_MOTION) else {
            return;
        };
        let set = |nick| {
            let value = glib::EnumClass::with_type(spec.value_type())
                .and_then(|class| class.to_value_by_nick(nick))
                .expect("a reduced-motion value");
            settings.set_property_from_value(spec.name(), &value);
        };
        settings.set_gtk_enable_animations(true);
        set("reduce");
        assert!(!super::motion_allowed_with(true));
        set("no-preference");
        assert!(super::motion_allowed_with(true));
    }

    #[test]
    fn gnome_skin_uses_desktop_accent() {
        assert_eq!(super::effective_accent("gnome", "teal"), "auto");
        assert_eq!(super::effective_accent("gnome", "#ff0000"), "auto");
        assert_eq!(super::effective_accent("breve", "teal"), "teal");
        assert_eq!(super::effective_accent("aero", "auto"), "auto");
    }
}
