//! Case-insensitive matching of user input against app data, in pure functions. [`contains`]
//! folds the candidate as it walks it and builds no string per row. [`key`] folds a query.

/// Trims and folds per character, the fold [`starts_with`] applies to candidates.
pub(crate) fn key(text: &str) -> String {
    text.trim().chars().flat_map(fold_char).collect()
}

/// One-character fold used by [`key`] and [`starts_with`] (lower case, single sigma), for
/// callers that walk a candidate themselves.
pub(crate) fn fold_char(c: char) -> impl Iterator<Item = char> {
    c.to_lowercase().map(one_sigma)
}

// Final sigma 'ς' folds to 'σ', so a word folds the same at its end and mid-word.
fn one_sigma(c: char) -> char {
    if c == 'ς' {
        'σ'
    } else {
        c
    }
}

/// `needle` must be folded by [`key`]. An empty needle matches everything.
pub(crate) fn contains(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    haystack
        .char_indices()
        .any(|(at, _)| starts_with(&haystack[at..], needle))
}

/// Like [`contains`] over several haystacks; `needle` must already be folded.
pub(crate) fn any_contains<'a>(haystacks: impl IntoIterator<Item = &'a str>, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    haystacks
        .into_iter()
        .any(|haystack| contains(haystack, needle))
}

/// `needle` must already be folded.
pub(crate) fn starts_with(haystack: &str, needle: &str) -> bool {
    let mut left = haystack.chars().flat_map(fold_char);
    let mut right = needle.chars();
    loop {
        match (left.next(), right.next()) {
            (_, None) => return true,
            (None, Some(_)) => return false,
            (Some(a), Some(b)) if a != b => return false,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{any_contains, contains, key, starts_with};

    #[test]
    fn fold_matches_per_character() {
        for text in ["ΟΔΟΣ οδος", "Straße", "İstanbul", " ÉQUIPE "] {
            let by_char: String = text.trim().chars().flat_map(super::fold_char).collect();
            assert_eq!(key(text), by_char, "{text}");
            assert!(starts_with(text.trim(), &by_char), "{text}");
        }
    }

    #[test]
    fn final_sigma_folds_as_sigma() {
        for (haystack, typed) in [
            ("ΟΔΟΣ", "οδος"),
            ("ΟΔΟΣ", "ΟΔΟΣ"),
            ("οδος", "ΟΔΟΣ"),
            ("οδος", "οδοσ"),
        ] {
            assert!(contains(haystack, &key(typed)), "{haystack} {typed}");
        }
    }

    #[test]
    fn key_is_trimmed_and_folded() {
        assert_eq!(key("  Party Parrot  "), "party parrot");
        assert_eq!(key("PARTY"), "party");
        assert_eq!(key(""), "");
        assert_eq!(key(&key("Mixed Case")), key("Mixed Case"));
    }

    #[test]
    fn contains_ignores_case() {
        assert!(contains("Grinning Face", "grinning"));
        assert!(contains("GRINNING FACE", "face"));
        assert!(contains("grinning face", "g"));
        assert!(contains("anything", ""));
        assert!(!contains("grinning face", "smile"));
        assert!(!contains("ab", "abc"));
    }

    #[test]
    fn contains_folds_non_ascii() {
        assert!(contains("ÉCLAIR", "éclair"));
        assert!(contains("Straße", "stra"));
        assert!(contains("ΣΙΓΜΑ", "σιγμα"));
        // U+0130 folds to two letters, and the rest of the needle still matches.
        assert!(contains("İstanbul", "i\u{307}stanbul"));
    }

    #[test]
    fn contains_matches_folded_copy() {
        let candidates = [
            "Grinning Face",
            "ÉCLAIR",
            "Straße",
            "İstanbul",
            "ΣΙΓΜΑ",
            "report-2026.PDF",
            "",
        ];
        let needles = ["a", "face", "é", "ß", "pdf", "σ", "", "zzz"];
        for candidate in candidates {
            for needle in needles {
                let folded = key(needle);
                assert_eq!(
                    contains(candidate, &folded),
                    candidate.to_lowercase().contains(&folded),
                    "candidate {candidate:?}, needle {needle:?}"
                );
            }
        }
    }

    #[test]
    fn starts_with_ignores_letter_case() {
        assert!(starts_with("Grinning", "grin"));
        assert!(starts_with("grinning", ""));
        assert!(!starts_with("grin", "grinning"));
        assert!(!starts_with("smile", "grin"));
    }

    #[test]
    fn any_contains_checks_row() {
        assert!(any_contains(["report.pdf", "Alice"], "alice"));
        assert!(any_contains(["report.pdf", "Alice"], "pdf"));
        assert!(!any_contains(["report.pdf", "Alice"], "bob"));
        assert!(any_contains(["report.pdf"], ""));
        assert!(any_contains([], ""));
        assert!(!any_contains([], "anything"));
    }
}
