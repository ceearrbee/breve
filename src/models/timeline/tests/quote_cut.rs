use super::mapping::{cut, quote_sender};

#[test]
fn cut_respects_graphemes_and_limit() {
    let accented = format!("{}e\u{301}zzz", "a".repeat(9));
    assert_eq!(cut(accented, 10), format!("{}e\u{301}…", "a".repeat(9)));
    let family = format!(
        "{}\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}zz",
        "a".repeat(9)
    );
    assert_eq!(
        cut(family, 10),
        format!(
            "{}\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}…",
            "a".repeat(9)
        )
    );
    assert_eq!(cut("short".to_owned(), 10), "short");
    // One grapheme of 30 000 combining marks is still cut. The limit holds in characters too.
    let cluster = format!("e{}", "\u{301}".repeat(30_000));
    let shown = cut(cluster, 10);
    assert!(shown.ends_with('…'), "the cut shows");
    assert_eq!(shown.chars().count(), 10 * 8 + 1);
}

#[test]
fn quote_sender_skips_long_id() {
    let id = format!("@{}:example.org", "x".repeat(150));
    let shown = quote_sender(id.clone(), true, &id, 100);
    assert!(!shown.contains(" ("), "{shown}");
    assert!(shown.ends_with('…'));
}

#[test]
fn ambiguous_quote_sender_shows_id() {
    let shown = quote_sender("n".repeat(150), true, "@alice:example.org", 100);
    assert!(shown.ends_with("… (@alice:example.org)"), "{shown}");
    assert_eq!(
        quote_sender("Ann".to_owned(), false, "@alice:example.org", 100),
        "Ann"
    );
}
