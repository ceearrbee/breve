// Rules of `css` with comments removed, lower case, one string each.
fn rules(css: &str) -> Vec<String> {
    let mut plain = String::new();
    let mut rest = css;
    while let Some(open) = rest.find("/*") {
        plain.push_str(&rest[..open]);
        let body = open + 2;
        rest = rest[body..]
            .find("*/")
            .map_or("", |close| &rest[body + close + 2..]);
    }
    plain.push_str(rest);
    plain
        .to_lowercase()
        .split('}')
        .map(|rule| rule.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect()
}

// A smooth endless animation redraws its window on every frame, while a stepped one redraws
// only at each step. GTK applies the timing function to the whole cycle, which makes a few
// steps enough.
#[test]
fn each_endless_animation_steps() {
    let sheets = [
        super::STYLE,
        include_str!("../../style-dark.css"),
        include_str!("../../style-hc.css"),
        include_str!("../../style-tint.css"),
    ]
    .into_iter()
    .chain(super::SKINS.iter().map(|(_, css)| *css))
    .chain(super::SKIN_DARK.iter().map(|(_, css)| *css));
    for rule in sheets.flat_map(rules) {
        if rule.contains("animation") && rule.contains("infinite") {
            assert!(rule.contains("steps("), "infinite without steps: {rule}");
        }
    }
}

#[test]
fn rules_span_lines_skip_comments() {
    let found = rules("/* infinite */ .a {\n  animation:\n    b 1s\n    INFINITE ease;\n}");
    assert!(
        found[0].contains("animation: b 1s infinite ease;"),
        "{found:?}"
    );
    assert!(!found[0].contains("/*"), "{found:?}");
    let odd = rules(".a { animation: x 1s infinite; /*/ steps( */ }");
    assert!(!odd[0].contains("steps("), "{odd:?}");
}

#[test]
fn room_skin_falls_back() {
    use super::effective_room_skin;

    assert_eq!(effective_room_skin(None, "breve"), Some("breve"));
    assert_eq!(effective_room_skin(None, "gnome"), None);
    assert_eq!(effective_room_skin(Some("aero"), "breve"), Some("aero"));
    // A tab with no class is plain, even in a skinned window.
    assert_eq!(effective_room_skin(Some("gnome"), "breve"), None);
    assert_eq!(effective_room_skin(Some("marble"), "breve"), None);
    assert_eq!(effective_room_skin(None, "marble"), None);
}

// Color and skin share one provider with selectors of equal weight, so sheet order decides.
#[test]
fn conversation_color_overrides_its_skin() {
    let sheet = format!(
        "{}{}",
        super::super::skin_css::scoped_skins_css(false),
        include_str!("../../style-tint.css")
    );
    let tint = sheet
        .find(".room-tint-blue .message-list")
        .expect("the colour paints the log");
    let rule = sheet
        .find(".room-skin-aero .message-list")
        .expect("the aero skin paints the log");
    assert!(rule < tint, "aero beats the tint");
}

#[test]
fn base_skin_not_per_room() {
    assert!(!super::SKIN_IDS.contains(&super::PLAIN_SKIN));
    assert_eq!(
        super::room_skin_class("breve").as_deref(),
        Some("room-skin-breve")
    );
    assert!(super::room_skin_class("gnome").is_none());
    assert!(super::room_skin_class("").is_none());
    assert_eq!(super::tint_class("teal").as_deref(), Some("room-tint-teal"));
    assert!(super::tint_class("chartreuse").is_none());
}

use super::*;
use crate::settings::StoredChoice as _;

#[test]
fn small_controls_under_44px_tall() {
    use gtk::prelude::*;

    skip_without_gtk!();
    crate::home::figures::load_style();
    for (outer, class) in [
        ("messages", "reaction"),
        ("expression-popover", "emoji-button"),
        ("message-actions", "flat"),
        ("composer", "flat"),
        ("roster-heading", "heading-sort"),
    ] {
        let window = gtk::Window::new();
        let host = gtk::Box::new(gtk::Orientation::Vertical, 0);
        host.add_css_class(outer);
        let button = gtk::Button::with_label("a");
        button.add_css_class(class);
        host.append(&button);
        window.set_child(Some(&host));
        let height = button.measure(gtk::Orientation::Vertical, -1).0;
        window.destroy();
        assert!(height < 44, "{class} in {outer}: {height}px");
    }
}

// GTK drops a property it can't read. Only a parsing error reveals it.
#[test]
fn shipped_stylesheets_parse_cleanly() {
    skip_without_gtk!();
    let base = base_css();
    for (name, css) in [
        ("base_css", base.as_str()),
        ("style", STYLE),
        ("style-hc.css", include_str!("../../style-hc.css")),
        ("style-dark.css", include_str!("../../style-dark.css")),
        ("skins/breve.css", include_str!("../../skins/breve.css")),
        ("skins/aero.css", include_str!("../../skins/aero.css")),
        (
            "skins/aero-dark.css",
            include_str!("../../skins/aero-dark.css"),
        ),
    ] {
        let provider = gtk::CssProvider::new();
        let errors = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        provider.connect_parsing_error(glib::clone!(
            #[strong]
            errors,
            move |_, section, error| {
                errors.borrow_mut().push(format!("{section}: {error}"));
            }
        ));
        provider.load_from_string(css);
        assert!(
            errors.borrow().is_empty(),
            "{name} parse errors: {:#?}",
            errors.borrow()
        );
    }
    for hc in [false, true] {
        for css in [dark_css("breve", true, hc), dark_css("aero", true, hc)] {
            let provider = gtk::CssProvider::new();
            let errors = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            provider.connect_parsing_error(glib::clone!(
                #[strong]
                errors,
                move |_, section, error| {
                    errors.borrow_mut().push(format!("{section}: {error}"));
                }
            ));
            provider.load_from_string(&css);
            assert!(
                errors.borrow().is_empty(),
                "hc={hc} parse errors: {:#?}",
                errors.borrow()
            );
        }
    }
}

#[test]
fn dark_palette_skips_staging() {
    let staging = include_str!("../../style-dark.css");
    let aero = dark_css("aero", true, false);
    assert!(aero.contains("@define-color aero_"), "{aero}");
    assert!(!aero.contains(staging), "the staging sheet loaded");
    assert!(aero.contains("@define-color sender_c0"));
    assert!(aero.contains("@define-color breve_ink"));
    let breve = dark_css("breve", true, false);
    assert!(breve.contains(staging));
    assert!(breve.contains("@define-color aero_"), "aero palette");
    assert!(dark_css("aero", false, false).is_empty());
}

#[test]
fn dark_palette_only_colors() {
    for (id, css) in SKIN_DARK {
        let (chrome, chat) = super::super::skin_css::partition_skin(css);
        for line in format!("{chrome}{chat}")
            .lines()
            .filter(|l| !l.trim().is_empty())
        {
            assert!(line.starts_with("@define-color "), "{id}: {line}");
        }
    }
}

#[test]
fn scene_skin_names_fade() {
    let palettes = super::super::skin_css::palettes_css();
    for skin in SCENE_SKINS {
        assert!(
            palettes.contains(&format!("@define-color {skin}_scene_fade ")),
            "{skin}: no scene fade"
        );
    }
}

#[test]
fn depth_skin_off_high_contrast() {
    let rules = |css: String| css.contains('{');
    assert!(rules(skin_css("aero", false)));
    assert!(!rules(skin_css("aero", true)));
    assert!(rules(skin_css("breve", true)));
}

#[test]
fn staging_only_in_dark() {
    assert!(dark_css("breve", false, false).is_empty());
    assert!(dark_css("breve", false, true).is_empty());
    let dark = dark_css("breve", true, false);
    assert!(dark.contains("@define-color breve_ink"));
    assert!(dark.contains("--dim-opacity"));
    assert!(!dark.contains(".spaces-rail"));
    assert!(!dark.contains(".composer"));
    // The dark sender palette redefines the tokens, which the name and avatar ring follow.
    assert!(dark.contains("@define-color sender_c0"));
    let hc = dark_css("breve", true, true);
    assert!(hc.contains("@define-color breve_ink"));
    assert!(!hc.contains("style-bubbles"));
}

#[test]
fn identity_palettes_declared_once() {
    let base = base_css();
    for i in 0..8 {
        for set in ["sender", "space"] {
            let token = format!("{set}_c{i}");
            assert!(
                base.contains(&format!("@define-color {token} #")),
                "{token} undeclared"
            );
            assert!(base.contains(&format!("@{token}")), "{token} unreferenced");
        }
    }
    // The dark sheet retints the sender palette instead of hard-coding it.
    let dark = dark_css("breve", true, false);
    assert!(dark.contains("@define-color sender_c0 #"));
    assert!(
        !dark.contains(".message-sender.sender-c0"),
        "dark sheet restates token"
    );
    for sheet in [STYLE, include_str!("../../style-dark.css")] {
        assert!(!sheet.contains("@define-color sender_c"));
    }
}

// `GtkSourceView` paints its own background on the textview and text nodes. Only the base
// sheet loads under every theme, so the rule that clears it lives there.
#[test]
fn base_clears_sourceview_background() {
    let base = STYLE;
    assert!(
        base.contains(".composer-input textview"),
        "SourceView background cleared"
    );
    // The selector appears twice, for the textview and its text node. The declarations follow the
    // last one.
    let rule = base
        .rsplit(".composer-input textview")
        .next()
        .expect("rule follows the selector");
    assert!(rule.starts_with(" text {"));
    assert!(rule.contains("background-color: transparent"));
}

// A white wash under light text fails contrast in dark mode, so the dark palette redefines it.
#[test]
fn aero_hover_wash_dark_palette() {
    let light = include_str!("../../skins/aero.css");
    let dark = include_str!("../../skins/aero-dark.css");
    let rules = light.split("@define-color").last().unwrap_or_default();
    assert!(
        !rules.contains("background-color: alpha(#ffffff"),
        "no literal white wash"
    );
    for token in ["aero_hover_wash", "aero_hover_wash_strong"] {
        assert!(dark.contains(&format!("@define-color {token} ")), "{token}");
    }
}

// An arrow hidden at rest also shows for keyboard focus and an open branch, besides hover.
#[test]
fn tree_arrow_shows_without_pointer() {
    for reveal in [
        "row:focus-within treeexpander > expander",
        "row:selected treeexpander > expander",
        "treeexpander > expander:checked",
    ] {
        assert!(STYLE.contains(reveal), "{reveal}");
    }
}

// The style scheme also paints a near-black foreground, so the base sheet sets the ink and the
// caret to `@view_fg_color` under every theme.
#[test]
fn base_sets_composer_ink() {
    let base = STYLE;
    let rule = base
        .rsplit(".composer-input textview")
        .next()
        .expect("rule follows the selector");
    assert!(rule.contains("color: @view_fg_color"));
    assert!(rule.contains("caret-color: @view_fg_color"));
}

#[test]
fn space_rail_marks_current_space() {
    for index in 0..8 {
        let rule = rule_body(
            STYLE,
            &format!(".spaces-rail button.space-c{index}:checked avatar"),
        )
        .expect("a ring for each space color");
        assert!(rule.contains(&format!("outline: 2px solid @space_c{index}")));
    }
    let glyph = rule_body(STYLE, ".spaces-rail button:checked:not(.rail-fold)")
        .expect("a rule for a selected filter");
    assert!(glyph.contains("color: @breve_ink"));
    let hc = hc_css(true);
    assert!(hc.contains(".spaces-rail button.space-c0 avatar"));
    let ring = rule_body(hc, ".spaces-rail button:checked avatar").expect("an HC ring");
    assert!(ring.contains("outline-color: @window_fg_color"));
}

#[test]
fn status_line_is_italic() {
    for selector in ["entry.personal-message", ".partner-status"] {
        let rule = rule_body(STYLE, selector).expect("a status rule");
        assert!(rule.contains("font-style: italic"), "{selector}");
    }
    let partner = rule_body(STYLE, ".partner-status").expect("a status rule");
    assert!(partner.contains("opacity: var(--dim-opacity)"));
}

#[test]
fn high_contrast_drops_room_picture() {
    let hc = hc_css(true);
    for selector in [".chat-canvas", ".room-header"] {
        let rule = rule_body(hc, selector).expect("a rule");
        assert!(rule.contains("background-image: none"), "{selector}");
    }
}

#[test]
fn hc_css_needs_high_contrast() {
    assert!(hc_css(false).is_empty());
    assert!(hc_css(true).contains(".message-sender.sender-c0"));
}

#[test]
fn skin_css_empty_for_gnome() {
    assert!(!skin_css("gnome", false).contains('{'));
    assert!(!skin_css("nonsense", false).contains('{'));
    assert!(skin_css("breve", false).contains('{'));
    assert!(skin_css("aero", false).contains('{'));
}

#[test]
fn old_skin_names_map() {
    assert_eq!(canonical_skin("soft"), "gnome");
    assert_eq!(canonical_skin("terminal"), "breve");
    assert_eq!(canonical_skin("aero"), "aero");
    assert_eq!(canonical_skin("gnome"), "gnome");
    assert_eq!(canonical_skin("marble"), "marble");
    assert_eq!(canonical_room_skin("soft"), Some("gnome"));
    assert_eq!(canonical_room_skin("terminal"), None);
    assert_eq!(canonical_room_skin("breve"), Some("breve"));
}

#[test]
fn skin_font_yields_to_choice() {
    assert_eq!(effective_font("aero", "atkinson", false), "selawik");
    assert_eq!(effective_font("aero", "atkinson", true), "atkinson");
    assert_eq!(effective_font("breve", "atkinson", false), "atkinson");
    assert!(font_css("selawik", "", "").contains("\"Selawik\""));
}

#[test]
fn system_css_empty_else_generic() {
    assert!(font_css("system", "", "Cantarell").is_empty());
    assert!(font_css("atkinson", "", "").contains("Atkinson Hyperlegible"));
    assert!(font_css("atkinson", "", "")
        .trim_end()
        .ends_with("sans-serif; }"));
    assert!(font_css("sans", "", "")
        .trim_end()
        .ends_with("sans-serif; }"));
    assert!(font_css("serif", "", "").contains("serif; }"));
    assert!(font_css("mono", "", "").contains("monospace; }"));
}

#[test]
fn emoji_font_joins_family_list() {
    let atkinson = font_css("atkinson", "Noto Color Emoji", "Cantarell");
    assert!(
        atkinson.contains("\"Cantarell\", \"Noto Color Emoji\", sans-serif"),
        "{atkinson}"
    );
    let system = font_css("system", "Noto Color Emoji", "Inter Display");
    assert_eq!(
        system.trim_end(),
        "window { font-family: \"Inter Display\", \"Noto Color Emoji\"; }"
    );
    assert!(font_css("system", "Noto Color Emoji", "").is_empty());
}

#[test]
fn chosen_family_first() {
    assert_eq!(
        font_css("Inter Display", "", "Cantarell").trim_end(),
        "window { font-family: \"Inter Display\", sans-serif; }"
    );
    assert_eq!(
        font_css("Inter", "Noto Color Emoji", "Cantarell").trim_end(),
        "window { font-family: \"Inter\", \"Noto Color Emoji\", sans-serif; }"
    );
    assert!(font_css("", "", "Cantarell").is_empty());
    assert!(font_css("\";{}", "", "Cantarell").is_empty());
}

#[test]
fn font_css_plus_and_parens_survive() {
    assert_eq!(
        font_css("M+ 1p", "", "Cantarell").trim_end(),
        "window { font-family: \"M+ 1p\", sans-serif; }"
    );
    assert!(font_css("sans", "Noto Color Emoji (Beta)", "").contains("(Beta)"));
    let odd = font_css("a\"b\\c", "", "Cantarell");
    assert!(odd.contains("\"abc\""), "{odd}");
}

#[test]
fn family_name_cannot_close_rule() {
    let hostile = font_css("sans", "X\"; } * { color: red; } window { a: \"", "");
    assert_eq!(hostile.matches('{').count(), 1, "{hostile}");
    assert!(!hostile.contains("color: red"), "{hostile}");
}

#[test]
fn motion_css_empty_enabled() {
    assert!(motion_css(true).is_empty());
    assert!(motion_css(false).contains("transition: none"));
    assert!(motion_css(false).contains("transform: none"));
}

#[test]
fn compact_density_adds_no_table() {
    assert_eq!(
        density_css(Density::Compact),
        format!("{IRC_ROW_SPACING}{AUX_ROW_SPACING}")
    );
    assert!(density_css(Density::Comfortable).contains("padding"));
    assert!(density_css(Density::Dense).contains("padding"));
}

// Body of the first rule that starts a line with `selector`, alone or heading a comma group.
fn rule_body<'a>(css: &'a str, selector: &str) -> Option<&'a str> {
    let start = css.match_indices(selector).map(|(at, _)| at).find(|&at| {
        let tail = &css[at + selector.len()..];
        (at == 0 || css[..at].ends_with('\n')) && (tail.starts_with(" {") || tail.starts_with(','))
    })?;
    let rule = &css[start..];
    let rule = &rule[rule.find('{')?..];
    Some(&rule[..rule.find('}')?])
}

// `property` in px at the native size, from the first rule that starts a line with `selector`.
fn rule_px(css: &str, selector: &str, property: &str) -> Option<u32> {
    let rule = rule_body(css, selector)?;
    let value = &rule[rule.find(&format!("{property}:"))? + property.len() + 1..];
    let value = value.trim_start();
    let value = value.strip_prefix("calc(").unwrap_or(value);
    value[..value.find(|c: char| !c.is_ascii_digit())?]
        .parse()
        .ok()
}

#[test]
fn leader_gap_grows_with_density() {
    let base = STYLE;
    let gaps = |density: Density| {
        let css = density_css(density);
        let leader = rule_px(&css, ".message-row:not(.grouped)", "padding-top")
            .or_else(|| rule_px(base, ".message-row:not(.grouped)", "padding-top"))
            .expect("a leader gap");
        let bottom = rule_px(&css, ".message-row", "padding-bottom")
            .or_else(|| rule_px(base, ".message-row", "padding-bottom"))
            .expect("a row gap");
        (leader, bottom)
    };
    let dense = gaps(Density::Dense);
    let compact = gaps(Density::Compact);
    let comfortable = gaps(Density::Comfortable);
    assert_eq!(dense, (6, 1));
    assert_eq!(compact, (12, 2));
    assert_eq!(comfortable, (18, 3));
    for (leader, bottom) in [dense, compact, comfortable] {
        assert!(
            leader >= 4 * bottom.max(1),
            "leader {leader}, rows {bottom}"
        );
    }
    assert!(
        base.contains(".message-list > row {"),
        "row padding rule present"
    );
}

#[test]
fn aux_rows_override_message_padding() {
    for density in Density::ALL.iter().copied() {
        let css = density_css(density);
        assert!(
            css.contains(".message-row.aux-row"),
            "{density:?}: aux row padding"
        );
        assert!(
            css.contains(".message-row.has-gap:not(.grouped)"),
            "{density:?}: leader padding"
        );
    }
    // After the density table, which lets the overrides also win on source order.
    for density in [Density::Comfortable, Density::Dense] {
        let css = density_css(density);
        assert!(
            css.find(".message-row.aux-row") > css.find(".message-row:not(.grouped)"),
            "{density:?}: table after override"
        );
    }
}

#[test]
fn irc_rows_stay_one_line() {
    for density in Density::ALL.iter().copied() {
        let css = density_css(density);
        assert!(
            css.contains(".style-irc .message-row"),
            "{density:?}: IRC row rule"
        );
        let table_end = css.find(".style-irc").unwrap_or(0);
        assert!(
            table_end == css.len() - IRC_ROW_SPACING.len() - AUX_ROW_SPACING.len(),
            "{density:?}: IRC after table"
        );
    }
    let base = STYLE;
    assert!(
        !base.contains(".style-irc .message-row"),
        "IRC spacing in base"
    );
}
