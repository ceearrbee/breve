//! Quote header in the composer: the sender's name is remote text that joins the user's message.

use crate::chat::helpers::{quote_into, quote_source};

// The header lands in the user's message, so it must hold no `<` (a tag) and no `](` (a link).
#[test]
fn quote_header_has_no_markup() {
    for hostile in [
        "Eve\n> injected line",
        "[Bob](https://matrix.to/#/@target:example.org)",
        "[x](https://evil.example)",
        "<img src=x onerror=y>",
        "a href=\"https://evil.example\"",
        "u",
        "a\r\nb",
    ] {
        let quote = quote_into("", hostile, "hello");
        let lines: Vec<&str> = quote.trim_end().lines().collect();
        assert_eq!(lines.len(), 1, "{hostile:?} made extra lines");
        assert!(lines[0].starts_with("> ‹"), "{hostile:?}: {quote:?}");
        assert!(lines[0].ends_with("› hello"), "{hostile:?}: {quote:?}");
        assert!(
            !lines[0].contains('<'),
            "{hostile:?} wrote a tag: {quote:?}"
        );
        assert!(
            !lines[0].contains("]("),
            "{hostile:?} made a link: {quote:?}"
        );
    }
}

#[test]
fn empty_name_quote_no_header() {
    assert_eq!(quote_into("", "[]()", "hi"), "> hi\n\n");
    assert_eq!(quote_into("", "[]()", ""), ">\n\n");
    assert_eq!(quote_into("", "Ana Lima", "hi"), "> ‹Ana Lima› hi\n\n");
}

// The asterisk is escaped so Markdown doesn't turn "* name action" into a list.
#[test]
fn action_quote_reads_star_name() {
    let (sender, body) = quote_source("Ana Lima", "waves", true);
    assert_eq!(quote_into("", &sender, &body), "> \\* Ana Lima waves\n\n");
    let (sender, body) = quote_source("[]()", "waves", true);
    assert_eq!(quote_into("", &sender, &body), "> \\* waves\n\n");
}

#[test]
fn plain_quote_source_unchanged() {
    assert_eq!(
        quote_source("Ana", "waves", false),
        ("Ana".to_owned(), "waves".to_owned())
    );
}

#[test]
fn action_quote_name_no_markup() {
    for hostile in [
        "Eve\n> injected line",
        "[Bob](https://matrix.to/#/@target:example.org)",
        "<img src=x onerror=y>",
        "a\r\nb",
    ] {
        let (sender, body) = quote_source(hostile, "waves", true);
        let quote = quote_into("", &sender, &body);
        let lines: Vec<&str> = quote.trim_end().lines().collect();
        assert_eq!(lines.len(), 1, "{hostile:?} made extra lines");
        assert!(lines[0].starts_with("> \\* "), "{hostile:?}: {quote:?}");
        assert!(lines[0].ends_with(" waves"), "{hostile:?}: {quote:?}");
        assert!(
            !lines[0].contains('<'),
            "{hostile:?} wrote a tag: {quote:?}"
        );
        assert!(
            !lines[0].contains("]("),
            "{hostile:?} made a link: {quote:?}"
        );
    }
}
