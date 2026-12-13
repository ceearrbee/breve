//! Accent tokens. `breve_fill` colors fills and `breve_ink` colors text and lines.
//! No sheet reads `@accent_color`, and a user stylesheet can override `@accent_bg_color` alone.

const NAMED_ACCENTS: &[(&str, &str)] = &[
    ("blue", "#3584e4"),
    ("teal", "#21858a"),
    ("green", "#3a944a"),
    ("orange", "#e0843a"),
    ("pink", "#c0508f"),
    ("purple", "#9141ac"),
];

// `None` for `"auto"` or an invalid spec, in which case the system accent applies.
fn accent_hex(spec: &str) -> Option<String> {
    let spec = spec.trim();
    if spec.is_empty() || spec == "auto" {
        return None;
    }
    if let Some((_, hex)) = NAMED_ACCENTS.iter().find(|(name, _)| *name == spec) {
        return Some((*hex).to_owned());
    }
    let body = spec.strip_prefix('#')?;
    if (body.len() == 3 || body.len() == 6) && body.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(format!("#{body}"))
    } else {
        None
    }
}

// libadwaita's dark foreground, for text on a light fill.
const DARK_FG: &str = "rgba(0, 0, 6, 0.8)";
const DARK_FG_RGB: [f64; 3] = [0.0, 0.0, 6.0];
const DARK_FG_ALPHA: f64 = 0.8;
const WHITE_FG: &str = "#ffffff";

fn channels(hex: &str) -> Option<[f64; 3]> {
    let body = hex.strip_prefix('#')?;
    let wide: String = match body.len() {
        3 => body.chars().flat_map(|c| [c, c]).collect(),
        6 => body.to_owned(),
        _ => return None,
    };
    let channel = |at: usize| {
        u8::from_str_radix(wide.get(at..at + 2)?, 16)
            .ok()
            .map(f64::from)
    };
    Some([channel(0)?, channel(2)?, channel(4)?])
}

fn luminance(rgb: [f64; 3]) -> f64 {
    let linear = |c: f64| {
        let c = c / 255.0;
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.0722f64.mul_add(
        linear(rgb[2]),
        0.2126f64.mul_add(linear(rgb[0]), 0.7152 * linear(rgb[1])),
    )
}

fn contrast(a: f64, b: f64) -> f64 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

// Contrast of white and of dark text on fill `rgb`. The translucent dark text mixes with it.
fn fg_contrasts(rgb: [f64; 3]) -> (f64, f64) {
    let fill = luminance(rgb);
    let mixed =
        [0, 1, 2].map(|i| rgb[i].mul_add(1.0 - DARK_FG_ALPHA, DARK_FG_RGB[i] * DARK_FG_ALPHA));
    (contrast(fill, 1.0), contrast(fill, luminance(mixed)))
}

fn accent_fg(hex: &str) -> &'static str {
    match channels(hex).map(fg_contrasts) {
        Some((white, dark)) if dark > white => DARK_FG,
        _ => WHITE_FG,
    }
}

/// Empty for `"auto"`. A chosen accent sets `breve_fill` and `--accent-bg-color`, which beat a
/// user stylesheet. Text on the fill uses the foreground with more contrast.
pub(super) fn accent_css(spec: &str) -> String {
    match accent_hex(spec) {
        None => String::new(),
        Some(hex) => {
            let fg = accent_fg(&hex);
            format!(
                "@define-color breve_fill {hex};\n\
                 @define-color breve_fill_fg {fg};\n\
                 @define-color accent_bg_color {hex};\n\
                 @define-color accent_fg_color {fg};\n\
                 :root {{ --accent-bg-color: {hex}; --accent-fg-color: {fg}; }}\n"
            )
        }
    }
}

/// Resolved accent fill for painting outside CSS, via a parentless `.breve-fill-probe` label.
pub(crate) fn fill_rgba() -> gtk::gdk::RGBA {
    use gtk::prelude::WidgetExt as _;
    let probe = gtk::Label::new(None);
    probe.add_css_class("breve-fill-probe");
    probe.color()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearance::sheets;
    use gtk::prelude::WidgetExt as _;

    fn hue(color: &gtk::gdk::RGBA) -> f32 {
        let [r, g, b] = [color.red(), color.green(), color.blue()].map(|c| c.clamp(0.0, 1.0));
        let delta = r.max(g).max(b) - r.min(g).min(b);
        if delta <= f32::EPSILON {
            return 0.0;
        }
        let sector = if r >= g && r >= b {
            ((g - b) / delta).rem_euclid(6.0)
        } else if g >= b {
            (b - r) / delta + 2.0
        } else {
            (r - g) / delta + 4.0
        };
        sector * 60.0
    }

    fn hue_gap(a: f32, b: f32) -> f32 {
        let gap = (a - b).abs() % 360.0;
        gap.min(360.0 - gap)
    }

    fn rgba(hex: &str) -> gtk::gdk::RGBA {
        gtk::gdk::RGBA::parse(hex).expect("a valid color")
    }

    fn every_sheet() -> Vec<(String, String)> {
        let mut sheets = vec![
            ("base".to_owned(), sheets::base_css()),
            (
                "tint".to_owned(),
                include_str!("../style-tint.css").to_owned(),
            ),
            ("hc".to_owned(), sheets::hc_css(true).to_owned()),
            ("dark".to_owned(), sheets::dark_css("breve", true, false)),
            (
                "scoped".to_owned(),
                crate::appearance::skin_css::scoped_skins_css(false),
            ),
        ];
        for id in sheets::SKIN_IDS {
            sheets.push(((*id).to_owned(), sheets::skin_css(id, false)));
        }
        sheets
    }

    // 3:1 is the WCAG AA contrast for bold text and controls.
    #[test]
    fn each_accent_picks_contrasting_foreground() {
        for (name, hex) in NAMED_ACCENTS {
            let (white, dark) = fg_contrasts(channels(hex).expect("a valid hex"));
            let chosen = if accent_fg(hex) == WHITE_FG {
                white
            } else {
                dark
            };
            assert!(chosen >= white.max(dark), "{name}: {white:.2} / {dark:.2}");
            assert!(chosen >= 3.0, "{name}: {chosen:.2}");
            assert!(accent_css(name).contains(&format!("accent_fg_color {};", accent_fg(hex))));
        }
        // White on orange is 2.8:1.
        assert_eq!(accent_fg("#e0843a"), DARK_FG);
        assert_eq!(accent_fg("#9141ac"), WHITE_FG);
    }

    #[test]
    fn custom_color_picks_contrasting_foreground() {
        assert_eq!(accent_fg("#ffff00"), DARK_FG);
        assert_eq!(accent_fg("#ff0"), DARK_FG);
        assert_eq!(accent_fg("#000080"), WHITE_FG);
        assert!(accent_css("#fafafa").contains(&format!("--accent-fg-color: {DARK_FG};")));
        assert!(accent_css("#102030").contains("--accent-fg-color: #ffffff;"));
    }

    #[test]
    fn black_on_white_contrast() {
        let ratio = contrast(luminance([0.0; 3]), luminance([255.0; 3]));
        assert!((ratio - 21.0).abs() < 0.01, "{ratio}");
        assert_eq!(channels("#abc"), channels("#aabbcc"));
        assert_eq!(channels("#abcd"), None);
    }

    #[test]
    fn named_accent_matches_tint() {
        let tints = include_str!("../style-tint.css");
        for (name, hex) in NAMED_ACCENTS {
            let rule = format!("@define-color tint_{name} {hex};");
            assert!(tints.contains(&rule), "{rule} not in tint");
        }
    }

    #[test]
    fn auto_bad_accent_empty_css() {
        assert!(accent_css("auto").is_empty());
        assert!(accent_css("").is_empty());
        assert!(accent_css("not-a-colour").is_empty());
        assert!(accent_css("#xyz").is_empty());
        assert!(accent_css("#12").is_empty());
    }

    #[test]
    fn accent_sets_breve_fill_variable() {
        let teal = accent_css("teal");
        assert!(teal.contains("@define-color breve_fill #21858a;"), "{teal}");
        assert!(teal.contains("--accent-bg-color: #21858a;"), "{teal}");
        assert!(!teal.contains("accent_color #"), "{teal}");
        assert!(accent_css("#ff8800").contains("breve_fill #ff8800;"));
        assert!(accent_css("#abc").contains("breve_fill #abc;"));
    }

    #[test]
    fn no_sheet_reads_desktop_accent() {
        for (name, css) in every_sheet() {
            assert!(!css.contains("@accent_color"), "{name} reads @accent_color");
            let reads = css.matches("@accent_bg_color").count();
            let allowed = usize::from(name == "base");
            assert_eq!(reads, allowed, "{name} reads @accent_bg_color");
        }
    }

    fn user_tint(display: &gtk::gdk::Display, hex: &str) {
        let provider = gtk::CssProvider::new();
        provider.load_from_string(&format!("@define-color accent_bg_color {hex};"));
        gtk::style_context_add_provider_for_display(
            display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_USER,
        );
    }

    fn sheet(display: &gtk::gdk::Display, css: &str, priority: u32) {
        let provider = gtk::CssProvider::new();
        provider.load_from_string(css);
        gtk::style_context_add_provider_for_display(display, &provider, priority);
    }

    fn color_of(classes: &[&str]) -> gtk::gdk::RGBA {
        let label = gtk::Label::new(Some("probe"));
        for class in classes {
            label.add_css_class(class);
        }
        label.color()
    }

    #[test]
    fn own_name_takes_tint_hue() {
        skip_without_gtk!();
        let display = gtk::gdk::Display::default().expect("a display");
        sheet(
            &display,
            &sheets::base_css(),
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        user_tint(&display, "#cf6e0c");
        let own = color_of(&["message-sender", "own"]);
        let gap = hue_gap(hue(&own), hue(&rgba("#cf6e0c")));
        assert!(gap < 12.0, "{own}: {gap} degrees off");
    }

    #[test]
    fn chosen_accent_beats_tint_hue() {
        skip_without_gtk!();
        let display = gtk::gdk::Display::default().expect("a display");
        sheet(
            &display,
            &sheets::base_css(),
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        sheet(
            &display,
            &accent_css("teal"),
            crate::appearance::providers::Layer::Accent.priority(),
        );
        user_tint(&display, "#cf6e0c");
        sheet(
            &display,
            ".probe-stock { color: var(--accent-bg-color); }",
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        let teal = hue(&rgba("#21858a"));
        let own = color_of(&["message-sender", "own"]);
        assert!(hue_gap(hue(&own), teal) < 12.0, "own name {own}");
        let stock = color_of(&["probe-stock"]);
        assert!(hue_gap(hue(&stock), teal) < 12.0, "a stock widget {stock}");
    }

    #[test]
    fn fill_for_code_follows_tint() {
        skip_without_gtk!();
        let display = gtk::gdk::Display::default().expect("a display");
        sheet(
            &display,
            &sheets::base_css(),
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        user_tint(&display, "#cf6e0c");
        let fill = fill_rgba();
        assert!(
            hue_gap(hue(&fill), hue(&rgba("#cf6e0c"))) < 2.0,
            "fill {fill}"
        );
    }
}
