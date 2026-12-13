// Maps a word the user types to the Breve words it finds.
const OTHER_WORDS: &[(&str, &[&str])] = &[
    ("dark", &["style", "color"]),
    ("light", &["style", "color"]),
    ("theme", &["skin", "style"]),
    ("colour", &["color"]),
    ("font", &["face", "text"]),
    ("zoom", &["size"]),
    ("scale", &["size"]),
    ("sound", &["cue"]),
    ("audio", &["cue", "sound"]),
    ("ping", &["mention", "notification"]),
    ("alert", &["notification"]),
    ("mute", &["notification"]),
    ("dnd", &["do not disturb"]),
    ("spell", &["spelling", "spellcheck"]),
    ("enter", &["send"]),
    ("emoji", &["emoji", "reaction"]),
    ("gif", &["gif", "klipy", "giphy"]),
    ("tray", &["background", "close"]),
    ("startup", &["start"]),
    ("clock", &["time"]),
    ("receipt", &["read"]),
    ("typing", &["typing"]),
    ("exif", &["picture details"]),
    ("gps", &["picture details", "position"]),
    ("location", &["position", "picture details"]),
    ("preview", &["preview"]),
    ("avatar", &["picture"]),
    ("photo", &["picture"]),
    ("log", &["diagnostics"]),
    ("debug", &["diagnostics"]),
];

fn needles(query: &str) -> Vec<String> {
    let query = crate::support::casefold::key(query.trim());
    if query.is_empty() {
        return Vec::new();
    }
    let mut found = vec![query.clone()];
    for (word, others) in OTHER_WORDS {
        if query == *word || (query.len() >= 3 && word.starts_with(query.as_str())) {
            found.extend(others.iter().map(|other| (*other).to_owned()));
        }
    }
    found
}

/// 3 when the title starts with `query`, 2 when the title contains it, 1 when the subtitle
/// contains it or one of its synonyms. `None` for no match.
pub(crate) fn score(query: &str, title: &str, subtitle: &str) -> Option<u8> {
    let needles = needles(query);
    let (first, others) = needles.split_first()?;
    let title = crate::support::casefold::key(title);
    let subtitle = crate::support::casefold::key(subtitle);
    if title.starts_with(first.as_str()) {
        Some(3)
    } else if title.contains(first.as_str()) {
        Some(2)
    } else if subtitle.contains(first.as_str())
        || others
            .iter()
            .any(|other| title.contains(other.as_str()) || subtitle.contains(other.as_str()))
    {
        Some(1)
    } else {
        None
    }
}

/// Indexes of matching `rows` (title, subtitle), best first. Equal matches keep page order.
pub(crate) fn rank(query: &str, rows: &[(String, String)]) -> Vec<usize> {
    let mut found: Vec<(u8, usize)> = rows
        .iter()
        .enumerate()
        .filter_map(|(index, (title, subtitle))| {
            score(query, title, subtitle).map(|score| (score, index))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    found.into_iter().map(|(_, index)| index).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<(String, String)> {
        [
            ("Color scheme", "Follow the system, or always light or dark"),
            (
                "Send read receipts",
                "Let others see that you read their messages",
            ),
            ("Remove picture details", "Breve removes the position"),
            ("Message sound", "A cue for a new message"),
        ]
        .iter()
        .map(|(t, s)| ((*t).to_owned(), (*s).to_owned()))
        .collect()
    }

    #[test]
    fn title_match_before_subtitle_match() {
        assert_eq!(score("color", "Color scheme", ""), Some(3));
        assert_eq!(score("scheme", "Color scheme", ""), Some(2));
        assert_eq!(
            score("system", "Color scheme", "Follow the system"),
            Some(1)
        );
        assert_eq!(score("nothing", "Color scheme", "Follow the system"), None);
        assert_eq!(
            score("  ", "Color scheme", ""),
            None,
            "empty query finds nothing"
        );
    }

    #[test]
    fn synonym_finds_row() {
        assert_eq!(rank("dark", &rows()), vec![0]);
        assert_eq!(rank("gps", &rows()), vec![2]);
        assert_eq!(rank("audio", &rows()), vec![3]);
        assert_eq!(rank("RECEIPT", &rows()), vec![1], "case does not count");
    }

    #[test]
    fn best_match_is_first() {
        let found = rank("message", &rows());
        assert_eq!(found[0], 3, "title starts with word");
        assert!(found.contains(&1), "subtitle holds it");
    }
}
