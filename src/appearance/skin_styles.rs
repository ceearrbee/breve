//! Splits the base sheet per declaration into structure (every skin) and skin styles (Breve and
//! Aero only). A rule whose selector carries meaning stays whole in the structure. Pure functions.

use super::skin_css::{css_items, CssItem};

// Properties that style a surface: color, fill, shape, depth and motion. Any other property (size,
// margin, font, opacity) is structure.
const DRESS_PROPERTIES: &[&str] = &[
    "color",
    "background",
    "background-color",
    "background-image",
    "border",
    "border-top",
    "border-bottom",
    "border-left",
    "border-right",
    "border-color",
    "border-radius",
    "box-shadow",
    "outline",
    "outline-color",
    "outline-offset",
    "caret-color",
    "transform",
    "transition",
    "animation",
    "animation-delay",
    "animation-name",
];

// Class tokens whose color or shape carries meaning (sender, badge, poll bar, presence, quote
// colors, bubble fill). A rule with one stays whole in the structure. A trailing `*` matches a
// prefix, a trailing `#` a run of digits (`sender-c3`).
const MEANING_TOKENS: &[&str] = &[
    "sender-c#",
    "sender-ring-#",
    "space-c#",
    "space-dot",
    "space-badge",
    "space-chip",
    "space-pinned",
    "spaces-rail",
    "unread-badge",
    "unread-divider",
    "has-mentions",
    "mention",
    "mention-bar",
    "requests-count",
    "trust-warning",
    "send-error",
    "poll",
    "poll-answer",
    "poll-bar",
    "poll-check",
    "voice-bar",
    "voice-dot",
    "voice-wave",
    "presence",
    "presence-pill",
    "backfill-pill",
    "mention-row",
    "online",
    "away",
    "busy",
    "offline",
    "call-pill",
    "call-here",
    "home-call",
    "roster-call-mark",
    "recency-*",
    "activity-step-#",
    "new-activity",
    "room-open-apart",
    "style-bubbles",
    "from-me",
    "composer-box",
    "own",
    "mine",
    "reply-quote",
    "quote-block",
    "code-scroller",
    "notice-mark",
    "drop-target",
    "room-drop-target",
    "drop-hint",
    "pane-drop-hint",
    "color-swatch",
    "room-avatar",
    "receipt-avatar",
    "typing-dot",
    "onboarding-spot",
    "onboarding-spotlight",
    "video-play-overlay",
    "directory-tag-ban",
    "directory-banner-ban",
    "video-controls",
    "upload-bar",
    "focused",
    "landed",
    "just-arrived",
    "recovery-key",
    "breve-fill-probe",
    "gif-star",
    // State the user must see: the open room, the active pane, the row Tab accepts, the message a
    // reply goes to, and a bot notice.
    "room-current",
    "room-open",
    "pane-active",
    "completion-selected",
    "reply-target",
    "notice",
    // A surface over an image or a video needs its own fill to read.
    "video-card",
    "video-card-meta",
    "video-player",
    "composer-input",
    "personal-message",
];

// Custom properties (`--x`) stay structure. A skin-style declaration that reads one still moves
// with the skin styles.
fn is_skin_style_property(name: &str) -> bool {
    DRESS_PROPERTIES.contains(&name.trim())
}

fn carries_meaning(selector: &str) -> bool {
    selector
        .split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_'))
        .any(|word| {
            MEANING_TOKENS.iter().any(|token| {
                if let Some(stem) = token.strip_suffix('*') {
                    word.len() > stem.len() && word.starts_with(stem)
                } else if let Some(stem) = token.strip_suffix('#') {
                    word.strip_prefix(stem).is_some_and(|rest| {
                        !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
                    })
                } else {
                    word == *token
                }
            })
        })
}

// Splits on `;` outside parentheses, trims, and drops empty declarations.
fn declarations(body: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (index, character) in body.char_indices() {
        match character {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ';' if depth == 0 => {
                out.push(&body[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    out.push(&body[start..]);
    out.into_iter()
        .map(str::trim)
        .filter(|declaration| !declaration.is_empty())
        .collect()
}

fn property_of(declaration: &str) -> &str {
    declaration.split(':').next().unwrap_or_default().trim()
}

/// Splits `css` into structure and skin styles, dropping comments. `@define-color` and `@keyframes`
/// stay in the structure, where meaning rules refer to them. A block at-rule such as `@media` keeps
/// its prelude in each half its body reached.
pub(super) fn split(css: &str) -> (String, String) {
    let mut structure = String::new();
    let mut styles = String::new();
    for item in css_items(css) {
        let (prelude, body) = match item {
            CssItem::Statement(statement) => {
                push_statement(&mut structure, statement);
                continue;
            }
            CssItem::Block { prelude, body } => (strip_comments(prelude), body),
        };
        let prelude = prelude.trim();
        if prelude.starts_with("@keyframes") {
            push_rule(&mut structure, prelude, body.trim());
        } else if prelude.starts_with('@') {
            let (inner_structure, inner_styles) = split(body);
            push_rule(&mut structure, prelude, &inner_structure);
            push_rule(&mut styles, prelude, &inner_styles);
        } else {
            split_rule(prelude, &strip_comments(body), &mut structure, &mut styles);
        }
    }
    (structure, styles)
}

// Puts the selectors that carry meaning whole in the structure and splits the rest by property.
fn split_rule(prelude: &str, body: &str, structure: &mut String, styles: &mut String) {
    let (meaning, plain): (Vec<&str>, Vec<&str>) = prelude
        .split(',')
        .map(str::trim)
        .filter(|selector| !selector.is_empty())
        .partition(|selector| carries_meaning(selector));
    let all = declarations(body);
    push_rule(structure, &meaning.join(",\n"), &join(&all));
    let (worn, kept): (Vec<&str>, Vec<&str>) = all
        .into_iter()
        .partition(|declaration| is_skin_style_property(property_of(declaration)));
    let plain = plain.join(",\n");
    push_rule(structure, &plain, &join(&kept));
    push_rule(styles, &plain, &join(&worn));
}

// Removes `/* */` comments so a comment never joins the declaration after it.
fn strip_comments(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(open) = rest.find("/*") {
        out.push_str(&rest[..open]);
        rest = rest[open + 2..]
            .find("*/")
            .map_or("", |end| &rest[open + 2 + end + 2..]);
    }
    out.push_str(rest);
    out
}

fn join(declarations: &[&str]) -> String {
    use std::fmt::Write as _;
    declarations
        .iter()
        .fold(String::new(), |mut out, declaration| {
            let _ = writeln!(out, "  {declaration};");
            out
        })
}

fn push_statement(half: &mut String, statement: &str) {
    half.push_str(statement.trim());
    half.push('\n');
}

fn push_rule(half: &mut String, prelude: &str, body: &str) {
    if prelude.is_empty() || body.trim().is_empty() {
        return;
    }
    half.push_str(prelude);
    half.push_str(" {\n");
    half.push_str(body);
    if !body.ends_with('\n') {
        half.push('\n');
    }
    half.push_str("}\n");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_splits_size_from_fill() {
        let (structure, styles) =
            split(".room-info { min-height: 28px; border-bottom: 1px solid red; padding: 0 8px; }");
        assert!(structure.contains("min-height: 28px;"));
        assert!(structure.contains("padding: 0 8px;"));
        assert!(!structure.contains("border-bottom"));
        assert!(styles.contains(".room-info {"));
        assert!(styles.contains("border-bottom: 1px solid red;"));
        assert!(!styles.contains("min-height"));
    }

    #[test]
    fn meaningful_rule_goes_to_structure() {
        let (structure, styles) =
            split(".message-sender.sender-c3 { color: @sender_c3; padding: 1px; }\n.unread-badge { background-color: @breve_fill; border-radius: 99px; }");
        assert!(structure.contains("color: @sender_c3;"));
        assert!(structure.contains("background-color: @breve_fill;"));
        assert!(structure.contains("border-radius: 99px;"));
        assert!(styles.trim().is_empty(), "{styles}");
    }

    #[test]
    fn prefix_token_matches_family_only() {
        assert!(carries_meaning(".row.recency-fresh"));
        assert!(carries_meaning(".message-sender.sender-c0"));
        assert!(!carries_meaning(".message-sender"), "bare stem no member");
        assert!(carries_meaning(".activity-step-7 label"));
        assert!(!carries_meaning(".pollster"));
        // The pill of a history load is round in every skin.
        assert!(carries_meaning(".backfill-pill"));
        // The new-mention mark carries meaning and every skin keeps it.
        assert!(carries_meaning(".mention-tray .mention-row.unseen"));
        assert!(!carries_meaning(".roster-name"));
        assert!(carries_meaning(".poll-bar"));
        // `mention` matches a whole word and not `mentions-button`.
        assert!(!carries_meaning(".mentions-button"));
    }

    #[test]
    fn comma_group_splits_per_selector() {
        let (structure, styles) =
            split(".unread-badge,\n.home-list > row { outline: 2px solid red; padding: 1px; }");
        assert!(structure.contains(".unread-badge {\n  outline: 2px solid red;"));
        assert!(structure.contains(".home-list > row {\n  padding: 1px;"));
        assert!(styles.contains(".home-list > row {\n  outline: 2px solid red;"));
        assert!(!styles.contains(".unread-badge"));
    }

    #[test]
    fn comment_between_selectors_is_dropped() {
        let (structure, styles) = split(".a,\n/* the old way,\n a note */\n.b { color: red; }");
        assert_eq!(styles, ".a,\n.b {\n  color: red;\n}\n");
        assert!(structure.is_empty());
    }

    #[test]
    fn comment_in_body_is_dropped() {
        let (structure, styles) =
            split(".row { /* the wash */ background-color: red; /* size */ padding: 1px; }");
        assert!(styles.contains("background-color: red;"), "{styles}");
        assert!(structure.contains("padding: 1px;"));
        assert!(!structure.contains("wash") && !styles.contains("wash"));
    }

    #[test]
    fn visible_states_stay_in_gnome() {
        let base = super::super::sheets::base_css();
        for selector in [
            ".room-current",
            ".completion-selected",
            ".reply-target",
            ".video-card-meta",
            ".room-drop-target",
        ] {
            assert!(base.contains(selector), "{selector} missing");
        }
    }

    #[test]
    fn style_only_rule_no_structure() {
        let (structure, styles) = split(".breve-main { background-color: @view_bg_color; }");
        assert!(structure.trim().is_empty(), "{structure}");
        assert!(styles.contains("background-color: @view_bg_color;"));
    }

    #[test]
    fn structure_only_rule_no_style() {
        let (structure, styles) = split(".gutter { min-width: 48px; opacity: 0.78; }");
        assert!(
            structure.contains("opacity: 0.78;"),
            "an opacity is structure"
        );
        assert!(styles.trim().is_empty(), "{styles}");
    }

    #[test]
    fn statements_keyframes_in_structure() {
        let css = "@define-color breve_fill @accent_bg_color;\n\
                   @keyframes badge-in { from { transform: scale(0); } to { transform: none; } }\n\
                   :root { --dim-opacity: 78%; }";
        let (structure, styles) = split(css);
        assert!(structure.contains("@define-color breve_fill @accent_bg_color;"));
        assert!(structure.contains("@keyframes badge-in {"));
        assert!(structure.contains("transform: scale(0);"));
        assert!(structure.contains("--dim-opacity: 78%;"));
        assert!(styles.trim().is_empty(), "{styles}");
    }

    #[test]
    fn block_prelude_in_both_halves() {
        let (structure, styles) =
            split("@media (min-width: 9px) { .row { padding: 2px; color: red; } }");
        assert!(structure.starts_with("@media (min-width: 9px) {"));
        assert!(structure.contains("padding: 2px;"));
        assert!(styles.starts_with("@media (min-width: 9px) {"));
        assert!(styles.contains("color: red;"));
    }

    #[test]
    fn parens_keep_semicolons_and_commas() {
        assert_eq!(
            declarations("box-shadow: 0 0 0 1px alpha(currentColor, 0.15); padding: 1px"),
            [
                "box-shadow: 0 0 0 1px alpha(currentColor, 0.15)",
                "padding: 1px"
            ]
        );
        assert_eq!(declarations("  ;  ; "), Vec::<&str>::new());
    }

    #[test]
    fn comments_drop_unbalanced_takes_rest() {
        let (structure, styles) = split("/* note */ .a { padding: 1px; color: red;");
        assert!(structure.contains("padding: 1px;"));
        assert!(styles.contains("color: red;"));
        assert!(!structure.contains("note"));
        assert_eq!(split(""), (String::new(), String::new()));
        assert_eq!(split("   /* only */  "), (String::new(), String::new()));
    }

    #[test]
    fn skin_styles_follow_window_room() {
        use super::super::sheets::skin_styles_css;
        let gnome = skin_styles_css("gnome");
        let breve = skin_styles_css("breve");
        assert!(breve.len() > gnome.len(), "Breve adds chrome");
        assert!(breve.contains(".breve-main"), "Breve-only surface");
        assert!(!gnome.contains(".breve-main"), "{gnome}");
        assert!(gnome.contains(".room-skin-breve .message-list"));
        assert!(gnome.contains(".room-skin-aero .message-list"));
        assert!(!gnome.contains(".room-skin-gnome"));
        assert_eq!(skin_styles_css("aero"), breve, "Aero matches Breve");
        assert_eq!(skin_styles_css("marble"), gnome, "unknown skin is stock");
        // Every conversation rule is scoped. A bare log rule would reach a GNOME room.
        for line in gnome.lines().filter(|line| line.contains(".message-list")) {
            assert!(line.trim_start().starts_with(".room-skin-"), "{line}");
        }
    }

    #[test]
    fn base_structure_no_surface_styles() {
        let base = super::super::sheets::base_css();
        assert!(
            !base.contains("background-color: @view_bg_color"),
            "surface not in base"
        );
        assert!(base.contains("min-height: calc(28px"), "info line size");
    }

    #[test]
    fn base_sheet_splits_without_loss() {
        let source = super::super::sheets::STYLE;
        let (structure, styles) = split(source);
        let count = |css: &str| css.matches(';').count();
        let mut uncommented = String::new();
        let mut rest = source;
        while let Some(open) = rest.find("/*") {
            uncommented.push_str(&rest[..open]);
            rest = rest[open..]
                .find("*/")
                .map_or("", |end| &rest[open + end + 2..]);
        }
        uncommented.push_str(rest);
        // A last declaration without `;` gets one, which can only raise the count.
        assert!(count(&structure) + count(&styles) >= count(&uncommented));
        assert!(!styles.contains("@define-color"), "tokens in structure");
        assert!(styles.contains("background-color"), "base has skin styles");
    }
}
