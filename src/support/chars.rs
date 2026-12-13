//! Characters a user can't see that change what they read.

/// Invisible or direction-changing characters: bidi marks, embeddings, overrides and
/// isolates, zero-width characters, the word joiner, BOM, Hangul fillers, and line and
/// paragraph separators (a label breaks on those). A right-to-left override makes
/// `invoice\u{202E}fdp.exe` read as `invoiceexe.pdf`.
pub(crate) fn is_hidden_format(c: char) -> bool {
    matches!(
        c,
        '\u{00ad}'
            | '\u{034f}'
            | '\u{061c}'
            | '\u{115f}'
            | '\u{1160}'
            | '\u{180e}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206f}'
            | '\u{3164}'
            | '\u{feff}'
            | '\u{ffa0}'
            | '\u{fff9}'..='\u{fffb}'
    )
}

/// `text` without control or [hidden format](is_hidden_format) characters, for names that
/// other users chose, such as file names. A joiner stays between two non-ASCII letters
/// (Persian words and emoji sequences need it), judged on the letters that stay. Tag
/// characters stay only in a region flag sequence, and the braille blank only beside braille.
pub(crate) fn visible(text: &str) -> String {
    visible_with_breaks(text, false)
}

/// [`visible`] that keeps line breaks and tabs when `keep_breaks` is set (a topic needs them).
pub(crate) fn visible_with_breaks(text: &str, keep_breaks: bool) -> String {
    let stays = |c: char| {
        (keep_breaks && matches!(c, '\n' | '\t'))
            || (!c.is_control() && (!is_hidden_format(c) || is_joiner(c)))
    };
    let kept = without_stray_tags(text.chars().filter(|&c| stays(c)));
    let kept = between(&kept, is_joiner, |c| !c.is_ascii());
    between(&kept, |c| c == BRAILLE_BLANK, is_braille)
        .into_iter()
        .collect()
}

const BRAILLE_BLANK: char = '\u{2800}';
const FLAG_BASE: char = '\u{1f3f4}';
const TAG_END: char = '\u{e007f}';
// A two-letter region plus up to five subdivision tags.
const FLAG_TAGS_MAX: usize = 7;

fn is_joiner(c: char) -> bool {
    matches!(c, '\u{200c}' | '\u{200d}')
}

fn is_braille(c: char) -> bool {
    ('\u{2801}'..='\u{28ff}').contains(&c)
}

// Drops tag characters except those of a flag: a black flag, 2 to [`FLAG_TAGS_MAX`] tags
// U+E0020 to U+E007E, then the end tag. A longer or unterminated run keeps none.
fn without_stray_tags(chars: impl Iterator<Item = char>) -> Vec<char> {
    let chars: Vec<char> = chars.collect();
    let is_tag = |c: char| ('\u{e0000}'..=TAG_END).contains(&c);
    let mut kept = Vec::with_capacity(chars.len());
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        at += 1;
        if is_tag(c) {
            continue;
        }
        kept.push(c);
        if c != FLAG_BASE {
            continue;
        }
        let spec = chars[at..]
            .iter()
            .take_while(|&&t| ('\u{e0020}'..='\u{e007e}').contains(&t))
            .count();
        if (2..=FLAG_TAGS_MAX).contains(&spec) && chars.get(at + spec) == Some(&TAG_END) {
            kept.extend_from_slice(&chars[at..=at + spec]);
            at += spec + 1;
        }
    }
    kept
}

// Keeps a `glue` character only if the nearest other character on each side satisfies
// `holds`. One pass each way keeps long runs linear.
fn between(chars: &[char], glue: impl Fn(char) -> bool, holds: impl Fn(char) -> bool) -> Vec<char> {
    let mut before = Vec::with_capacity(chars.len());
    let mut last = false;
    for &c in chars {
        before.push(last);
        if !glue(c) {
            last = holds(c);
        }
    }
    let mut after = vec![false; chars.len()];
    let mut next = false;
    for (at, &c) in chars.iter().enumerate().rev() {
        after[at] = next;
        if !glue(c) {
            next = holds(c);
        }
    }
    chars
        .iter()
        .enumerate()
        .filter(|&(at, &c)| !glue(c) || (before[at] && after[at]))
        .map(|(_, &c)| c)
        .collect()
}

/// Longest prefix of at most `max` bytes, cut at a character boundary.
pub(crate) fn byte_prefix(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut at = max;
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    &text[..at]
}

/// Cuts `text` to `max` characters and adds an ellipsis. Remote text is unbounded, so a widget
/// must not take its width from it.
pub(crate) fn clip_text(text: &str, max: usize) -> std::borrow::Cow<'_, str> {
    match text.char_indices().nth(max) {
        None => std::borrow::Cow::Borrowed(text),
        Some((at, _)) => std::borrow::Cow::Owned(format!("{}…", &text[..at])),
    }
}

pub(crate) fn prefix(text: &str, max: usize) -> &str {
    text.char_indices()
        .nth(max)
        .map_or(text, |(at, _)| &text[..at])
}

#[cfg(test)]
mod tests {
    use super::{clip_text, is_hidden_format, prefix};

    #[test]
    fn clip_marks_cut_at_char() {
        assert_eq!(clip_text("short", 16), "short");
        assert_eq!(clip_text("abcdef", 3), "abc…");
        assert_eq!(clip_text("ééééé", 2), "éé…", "whole characters");
        assert_eq!(clip_text("", 0), "");
        assert_eq!(clip_text("a", 0), "…");
    }

    #[test]
    fn visible_name_has_no_override() {
        assert_eq!(super::visible("invoice\u{202E}fdp.exe"), "invoicefdp.exe");
        assert_eq!(super::visible("a\u{7}b\u{200B}c"), "abc");
        assert_eq!(super::visible("می\u{200C}خواهم.pdf"), "می\u{200C}خواهم.pdf");
        assert_eq!(
            super::visible("\u{1F469}\u{200D}\u{1F4BB}"),
            "\u{1F469}\u{200D}\u{1F4BB}"
        );
    }

    #[test]
    fn joiner_beside_dropped_character_goes() {
        assert_eq!(super::visible("a\u{202E}\u{200D}\u{202E}b"), "ab");
        assert_eq!(super::visible("\u{200D}x"), "x", "at the start");
        assert_eq!(
            super::visible("\u{1F469}\u{200D}"),
            "\u{1F469}",
            "at the end"
        );
        assert_eq!(
            super::visible("\u{1F469}\u{202E}\u{200D}\u{1F4BB}"),
            "\u{1F469}\u{200D}\u{1F4BB}"
        );
    }

    #[test]
    fn prefix_is_cut_at_character() {
        let long = "é".repeat(70_000);
        assert_eq!(prefix(&long, 512).chars().count(), 512);
        assert_eq!(prefix("short", 512), "short");
        assert_eq!(prefix("", 512), "");
        assert_eq!(prefix("abc", 0), "");
        assert_eq!(prefix("abc", 3), "abc");
    }

    #[test]
    fn direction_zero_width_hidden() {
        for c in ['\u{202e}', '\u{200b}', '\u{2066}', '\u{feff}', '\u{200f}'] {
            assert!(is_hidden_format(c), "{c:?}");
        }
        for c in ['a', ' ', 'é', 'ש', '\u{1f600}'] {
            assert!(!is_hidden_format(c), "{c}");
        }
    }

    #[test]
    fn filler_leaves_no_blank() {
        use super::visible;
        for c in [
            '\u{3164}', '\u{ffa0}', '\u{115f}', '\u{1160}', '\u{34f}', '\u{180e}', '\u{2028}',
            '\u{2029}',
        ] {
            assert!(is_hidden_format(c), "{c:?}");
            assert_eq!(visible(&format!("a{c}b")), "ab", "{c:?}");
        }
        assert_eq!(visible("\u{3164}\u{3164}"), "");
        assert_eq!(visible("\u{d55c}\u{314e}"), "\u{d55c}\u{314e}");
    }

    #[test]
    fn tag_removed_outside_flag() {
        use super::visible;
        assert_eq!(visible("a\u{e0001}b\u{e0041}c\u{e007f}"), "abc");
        let scotland = "\u{1f3f4}\u{e0067}\u{e0062}\u{e0073}\u{e0063}\u{e0074}\u{e007f}";
        assert_eq!(visible(scotland), scotland);
        assert_eq!(visible(&format!("{scotland}x")), format!("{scotland}x"));
        assert_eq!(visible("\u{1f3f4}\u{e0067}a\u{e0062}"), "\u{1f3f4}a");
        assert_eq!(visible("\u{1f3f4}\u{e0067}\u{e0062}"), "\u{1f3f4}");
    }

    #[test]
    fn flag_tag_run_capped() {
        use super::visible;
        let run: String = std::iter::repeat_n('\u{e0061}', 40).collect();
        assert_eq!(visible(&format!("\u{1f3f4}{run}\u{e007f}x")), "\u{1f3f4}x");
        let eight: String = std::iter::repeat_n('\u{e0061}', 8).collect();
        assert_eq!(visible(&format!("\u{1f3f4}{eight}\u{e007f}")), "\u{1f3f4}");
        let seven: String = std::iter::repeat_n('\u{e0061}', 7).collect();
        let flag = format!("\u{1f3f4}{seven}\u{e007f}");
        assert_eq!(visible(&flag), flag);
    }

    #[test]
    fn braille_blank_between_cells() {
        use super::visible;
        assert_eq!(visible("\u{2800}\u{2800}"), "");
        assert_eq!(visible("a\u{2800}b"), "ab");
        let braille = "\u{2820}\u{2801}\u{2800}\u{2803}";
        assert_eq!(visible(braille), braille);
    }
}
