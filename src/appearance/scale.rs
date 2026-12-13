//! Interface size: one factor for text, avatars, images and icons across the app.
//! [`super::apply_text_scale`] records it and raises `Signal::InterfaceScale` on a change, so
//! widgets resize.

use std::cell::Cell;

use gtk::prelude::*;

thread_local! {
    static INTERFACE_SCALE: Cell<f64> = const { Cell::new(1.0) };
}

pub(crate) fn interface_scale() -> f64 {
    INTERFACE_SCALE.with(Cell::get)
}

pub(super) fn record_interface_scale(scale: f64) {
    let old = INTERFACE_SCALE.with(|cell| cell.replace(scale));
    if (old - scale).abs() > f64::EPSILON {
        crate::application::emit(crate::application::Signal::InterfaceScale);
    }
}

pub(crate) fn scaled(px: i32) -> i32 {
    scale_px(px, interface_scale())
}

pub(crate) fn follow_scale<W: IsA<gtk::Widget>>(
    widget: &W,
    base: i32,
    set: impl Fn(&W, i32) + 'static,
) {
    set(widget, scaled(base));
    let weak = widget.downgrade();
    crate::application::listen(
        widget,
        crate::application::Signal::InterfaceScale,
        move || {
            if let Some(widget) = weak.upgrade() {
                set(&widget, scaled(base));
            }
        },
    );
}

/// Spacing scale that our CSS reads as `calc(6px * var(--breve-scale, 1))`, plus the icon size
/// images inherit. A size libadwaita sets on a class is unchanged.
pub(super) fn scale_css(scale: f64) -> String {
    let scale = (scale.clamp(super::MIN_SCALE, super::MAX_SCALE) * 1000.0).round() / 1000.0;
    format!(
        ":root {{ --breve-scale: {scale}; -gtk-icon-size: {}px; }}\n",
        scale_px(16, scale)
    )
}

/// A size of zero or less is a GTK "natural size" marker and is unchanged. A positive size never
/// goes below 1.
#[expect(clippy::cast_possible_truncation)]
pub(crate) fn scale_px(px: i32, scale: f64) -> i32 {
    if px <= 0 {
        return px;
    }
    let scale = scale.clamp(super::MIN_SCALE, super::MAX_SCALE);
    // At most 3 times a widget size, which fits in `i32`.
    ((f64::from(px) * scale).round() as i32).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_follows_interface_scale() {
        assert_eq!(scale_px(16, 1.0), 16);
        assert_eq!(scale_px(16, 1.5), 24);
        assert_eq!(scale_px(24, 1.25), 30);
        assert_eq!(scale_px(14, 0.75), 11);
    }

    #[test]
    fn natural_size_marker_is_unchanged() {
        assert_eq!(scale_px(-1, 2.0), -1);
        assert_eq!(scale_px(0, 2.0), 0);
    }

    #[test]
    fn scale_px_clamps_to_app_range() {
        assert_eq!(scale_px(10, 99.0), scale_px(10, super::super::MAX_SCALE));
        assert_eq!(scale_px(10, 0.0), scale_px(10, super::super::MIN_SCALE));
        assert_eq!(scale_px(1, 0.5), 1);
    }

    #[test]
    fn scale_css_spacing_icon_size() {
        assert_eq!(
            scale_css(1.0),
            ":root { --breve-scale: 1; -gtk-icon-size: 16px; }\n"
        );
        assert_eq!(
            scale_css(1.5),
            ":root { --breve-scale: 1.5; -gtk-icon-size: 24px; }\n"
        );
        assert_eq!(scale_css(99.0), scale_css(super::super::MAX_SCALE));
        assert!(scale_css(1.1 * 1.1).contains("--breve-scale: 1.21;"));
    }

    #[test]
    fn native_size_is_default() {
        assert!((interface_scale() - 1.0).abs() < f64::EPSILON);
        assert_eq!(scaled(20), 20);
    }
}
