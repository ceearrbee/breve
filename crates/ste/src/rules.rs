// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The word checks that `docs/ste/STYLE.md` lists: filler, Latin abbreviations and British spelling.
//! Every check reads text that [`crate::extract::mask`] already cleaned; code and identifiers never match.

use crate::extract::{mask, Span};

#[derive(Debug, Clone)]
pub struct Finding {
    pub line: usize,
    /// Rule ID: `filler`, `GR-6` (Latin abbreviation) or `1.14` (British spelling).
    pub rule: &'static str,
    pub what: String,
    pub quote: String,
}

struct Banned {
    pattern: &'static str,
    rule: &'static str,
    what: &'static str,
}

const fn ban(pattern: &'static str, rule: &'static str, what: &'static str) -> Banned {
    Banned {
        pattern,
        rule,
        what,
    }
}

// The patterns the checklist searches for. Each is matched on a word boundary;
// "may" does not fire inside "maybe".
const BANNED: &[Banned] = &[
    // GR-6: no Latin abbreviations.
    ban("e.g.", "GR-6", "Latin abbreviation"),
    ban("i.e.", "GR-6", "Latin abbreviation"),
    ban("etc.", "GR-6", "Latin abbreviation"),
    // Filler: a word that carries no fact.
    ban("simply", "filler", "filler"),
    ban("seamlessly", "filler", "filler"),
    ban("effortlessly", "filler", "filler"),
    ban("robust", "filler", "filler"),
    ban("leverage", "filler", "use \"use\""),
    ban("utilize", "filler", "use \"use\""),
    ban("in order to", "filler", "use \"to\""),
    ban("prior to", "filler", "use \"before\""),
    ban("ensure", "filler", "use \"make sure that\""),
    ban("functionality", "filler", "use \"function\" or \"feature\""),
    ban("allows you to", "filler", "use \"you can\""),
    ban("enables you to", "filler", "use \"you can\""),
    ban("due to the fact that", "filler", "use \"because\""),
    ban("in the event that", "filler", "use \"if\""),
    ban("and/or", "filler", "name the choice"),
    // American spelling. An identifier is masked before this runs;
    // `roster-identity-colour` and `set_colour` do not appear here.
    ban("colour", "1.14", "use \"color\""),
    ban("colours", "1.14", "use \"colors\""),
    ban("coloured", "1.14", "use \"colored\""),
    ban("favourite", "1.14", "use \"favorite\""),
    ban("favourites", "1.14", "use \"favorites\""),
    ban("behaviour", "1.14", "use \"behavior\""),
    ban("centre", "1.14", "use \"center\""),
    ban("recognise", "1.14", "use \"recognize\""),
    ban("recognisable", "1.14", "use \"recognizable\""),
    ban("initialise", "1.14", "use \"initialize\""),
    ban("organise", "1.14", "use \"organize\""),
    ban("customise", "1.14", "use \"customize\""),
    ban("cancelled", "1.14", "use \"canceled\""),
];

pub fn check(span: &Span) -> Vec<Finding> {
    let masked = mask(&span.text);
    let lower = masked.to_lowercase();
    banned_findings(span, &lower)
}

fn banned_findings(span: &Span, lower: &str) -> Vec<Finding> {
    BANNED
        .iter()
        .filter(|banned| contains_word(lower, banned.pattern))
        .map(|banned| Finding {
            line: span.line,
            rule: banned.rule,
            what: format!("{}: \"{}\"", banned.what, banned.pattern),
            quote: span.text.clone(),
        })
        .collect()
}

// Whether `haystack` holds `needle` as a word rather than inside one. A pattern that starts or ends
// with punctuation carries its own boundary; only the alphanumeric sides get a check.
fn contains_word(haystack: &str, needle: &str) -> bool {
    let mut from = 0;
    while let Some(at) = haystack[from..].find(needle) {
        let start = from + at;
        let end = start + needle.len();
        let before_ok = needle.starts_with(|c: char| !c.is_alphanumeric())
            || start == 0
            || !haystack[..start]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '\'');
        let after_ok = needle.ends_with(|c: char| !c.is_alphanumeric())
            || end == haystack.len()
            || !haystack[end..]
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric() || c == '\'');
        if before_ok && after_ok {
            return true;
        }
        from = start + 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(text: &str) -> Vec<&'static str> {
        check(&Span {
            line: 1,
            text: text.to_owned(),
            procedural: true,
        })
        .iter()
        .map(|finding| finding.rule)
        .collect()
    }

    #[test]
    fn plain_english_passes() {
        for text in [
            "The app encrypts each message.",
            "You should set up a recovery key; it may take a minute.",
            "It doesn't open if the network is slow.",
            "Run `cargo build --all-features` now.",
        ] {
            assert!(rules(text).is_empty(), "{text}: {:?}", rules(text));
        }
    }

    #[test]
    fn latin_abbreviations_are_reported() {
        assert_eq!(rules("Use a skin, e.g. the warm one."), ["GR-6"]);
    }

    #[test]
    fn filler_is_reported() {
        assert_eq!(rules("The list simply opens."), ["filler"]);
    }

    #[test]
    fn british_spelling_is_reported() {
        assert_eq!(rules("Pick a colour."), ["1.14"]);
    }

    #[test]
    fn code_is_masked() {
        assert!(rules("The `set_colour` call runs.").is_empty());
    }

    #[test]
    fn word_boundaries_at_text_ends() {
        assert!(contains_word("simply", "simply"));
        assert!(contains_word("simply open", "simply"));
        assert!(!contains_word("decentre", "centre"));
        assert!(!contains_word("centres", "centre"));
    }
}
