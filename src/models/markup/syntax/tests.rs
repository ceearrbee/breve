use super::*;

fn span(start: usize, end: usize, color: &str) -> Span {
    Span {
        start,
        end,
        style: Style {
            color: Some(color.to_owned()),
            ..Style::default()
        },
    }
}

fn same(color: &str) -> String {
    color.to_owned()
}

#[test]
fn language_class_names_language() {
    assert_eq!(language_of_class("language-rust").as_deref(), Some("rust"));
    assert_eq!(language_of_class("x language-Go y").as_deref(), Some("go"));
}

#[test]
fn language_names_map_to_ids() {
    assert_eq!(language_of_class("language-py").as_deref(), Some("python3"));
    assert_eq!(language_of_class("language-c++").as_deref(), Some("cpp"));
    assert_eq!(language_of_class("language-bash").as_deref(), Some("sh"));
    assert_eq!(language_of_class("language-cs").as_deref(), Some("c-sharp"));
    assert_eq!(
        language_of_class("language-tsx").as_deref(),
        Some("typescript-jsx")
    );
    assert_eq!(
        language_of_class("language-dockerfile").as_deref(),
        Some("docker")
    );
}

#[test]
fn every_alias_names_known_language() {
    skip_without_gtk!();
    let manager = sourceview::LanguageManager::default();
    for (alias, id) in ALIASES {
        assert!(
            manager.language(id).is_some(),
            "{alias} maps to unknown {id}"
        );
    }
}

#[test]
fn no_language_class_gives_none() {
    assert_eq!(language_of_class(""), None);
    assert_eq!(language_of_class("highlight"), None);
    assert_eq!(language_of_class("language-"), None);
}

#[test]
fn odd_language_class_returns_none() {
    assert_eq!(language_of_class("language-a\"b"), None);
    assert_eq!(language_of_class("language-<b>"), None);
    assert_eq!(
        language_of_class(&format!("language-{}", "a".repeat(33))),
        None
    );
}

#[test]
fn cap_stops_large_long_block() {
    assert!(within_cap("fn main() {}\n"));
    let full = format!("{}\n", "x".repeat(63)).repeat(MAX_BYTES / 64);
    assert!(within_cap(&full));
    assert!(!within_cap(&format!("{full}x")));
    assert!(within_cap(&"\n".repeat(MAX_LINES)));
    assert!(!within_cap(&"a\n".repeat(MAX_LINES + 1)));
}

#[test]
fn cap_stops_one_long_line() {
    assert!(within_cap(&"x".repeat(MAX_LINE_BYTES)));
    assert!(!within_cap(&format!(
        "a\n{}",
        "x".repeat(MAX_LINE_BYTES + 1)
    )));
}

#[test]
fn cap_stops_block_with_nul() {
    assert!(!within_cap("a\0b"));
}

#[test]
fn spans_become_colored_escaped_markup() {
    let code = "let a < b;";
    let markup = colored_markup(code, &[span(0, 3, "#112233"), span(6, 7, "#445566")], same);
    assert_eq!(
        markup,
        "<span foreground=\"#112233\">let</span> a <span foreground=\"#445566\">&lt;</span> b;"
    );
}

#[test]
fn bold_and_italic_become_attributes() {
    let styled = Span {
        start: 0,
        end: 2,
        style: Style {
            color: None,
            bold: true,
            italic: true,
        },
    };
    assert_eq!(
        colored_markup("fn x", &[styled], same),
        "<span weight=\"bold\" style=\"italic\">fn</span> x"
    );
}

#[test]
fn default_style_adds_no_tag() {
    let plain = Span {
        start: 0,
        end: 2,
        style: Style::default(),
    };
    assert_eq!(colored_markup("ab&", &[plain], same), "ab&amp;");
}

#[test]
fn recolor_function_changes_each_color() {
    let markup = colored_markup("ab", &[span(0, 2, "#ffffff")], |_| "#000000".to_owned());
    assert_eq!(markup, "<span foreground=\"#000000\">ab</span>");
}

#[test]
fn bad_span_skipped_text_whole() {
    // "é" is two bytes and a span that ends at 1 splits it. The others overlap, run past
    // the end or are empty.
    let spans = [
        span(0, 1, "#000001"),
        span(0, 2, "#000002"),
        span(1, 2, "#000003"),
        span(2, 2, "#000004"),
        span(2, 9, "#000005"),
        span(3, 4, "#000006"),
    ];
    assert_eq!(
        colored_markup("éab", &spans, same),
        "<span foreground=\"#000002\">é</span>a<span foreground=\"#000006\">b</span>"
    );
}

#[test]
fn no_spans_give_escaped_text() {
    assert_eq!(colored_markup("<a>&", &[], same), "&lt;a&gt;&amp;");
}

#[test]
fn code_sentinel_replaced() {
    let sentinel = crate::models::markup::mention_avatars::SENTINEL;
    let markup = colored_markup(&format!("a{sentinel}b"), &[], same);
    assert!(!markup.contains(sentinel));
}
