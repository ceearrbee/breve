//! Splits a skin into a chrome half and a conversation half, and scopes the latter by class.
//! One skin stays one file and the split is computed. All functions are pure.

use super::sheets::{SKINS, YIELDS_TO_HIGH_CONTRAST};

// Class tokens that make a selector part of the conversation. Any other selector (buddy list,
// icon strip, Home, tab bar) is chrome, shared with the window.
const CHAT_TOKENS: &[&str] = &[
    "message-list",
    "message-row",
    "msg-body",
    "composer",
    "composer-input",
    "reaction",
    "url-preview",
    "date-divider",
    "code-scroller",
    "style-bubbles",
    "from-me",
    "media-caption",
    "reply-quote",
    "quote-block",
    "state-line",
    "tech-summary",
    "poll",
    "receipt-avatar",
    "room-header",
    "room-info",
    "time-gap",
    "composer-preview",
];

// Stock controls. A chrome rule containing one also goes under the room class, as a
// conversation contains controls too. The bars stay chrome.
const CONTROL_TOKENS: &[&str] = &[
    "button",
    "modelbutton",
    "entry",
    "spinbutton",
    "check",
    "radio",
    "switch",
    "scale",
    "progressbar",
    "levelbar",
    "scrollbar",
    "popover",
    "tooltip",
    "boxed-list",
    "card",
    "activatable",
];

// Window controls never appear in a conversation.
fn is_control_selector(selector: &str) -> bool {
    let words: Vec<&str> = selector
        .split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_'))
        .collect();
    !words.contains(&"windowcontrols") && words.iter().any(|word| CONTROL_TOKENS.contains(word))
}

/// Rules in `css` reduced to the selectors that [`is_control_selector`] keeps. At-rules are
/// skipped, and the chrome half has none besides its palette.
pub(super) fn control_rules(css: &str) -> String {
    let mut out = String::new();
    let mut rest = css;
    while let Some(brace) = rest.find('{') {
        let prelude = rest[..brace].rsplit(['}', ';']).next().unwrap_or_default();
        let (body, tail) = split_block(&rest[brace + 1..]);
        if !prelude.trim_start().starts_with('@') {
            let kept: Vec<&str> = prelude
                .split(',')
                .map(str::trim)
                .filter(|selector| is_control_selector(selector))
                .collect();
            push_block(&mut out, &kept.join(",\n"), body);
        }
        rest = tail;
    }
    out
}

// Matches whole identifiers, which keeps `composer` from matching `composer-shelf`.
fn is_chat_selector(selector: &str) -> bool {
    selector
        .split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_'))
        .any(|word| CHAT_TOKENS.contains(&word))
}

/// Splits `css` into chrome and conversation halves, sorting per selector. A mixed comma group goes
/// to both halves, and so does a statement at-rule such as `@define-color`. A block at-rule keeps
/// its prelude in each half that its body reached.
pub(super) fn partition_skin(css: &str) -> (String, String) {
    let mut chrome = String::new();
    let mut chat = String::new();
    for item in css_items(css) {
        match item {
            CssItem::Statement(statement) => {
                for half in [&mut chrome, &mut chat] {
                    half.push_str(statement);
                    half.push('\n');
                }
            }
            CssItem::Block { prelude, body } if prelude.trim_start().starts_with('@') => {
                let (inner_chrome, inner_chat) = partition_skin(body);
                push_block(&mut chrome, prelude, &inner_chrome);
                push_block(&mut chat, prelude, &inner_chat);
            }
            CssItem::Block { prelude, body } => {
                push_block(&mut chrome, &pick_selectors(prelude, false), body);
                push_block(&mut chat, &pick_selectors(prelude, true), body);
            }
        }
    }
    (chrome, chat)
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum CssItem<'a> {
    Statement(&'a str),
    /// A rule or a block at-rule. The body is the text between its braces.
    Block {
        prelude: &'a str,
        body: &'a str,
    },
}

/// Comments between items are skipped, and trailing text with no `{` or `;` is dropped.
pub(super) fn css_items(css: &str) -> impl Iterator<Item = CssItem<'_>> {
    let mut rest = css;
    std::iter::from_fn(move || loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix("/*") {
            let end = after.find("*/").map_or(after.len(), |index| index + 2);
            rest = &after[end..];
            continue;
        }
        let brace = rest.find('{');
        return match (brace, rest.find(';')) {
            (_, Some(semicolon)) if brace.is_none_or(|brace| semicolon < brace) => {
                let statement = &rest[..=semicolon];
                rest = &rest[semicolon + 1..];
                Some(CssItem::Statement(statement))
            }
            (Some(brace), _) => {
                let prelude = &rest[..brace];
                let (body, tail) = split_block(&rest[brace + 1..]);
                rest = tail;
                Some(CssItem::Block { prelude, body })
            }
            _ => None,
        };
    })
}

fn push_block(half: &mut String, prelude: &str, body: &str) {
    if prelude.trim().is_empty() || body.trim().is_empty() {
        return;
    }
    half.push_str(prelude.trim());
    half.push_str(" {");
    half.push_str(body);
    half.push_str("}\n");
}

fn pick_selectors(prelude: &str, chat: bool) -> String {
    prelude
        .split(',')
        .map(str::trim)
        .filter(|selector| !selector.is_empty() && is_chat_selector(selector) == chat)
        .collect::<Vec<_>>()
        .join(",\n")
}

/// Conversation half of each skin under a class such as `.room-skin-breve`, which lets each tab pick
/// its own. High contrast skips `YIELDS_TO_HIGH_CONTRAST`.
pub(super) fn scoped_skins_css(high_contrast: bool) -> String {
    let mut out = String::new();
    for (name, css) in SKINS {
        if high_contrast && YIELDS_TO_HIGH_CONTRAST.contains(name) {
            continue;
        }
        let (chrome, chat) = partition_skin(css);
        // GTK takes a named color from the highest-priority provider that declares it, and this
        // layer is above the dark sheet. The defines are dropped here and come from `palettes_css`.
        let (_, chat) = split_defines(&chat);
        // Control rules go first so that a conversation rule wins a tie.
        let rules = format!("{}{chat}", control_rules(&chrome));
        out.push_str(&scope_css(&rules, &format!(".room-skin-{name}")));
    }
    out
}

/// `@define-color` lines of every bundled skin, one per line. They load for every application
/// skin, as a room can have its own skin.
pub(super) fn palettes_css() -> String {
    SKINS
        .iter()
        .map(|(_, css)| split_defines(&partition_skin(css).0).0)
        .collect()
}

/// Top-level `@define-color` statements in `css`, each on its own line even if it spans several
/// lines, plus the rest of `css`. Comments and blocks go to the rest.
pub(super) fn split_defines(css: &str) -> (String, String) {
    const DEFINE: &str = "@define-color";
    let (mut defines, mut rest) = (String::new(), String::new());
    let mut depth = 0usize;
    let mut at = 0;
    while let Some(c) = css[at..].chars().next() {
        let tail = &css[at..];
        if let Some(body) = tail.strip_prefix("/*") {
            let end = body.find("*/").map_or(css.len(), |end| at + 2 + end + 2);
            rest.push_str(&css[at..end]);
            at = end;
        } else if depth == 0 && tail.starts_with(DEFINE) {
            let end = tail.find(';').map_or(css.len(), |end| at + end + 1);
            let statement: Vec<&str> = css[at..end].split_whitespace().collect();
            defines.push_str(&statement.join(" "));
            defines.push('\n');
            at = end;
        } else {
            match c {
                '{' => depth += 1,
                '}' => depth = depth.saturating_sub(1),
                _ => {}
            }
            rest.push(c);
            at += c.len_utf8();
        }
    }
    (defines, rest)
}

/// Rewrites `css` so each rule applies only under `prefix`. A statement at-rule passes through. A
/// block at-rule keeps its prelude, and its body is rewritten.
pub(super) fn scope_css(css: &str, prefix: &str) -> String {
    let mut out = String::with_capacity(css.len() + css.len() / 4);
    let mut rest = css;
    while !rest.is_empty() {
        // Whitespace and comments belong to no rule and pass through unchanged.
        let Some(start) = rest.find(|c: char| !c.is_whitespace()) else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        if let Some(after) = rest.strip_prefix("/*") {
            let end = after.find("*/").map_or(after.len(), |index| index + 2);
            out.push_str(&rest[..2 + end]);
            rest = &after[end..];
            continue;
        }
        // The prelude runs to the first `{` or `;`, as a statement at-rule has no block.
        let brace = rest.find('{');
        let semicolon = rest.find(';');
        match (brace, semicolon) {
            (Some(brace), Some(semicolon)) if semicolon < brace => {
                out.push_str(&rest[..=semicolon]);
                rest = &rest[semicolon + 1..];
            }
            (None, Some(semicolon)) => {
                out.push_str(&rest[..=semicolon]);
                rest = &rest[semicolon + 1..];
            }
            (Some(brace), _) => {
                let prelude = &rest[..brace];
                let after = &rest[brace + 1..];
                let (body, tail) = split_block(after);
                if prelude.trim_start().starts_with('@') {
                    out.push_str(prelude);
                    out.push('{');
                    out.push_str(&scope_css(body, prefix));
                } else {
                    out.push_str(&scope_selectors(prelude, prefix));
                    out.push('{');
                    out.push_str(body);
                }
                out.push('}');
                rest = tail;
            }
            (None, None) => {
                out.push_str(rest);
                break;
            }
        }
    }
    out
}

// Splits `after` (the text just inside a `{`) into the body of that block and whatever follows its
// matching `}`. An unbalanced block takes the rest.
fn split_block(after: &str) -> (&str, &str) {
    let mut depth = 1usize;
    for (index, character) in after.char_indices() {
        match character {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return (&after[..index], &after[index + 1..]);
                }
            }
            _ => {}
        }
    }
    (after, "")
}

fn scope_selectors(prelude: &str, prefix: &str) -> String {
    let scoped: Vec<String> = prelude
        .split(',')
        .map(|selector| {
            let trimmed = selector.trim();
            if trimmed.is_empty() {
                return String::new();
            }
            format!("{prefix} {trimmed}")
        })
        .filter(|selector| !selector.is_empty())
        .collect();
    format!(
        "{}
",
        scoped.join(
            ",
"
        )
    )
}

#[cfg(test)]
mod tests {
    use super::super::sheets::{skin_css, SKIN_IDS};

    #[test]
    fn css_items_skip_comments() {
        use super::CssItem;
        let css = "/* a */ @define-color x #fff;\n.a { color: red; }\n@media (x) { .b { margin: 0; } }\ntail";
        let items: Vec<CssItem<'_>> = super::css_items(css).collect();
        assert_eq!(
            items,
            [
                CssItem::Statement("@define-color x #fff;"),
                CssItem::Block {
                    prelude: ".a ",
                    body: " color: red; "
                },
                CssItem::Block {
                    prelude: "@media (x) ",
                    body: " .b { margin: 0; } "
                },
            ]
        );
    }

    #[test]
    fn scope_css_prefixes_every_rule() {
        let scoped = super::scope_css(
            "@define-color warm #ead9bd;\n.a, .b { color: @warm; }\n",
            ".room-skin-breve",
        );
        assert!(
            scoped.contains("@define-color warm #ead9bd;"),
            "global color: {scoped}"
        );
        assert!(scoped.contains(".room-skin-breve .a"), "{scoped}");
        assert!(scoped.contains(".room-skin-breve .b"), "{scoped}");
        assert!(scoped.contains("color: @warm;"), "{scoped}");
        // A bare selector would style every room.
        assert!(!scoped.contains("\n.a"), "{scoped}");
    }

    #[test]
    fn scope_keeps_comments_and_media() {
        let scoped = super::scope_css(
            "/* a note */\n@media (min-width: 100px) { .a { color: red; } }\n",
            ".x",
        );
        assert!(scoped.contains("/* a note */"), "{scoped}");
        assert!(scoped.contains("@media (min-width: 100px)"), "{scoped}");
        assert!(scoped.contains(".x .a"), "{scoped}");
    }

    #[test]
    fn bundled_skins_split_without_loss() {
        for (name, css) in super::SKINS {
            let (chrome, chat) = super::partition_skin(css);
            for selector in selectors_of(css) {
                let in_chrome = selectors_of(&chrome).contains(&selector);
                let in_chat = selectors_of(&chat).contains(&selector);
                assert!(
                    in_chrome != in_chat,
                    "{name} {selector:?}: {} sides",
                    if in_chrome { "both" } else { "no" }
                );
                assert_eq!(
                    in_chat,
                    super::is_chat_selector(&selector),
                    "{name}: {selector:?} wrong side"
                );
            }
            assert!(!chrome.is_empty(), "{name}: chrome empty");
            assert!(!chat.is_empty(), "{name}: conversation empty");
        }
    }

    #[test]
    fn mixed_group_reaches_both_halves() {
        let (chrome, chat) = super::partition_skin(
            ".roster-list,\n.message-list,\n.space-view,\n.home-page { background-color: red; }\n",
        );
        assert!(chrome.contains(".roster-list"), "{chrome}");
        assert!(chrome.contains(".space-view"), "{chrome}");
        assert!(chrome.contains(".home-page"), "{chrome}");
        assert!(!chrome.contains(".message-list"), "{chrome}");
        assert_eq!(chat.matches(".message-list").count(), 1, "{chat}");
        assert!(!chat.contains(".roster-list"), "{chat}");
        assert!(chrome.contains("background-color: red"), "{chrome}");
        assert!(chat.contains("background-color: red"), "{chat}");
    }

    // Hand-written selectors, to catch a token change that moves buddy-list rules into a
    // conversation or timeline rules into the chrome.
    #[test]
    fn named_selectors_split_by_half() {
        for selector in [
            ".message-list",
            ".message-row",
            ".style-bubbles .msg-body:not(.media-caption)",
            ".message-row.from-me .msg-body",
            ".composer",
            ".composer-input:focus-within",
            ".reaction",
            ".url-preview > box",
            ".date-divider",
            ".code-scroller",
            ".state-line",
            ".tech-summary",
            ".poll",
            ".receipt-avatar",
            ".reply-quote",
        ] {
            assert!(
                super::is_chat_selector(selector),
                "{selector} not conversation"
            );
        }
        for selector in [
            ".roster-list",
            ".spaces-rail button",
            ".home-page",
            ".tabbar tabbox",
            ".tabbar tab:checked",
            "headerbar",
            ".identity-card",
            ".navigation-sidebar row:selected",
            ".space-badge",
            ".roster-section",
            ".unread-badge",
            ".breve-welcome",
            "paned > separator",
            "tooltip",
            ".presence.offline",
            "button.suggested-action",
        ] {
            assert!(
                !super::is_chat_selector(selector),
                "{selector} is conversation"
            );
        }
    }

    #[test]
    fn named_color_reaches_both_halves() {
        let (chrome, chat) = super::partition_skin(
            "@define-color warm #ead9bd;\n             @media (min-width: 100px) { .roster-list { color: red; } .msg-body { color: blue; } }\n",
        );
        assert!(chrome.contains("@define-color warm #ead9bd;"), "{chrome}");
        assert!(chat.contains("@define-color warm #ead9bd;"), "{chat}");
        assert!(chrome.contains("@media (min-width: 100px)"), "{chrome}");
        assert!(chrome.contains(".roster-list"), "{chrome}");
        assert!(!chrome.contains(".msg-body"), "{chrome}");
        assert!(chat.contains("@media (min-width: 100px)"), "{chat}");
        assert!(chat.contains(".msg-body"), "{chat}");
        assert!(!chat.contains(".roster-list"), "{chat}");
    }

    #[test]
    fn empty_half_no_at_rule() {
        let (chrome, chat) =
            super::partition_skin("@media (min-width: 100px) { .msg-body { color: blue; } }\n");
        assert!(chrome.trim().is_empty(), "{chrome}");
        assert!(chat.contains(".msg-body"), "{chat}");
    }

    #[test]
    fn palettes_stay_off_room_sheet() {
        assert!(!super::scoped_skins_css(false).contains("@define-color"));
        let palettes = super::palettes_css();
        for (name, css) in super::SKINS {
            for line in css.lines().filter(|l| l.starts_with("@define-color")) {
                assert!(palettes.contains(line.trim()), "{name}: {line}");
            }
        }
        assert!(!palettes.contains('{'), "palette has no rule");
    }

    // The header bar and window controls stay chrome.
    #[test]
    fn aero_room_styles_controls() {
        let scoped = selectors_of(&super::scoped_skins_css(false));
        let has = |selector: &str| scoped.iter().any(|s| s == selector);
        for present in [
            ".room-skin-aero button",
            ".room-skin-aero headerbar button",
            ".room-skin-aero entry",
            ".room-skin-aero switch > slider",
        ] {
            assert!(has(present), "{present} is missing");
        }
        for absent in [
            ".room-skin-aero headerbar",
            ".room-skin-aero windowcontrols > button.image-button",
            ".room-skin-aero .spaces-rail",
        ] {
            assert!(!has(absent), "{absent} is scoped");
        }
    }

    #[test]
    fn glass_off_under_high_contrast() {
        let hc = super::scoped_skins_css(true);
        assert!(!hc.contains(".room-skin-aero"));
        assert!(hc.contains(".room-skin-breve"));
    }

    #[test]
    fn aero_stock_controls_are_chrome() {
        let (chrome, chat) = super::partition_skin(include_str!("../skins/aero.css"));
        for selector in [
            "tabbar:not(.inline) .box",
            "windowcontrols > button.image-button",
            "switch > slider",
        ] {
            assert!(
                selectors_of(&chrome).iter().any(|s| s == selector),
                "{selector} not chrome"
            );
            assert!(!selectors_of(&chat).iter().any(|s| s == selector));
        }
    }

    #[test]
    fn window_sheet_no_chat_rule() {
        for id in SKIN_IDS {
            let chrome = skin_css(id, false);
            for selector in selectors_of(&chrome) {
                assert!(
                    !super::is_chat_selector(&selector),
                    "{id}: {selector:?} leaked"
                );
            }
        }
    }

    // Selectors of `css`, trimmed. Descends into at-rule bodies (skins nest only `@media`).
    fn selectors_of(css: &str) -> Vec<String> {
        let mut found = Vec::new();
        let stripped = strip_comments(css);
        let mut rest = stripped.as_str();
        while let Some(brace) = rest.find('{') {
            // A statement (`@define-color …;`) ends at its `;` and isn't part of the next prelude.
            let prelude = rest[..brace]
                .rsplit(['}', ';'])
                .next()
                .unwrap_or_default()
                .trim();
            let (body, tail) = super::split_block(&rest[brace + 1..]);
            if prelude.starts_with('@') {
                found.extend(selectors_of(body));
            } else {
                found.extend(
                    prelude
                        .split(',')
                        .map(|selector| selector.trim().to_owned())
                        .filter(|selector| !selector.is_empty()),
                );
            }
            rest = tail;
        }
        found
    }

    fn strip_comments(css: &str) -> String {
        let mut out = String::with_capacity(css.len());
        let mut rest = css;
        while let Some(open) = rest.find("/*") {
            out.push_str(&rest[..open]);
            let after = &rest[open + 2..];
            rest = after.find("*/").map_or("", |close| &after[close + 2..]);
        }
        out.push_str(rest);
        out
    }

    #[test]
    fn every_bundled_skin_scopes_cleanly() {
        let scoped = super::scoped_skins_css(false);
        for (name, css) in super::SKINS {
            let class = format!(".room-skin-{name}");
            assert!(scoped.contains(&class), "{name} is missing");
            let (_, chat) = super::partition_skin(css);
            let before = chat.matches('{').count();
            let after = super::scope_css(&chat, &class).matches('{').count();
            assert_eq!(before, after, "{name} block count");
        }
    }

    #[test]
    fn multiline_define_joins_to_one_line() {
        let css = "@define-color a #fff;\n@define-color b\n  mix(#000, #fff, 0.5);\n\
                   /* @define-color c red; */\n.x { color: @b; }\n";
        let (defines, rest) = super::split_defines(css);
        assert_eq!(
            defines,
            "@define-color a #fff;\n@define-color b mix(#000, #fff, 0.5);\n"
        );
        assert!(!rest.contains("mix("), "{rest}");
        assert!(rest.contains("/* @define-color c red; */"));
        assert!(rest.contains(".x { color: @b; }"));
    }

    // GTK drops a rule it can't read. Only a parsing error reveals it.
    #[test]
    fn per_room_sheet_parses() {
        skip_without_gtk!();
        let provider = gtk::CssProvider::new();
        let errors = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let seen = std::rc::Rc::clone(&errors);
        provider.connect_parsing_error(move |_, section, error| {
            seen.borrow_mut()
                .push(format!("{}: {error}", section.to_str()));
        });
        provider.load_from_string(&format!(
            "{}{}",
            super::scoped_skins_css(false),
            include_str!("../style-tint.css")
        ));
        assert!(errors.borrow().is_empty(), "{:?}", errors.borrow());
    }

    #[test]
    fn each_skin_halves_parse() {
        skip_without_gtk!();
        for id in SKIN_IDS {
            let provider = gtk::CssProvider::new();
            let errors = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
            let seen = std::rc::Rc::clone(&errors);
            provider.connect_parsing_error(move |_, section, error| {
                seen.borrow_mut()
                    .push(format!("{}: {error}", section.to_str()));
            });
            provider.load_from_string(&skin_css(id, false));
            assert!(errors.borrow().is_empty(), "{id}: {:?}", errors.borrow());
        }
    }
}
