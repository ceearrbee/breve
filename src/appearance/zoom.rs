//! Text zoom: the app-wide scale sets `gtk-xft-dpi`, and each room's zoom sets a CSS class on its
//! own provider. The platform text factor, from [`system_scale`], multiplies both.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use super::providers::{install, Layer};

// Xft DPI in 1/1024 pt at 96 dpi. It's the base when the system value is unset
// (`gtk-xft-dpi` is `-1`).
const DEFAULT_XFT_DPI: i32 = 96 * 1024;

/// Range of the app-wide text size and of its product with the platform scale (1.0 = native).
pub(crate) const MIN_SCALE: f64 = 0.5;
pub(crate) const MAX_SCALE: f64 = 3.0;
pub(crate) const MIN_ROOM_SCALE: f64 = 0.5;
pub(crate) const MAX_ROOM_SCALE: f64 = 2.0;
pub(crate) const ZOOM_STEP: f64 = 0.1;
pub(crate) const ZOOM_SAVE_AFTER_MS: u64 = 400;
// Wheel notches per zoom step. A touchpad sends many small deltas, which accumulate.
const SCROLL_ZOOM_THRESHOLD: f64 = 1.0;
const MAX_NOTCHES: f64 = (MAX_SCALE - MIN_SCALE) / ZOOM_STEP + 1.0;
const SURFACE_PX_PER_NOTCH: f64 = 50.0;

thread_local! {
    // System Xft DPI captured before the first scaling. Zoom is relative to it.
    static BASE_DPI: Cell<i32> = const { Cell::new(0) };
    static ROOM_ZOOM: RefCell<HashMap<String, f64>> = RefCell::new(HashMap::new());
    // Pending app zoom, applied when idle and written when scrolling ends. Setting `gtk-xft-dpi`
    // lays out the whole app again and must not run inside the scroll callback.
    static APP_ZOOM_PENDING: Cell<Option<f64>> = const { Cell::new(None) };
    static APP_ZOOM_TIMER: RefCell<Option<glib::SourceId>> = const { RefCell::new(None) };
    static APP_ZOOM_PERSIST: Box<dyn Fn()> = Box::new(crate::support::debounce::settle_kept(ZOOM_SAVE_AFTER_MS, || {
        if let Some(scale) = APP_ZOOM_PENDING.with(Cell::take) {
            crate::settings::TEXT_SCALE.set(scale);
        }
    }));
}

/// Adds a scroll `dy` in `unit` to `accum` and calls `step` once per full notch. A positive `dy`
/// scrolls down and zooms out, and `step` then gets `-ZOOM_STEP`.
pub(crate) fn accumulate_zoom_scroll(
    accum: &Cell<f64>,
    dy: f64,
    unit: gtk::gdk::ScrollUnit,
    mut step: impl FnMut(f64),
) {
    let notches = match unit {
        gtk::gdk::ScrollUnit::Surface => dy / SURFACE_PX_PER_NOTCH,
        _ => dy,
    };
    if !notches.is_finite() {
        return;
    }
    // More notches than the whole zoom range only spin the loops.
    let mut total = (accum.get() + notches).clamp(-MAX_NOTCHES, MAX_NOTCHES);
    while total <= -SCROLL_ZOOM_THRESHOLD {
        step(ZOOM_STEP);
        total += SCROLL_ZOOM_THRESHOLD;
    }
    while total >= SCROLL_ZOOM_THRESHOLD {
        step(-ZOOM_STEP);
        total -= SCROLL_ZOOM_THRESHOLD;
    }
    accum.set(total);
}

fn clamp_scale(scale: f64) -> f64 {
    scale.clamp(MIN_SCALE, MAX_SCALE)
}

pub(crate) fn clamp_room_scale(scale: f64) -> f64 {
    scale.clamp(MIN_ROOM_SCALE, MAX_ROOM_SCALE)
}

pub(crate) fn zoom_label(zoom: f64) -> String {
    format!("{:.0}%", zoom * 100.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ZoomActions {
    pub(crate) zoom_out: bool,
    pub(crate) reset: bool,
    pub(crate) zoom_in: bool,
}

/// Disabled at the range limits. Reset is disabled at 1.0.
pub(crate) fn zoom_actions(zoom: f64) -> ZoomActions {
    // Half-step tolerance for accumulated float error.
    let slack = ZOOM_STEP / 2.0;
    ZoomActions {
        zoom_out: zoom > MIN_ROOM_SCALE + slack,
        reset: (zoom - 1.0).abs() > slack,
        zoom_in: zoom < MAX_ROOM_SCALE - slack,
    }
}

pub(crate) fn zoomed(base_px: i32, zoom: f64) -> i32 {
    // At most twice an avatar size.
    #[expect(clippy::cast_possible_truncation)]
    let size = (f64::from(base_px) * clamp_room_scale(zoom)).round() as i32;
    size.max(1)
}

/// Text size relative to 96 dpi, as app zoom times the platform factor. It is 1 if GTK reports
/// no DPI.
pub(crate) fn text_magnification() -> f64 {
    let dpi = gtk::Settings::default().map_or(-1, |settings| settings.gtk_xft_dpi());
    if dpi > 0 {
        f64::from(dpi) / f64::from(DEFAULT_XFT_DPI)
    } else {
        1.0
    }
}

// The base is a positive DPI near 100000 and the clamped scale is 5 or less. The rounded product
// fits in `i32`.
#[expect(clippy::cast_possible_truncation)]
fn scaled_dpi(base: i32, scale: f64) -> i32 {
    (f64::from(base) * clamp_scale(scale)).round() as i32
}

pub(crate) fn apply_text_scale(scale: f64) {
    let Some(settings) = gtk::Settings::default() else {
        return;
    };
    let base = BASE_DPI.with(|cell| {
        if cell.get() == 0 {
            let current = settings.gtk_xft_dpi();
            cell.set(if current > 0 {
                current
            } else {
                DEFAULT_XFT_DPI
            });
        }
        cell.get()
    });
    let combined = clamp_scale(scale);
    settings.set_gtk_xft_dpi(scaled_dpi(base, combined));
    install(Layer::Scale, &super::scale::scale_css(combined));
    super::scale::record_interface_scale(combined);
}

// Changes the app-wide text scale by `delta`, clamped, and stores it (see `APP_ZOOM_PENDING`).
fn adjust_app_text_scale(delta: f64) {
    let scale = clamp_scale(app_scale_now() + delta);
    APP_ZOOM_PENDING.with(|pending| pending.set(Some(scale)));

    APP_ZOOM_TIMER.with(|timer| {
        if timer.borrow().is_some() {
            return;
        }
        let id = glib::idle_add_local_once(|| {
            APP_ZOOM_TIMER.with(|timer| timer.borrow_mut().take());
            if let Some(scale) = APP_ZOOM_PENDING.with(Cell::get) {
                apply_text_scale(scale);
            }
        });
        *timer.borrow_mut() = Some(id);
    });

    APP_ZOOM_PERSIST.with(|persist| persist());
}

fn app_scale_now() -> f64 {
    APP_ZOOM_PENDING
        .with(Cell::get)
        .unwrap_or_else(|| crate::settings::TEXT_SCALE.get())
}

pub(crate) fn reset_app_text_scale() {
    adjust_app_text_scale(1.0 - app_scale_now());
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ZoomKey {
    In,
    Out,
    Reset,
}

pub(crate) fn zoom_key(key: gtk::gdk::Key) -> Option<ZoomKey> {
    use gtk::gdk::Key;
    match key {
        Key::plus | Key::equal | Key::KP_Add => Some(ZoomKey::In),
        Key::minus | Key::KP_Subtract => Some(ZoomKey::Out),
        Key::_0 | Key::KP_0 => Some(ZoomKey::Reset),
        _ => None,
    }
}

/// Adds a bubble-phase Ctrl+scroll controller for the app zoom to `widget`, plus Ctrl+plus,
/// Ctrl+minus and Ctrl+0. A conversation has a capture-phase room zoom, which runs first.
pub(crate) fn install_app_zoom(widget: &impl gtk::prelude::IsA<gtk::Widget>) {
    use gtk::prelude::{EventControllerExt, WidgetExt};
    let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    let accum = Rc::new(Cell::new(0.0));
    scroll.connect_scroll(move |controller, _dx, dy| {
        if !controller
            .current_event_state()
            .contains(gtk::gdk::ModifierType::CONTROL_MASK)
        {
            return glib::Propagation::Proceed;
        }
        accumulate_zoom_scroll(&accum, dy, controller.unit(), adjust_app_text_scale);
        glib::Propagation::Stop
    });
    widget.add_controller(scroll);
    // Bubble phase: a conversation's capture handler zooms the room first.
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(|_, key, _, state| {
        if !state.contains(gtk::gdk::ModifierType::CONTROL_MASK) {
            return glib::Propagation::Proceed;
        }
        match zoom_key(key) {
            Some(ZoomKey::In) => adjust_app_text_scale(ZOOM_STEP),
            Some(ZoomKey::Out) => adjust_app_text_scale(-ZOOM_STEP),
            Some(ZoomKey::Reset) => reset_app_text_scale(),
            None => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    widget.add_controller(keys);
}

/// CSS class for a room's zoom rule. The room ID is hashed, as `:` and `!` can't be in a class.
pub(crate) fn room_zoom_class(room_id: &str) -> String {
    format!("room-zoom-{:016x}", fnv1a(room_id))
}

pub(super) fn fnv1a(s: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325;
    for byte in s.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
pub(crate) fn room_zoom_of(class: &str) -> f64 {
    ROOM_ZOOM.with(|rooms| rooms.borrow().get(class).copied().unwrap_or(1.0))
}

/// Sets the zoom of `class` and reloads the room zoom provider. A zoom of `1.0` removes the rule.
pub(crate) fn set_room_zoom(class: &str, scale: f64) {
    let scale = clamp_room_scale(scale);
    let css = ROOM_ZOOM.with(|rooms| {
        let mut rooms = rooms.borrow_mut();
        if (scale - 1.0).abs() < f64::EPSILON {
            rooms.remove(class);
        } else {
            rooms.insert(class.to_owned(), scale);
        }
        room_zoom_css(&rooms)
    });
    install(Layer::RoomZoom, &css);
}

fn room_zoom_css(rooms: &HashMap<String, f64>) -> String {
    use std::fmt::Write as _;
    let mut entries: Vec<(&String, &f64)> = rooms.iter().collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    let mut css = String::new();
    for (class, scale) in entries {
        // `em` instead of `%`: GTK resolves `em` again on each provider reload.
        let _ = writeln!(css, ".{class} {{ font-size: {scale:.3}em; }}");
    }
    css
}

#[cfg(test)]
mod tests {

    #[test]
    fn zoom_keys_keypad_and_plus() {
        use gtk::gdk::Key;
        assert_eq!(zoom_key(Key::plus), Some(ZoomKey::In));
        assert_eq!(zoom_key(Key::equal), Some(ZoomKey::In));
        assert_eq!(zoom_key(Key::KP_Add), Some(ZoomKey::In));
        assert_eq!(zoom_key(Key::minus), Some(ZoomKey::Out));
        assert_eq!(zoom_key(Key::KP_Subtract), Some(ZoomKey::Out));
        assert_eq!(zoom_key(Key::_0), Some(ZoomKey::Reset));
        assert_eq!(zoom_key(Key::KP_0), Some(ZoomKey::Reset));
        assert_eq!(zoom_key(Key::w), None);
    }

    #[test]
    fn menu_shows_zoom_as_percentage() {
        assert_eq!(zoom_label(1.0), "100%");
        assert_eq!(zoom_label(1.5), "150%");
        assert_eq!(zoom_label(0.5), "50%");
    }

    #[test]
    fn zoom_actions_stop_at_bounds() {
        let at = |zoom| zoom_actions(zoom);
        assert_eq!(
            at(1.0),
            ZoomActions {
                zoom_out: true,
                reset: false,
                zoom_in: true
            }
        );
        assert_eq!(
            at(MIN_ROOM_SCALE),
            ZoomActions {
                zoom_out: false,
                reset: true,
                zoom_in: true
            }
        );
        assert_eq!(
            at(MAX_ROOM_SCALE),
            ZoomActions {
                zoom_out: true,
                reset: true,
                zoom_in: false
            }
        );
    }

    #[test]
    fn repeated_steps_reach_bound() {
        let mut zoom = 1.0;
        for _ in 0..10 {
            zoom += ZOOM_STEP;
        }
        assert!(!zoom_actions(zoom).zoom_in, "ten steps up reach 2.0");
        let mut zoom = 1.0;
        for _ in 0..5 {
            zoom -= ZOOM_STEP;
        }
        assert!(!zoom_actions(zoom).zoom_out, "five steps down reach 0.5");
        assert!(!zoom_actions(1.0 + 1e-9).reset, "float noise");
    }

    #[test]
    fn avatar_scales_with_room_zoom() {
        assert_eq!(zoomed(24, 1.0), 24);
        assert_eq!(zoomed(24, 1.5), 36);
        assert_eq!(zoomed(14, 1.3), 18);
        assert_eq!(zoomed(28, 2.0), 56);
        assert_eq!(zoomed(24, 0.5), 12);
    }

    #[test]
    fn avatar_within_room_zoom_range() {
        assert_eq!(zoomed(24, 9.0), 48);
        assert_eq!(zoomed(24, 0.01), 12);
        assert_eq!(zoomed(1, 0.5), 1);
    }

    use super::*;

    #[test]
    fn clamp_scale_bounds_zoom_range() {
        assert!((clamp_scale(1.0) - 1.0).abs() < f64::EPSILON);
        assert!((clamp_scale(0.01) - MIN_SCALE).abs() < f64::EPSILON);
        assert!((clamp_scale(9.0) - MAX_SCALE).abs() < f64::EPSILON);
    }

    #[test]
    fn room_zoom_clamps_to_range() {
        assert!((clamp_room_scale(1.0) - 1.0).abs() < f64::EPSILON);
        assert!((clamp_room_scale(0.1) - MIN_ROOM_SCALE).abs() < f64::EPSILON);
        assert!((clamp_room_scale(5.0) - MAX_ROOM_SCALE).abs() < f64::EPSILON);
        // The room range lies inside the app range and differs from it.
        const { assert!(MIN_ROOM_SCALE >= MIN_SCALE) };
        const { assert!(MAX_ROOM_SCALE < MAX_SCALE) };
    }

    #[test]
    fn scroll_steps_once_per_notch() {
        use gtk::gdk::ScrollUnit::Wheel;
        let accum = Cell::new(0.0);
        let mut steps = Vec::new();
        for _ in 0..4 {
            accumulate_zoom_scroll(&accum, -0.25, Wheel, |d| steps.push(d));
        }
        assert_eq!(steps, vec![ZOOM_STEP]);

        let accum = Cell::new(0.0);
        let mut steps = Vec::new();
        accumulate_zoom_scroll(&accum, 0.5, Wheel, |d| steps.push(d));
        assert!(steps.is_empty());

        let accum = Cell::new(0.0);
        let mut steps = Vec::new();
        accumulate_zoom_scroll(&accum, -3.0, Wheel, |d| steps.push(d));
        assert_eq!(steps, vec![ZOOM_STEP; 3]);
    }

    #[test]
    fn scroll_ignores_endless_huge_deltas() {
        use gtk::gdk::ScrollUnit::Wheel;
        for dy in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
            let accum = Cell::new(0.0);
            let mut steps = 0;
            accumulate_zoom_scroll(&accum, dy, Wheel, |_| steps += 1);
            assert_eq!((steps, accum.get()), (0, 0.0), "dy {dy}");
        }
        let accum = Cell::new(0.0);
        let mut steps = 0u32;
        accumulate_zoom_scroll(&accum, 1e300, Wheel, |_| steps += 1);
        assert!(f64::from(steps) <= MAX_NOTCHES, "{steps} steps");
        assert!(accum.get().abs() < SCROLL_ZOOM_THRESHOLD);
    }

    #[test]
    fn touchpad_swipe_zooms_few_steps() {
        let accum = Cell::new(0.0);
        let mut steps = Vec::new();
        for _ in 0..10 {
            accumulate_zoom_scroll(&accum, 12.0, gtk::gdk::ScrollUnit::Surface, |d| {
                steps.push(d);
            });
        }
        assert_eq!(steps, vec![-ZOOM_STEP; 2]);
    }

    #[test]
    fn reset_restores_native_text_scale() {
        skip_without_gtk!();
        adjust_app_text_scale(-0.3);
        reset_app_text_scale();
        assert!((app_scale_now() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn scaled_dpi_relative_to_base() {
        assert_eq!(scaled_dpi(DEFAULT_XFT_DPI, 1.0), DEFAULT_XFT_DPI);
        assert_eq!(scaled_dpi(100_000, 1.5), 150_000);
        assert_eq!(scaled_dpi(100_000, 9.0), 300_000);
    }

    #[test]
    fn zoom_class_stable_unique() {
        let a = room_zoom_class("!abc:server.org");
        // Deterministic and CSS-safe (only the hex hash after the prefix).
        assert_eq!(a, room_zoom_class("!abc:server.org"));
        assert!(a.starts_with("room-zoom-"));
        assert!(a
            .trim_start_matches("room-zoom-")
            .chars()
            .all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, room_zoom_class("!xyz:server.org"));
    }

    #[test]
    fn zoom_css_sorted_em() {
        let rooms = HashMap::from([
            ("room-zoom-b".to_owned(), 1.5),
            ("room-zoom-a".to_owned(), 0.8),
        ]);
        assert_eq!(
            room_zoom_css(&rooms),
            ".room-zoom-a { font-size: 0.800em; }\n.room-zoom-b { font-size: 1.500em; }\n"
        );
    }
}
