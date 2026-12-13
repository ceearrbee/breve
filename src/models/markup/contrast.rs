//! Makes a `data-mx-color` from another client readable on the user's message surface.
//! [`readable`] keeps the hue and mixes toward white or black until the contrast reaches 3.

use gtk::pango;

// WCAG contrast ratio for large text. The AA ratio of 4.5 would change pure red on white.
const TARGET: f64 = 3.0;
// Lightest message surface in the dark scheme (a bubble), the hardest case.
const DARK_SURFACE: Rgb = Rgb(0.19, 0.19, 0.20);
// Darkest message surface in the light scheme.
const LIGHT_SURFACE: Rgb = Rgb(0.92, 0.92, 0.93);

#[derive(Debug, Clone, Copy, PartialEq)]
struct Rgb(f64, f64, f64);

impl Rgb {
    fn luminance(self) -> f64 {
        let channel = |c: f64| {
            if c <= 0.039_28 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(self.0) + 0.7152 * channel(self.1) + 0.0722 * channel(self.2)
    }

    fn mix(self, other: Self, t: f64) -> Self {
        let lerp = |a: f64, b: f64| a + (b - a) * t;
        Self(
            lerp(self.0, other.0),
            lerp(self.1, other.1),
            lerp(self.2, other.2),
        )
    }

    fn hex(self) -> String {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the channel is clamped to 0..=255 first"
        )]
        let byte = |c: f64| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!(
            "#{:02x}{:02x}{:02x}",
            byte(self.0),
            byte(self.1),
            byte(self.2)
        )
    }
}

fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (la, lb) = (a.luminance(), b.luminance());
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

// Pango draws the label, so its parser decides what counts as a color.
fn parse(value: &str) -> Option<Rgb> {
    let color = pango::Color::parse(value).ok()?;
    let channel = |c: u16| f64::from(c) / f64::from(u16::MAX);
    Some(Rgb(
        channel(color.red()),
        channel(color.green()),
        channel(color.blue()),
    ))
}

/// A value Pango can't parse is returned unchanged. The caller has already checked it is safe.
pub(super) fn readable(value: &str, dark: bool) -> String {
    let Some(color) = parse(value) else {
        return value.to_owned();
    };
    let (surface, toward) = if dark {
        (DARK_SURFACE, Rgb(1.0, 1.0, 1.0))
    } else {
        (LIGHT_SURFACE, Rgb(0.0, 0.0, 0.0))
    };
    if contrast(color, surface) >= TARGET {
        return value.to_owned();
    }
    (1..=10)
        .map(|step| color.mix(toward, f64::from(step) / 10.0))
        .find(|mixed| contrast(*mixed, surface) >= TARGET)
        .unwrap_or(toward)
        .hex()
}

#[cfg(test)]
mod tests {
    use super::{contrast, parse, readable, DARK_SURFACE, LIGHT_SURFACE, TARGET};

    #[test]
    fn readable_color_passes_unchanged() {
        assert_eq!(readable("#000000", false), "#000000");
        assert_eq!(readable("#ffffff", true), "#ffffff");
    }

    #[test]
    fn dark_text_lifted_on_dark() {
        let lifted = readable("#2a6fb0", true);
        assert_ne!(lifted, "#2a6fb0");
        let color = parse(&lifted).expect("a hex color");
        assert!(contrast(color, DARK_SURFACE) >= TARGET);
    }

    #[test]
    fn light_text_darkened_on_light() {
        let darkened = readable("yellow", false);
        let color = parse(&darkened).expect("a hex color");
        assert!(contrast(color, LIGHT_SURFACE) >= TARGET);
    }

    #[test]
    fn lift_keeps_hue() {
        let lifted = parse(&readable("#c0392b", true)).expect("a hex color");
        assert!(lifted.0 > lifted.1 && lifted.0 > lifted.2, "red stays red");
    }

    #[test]
    fn sender_color_with_contrast_unchanged() {
        assert_eq!(readable("#ff0000", false), "#ff0000");
    }

    #[test]
    fn unparsable_value_unchanged() {
        assert_eq!(readable("notacolor", true), "notacolor");
    }
}
