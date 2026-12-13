// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Finds strings that read alike, to keep one wording across the app: the same first word
//! ("Delete Room", "Delete Message") or mostly the same words.

use std::collections::BTreeSet;

const AT_LEAST: f32 = 0.5;

/// Up to `max` entries of `texts` most like `texts[index]`, best first. Placeholders and words
/// under three letters do not count.
pub fn similar(texts: &[&str], index: usize, max: usize) -> Vec<usize> {
    let Some(this) = texts.get(index).map(|text| Words::of(text)) else {
        return Vec::new();
    };
    if this.all.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(f32, usize)> = texts
        .iter()
        .enumerate()
        .filter(|&(other, _)| other != index)
        .filter_map(|(other, text)| {
            let score = this.score(&Words::of(text));
            (score >= AT_LEAST).then_some((score, other))
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().take(max).map(|(_, i)| i).collect()
}

struct Words {
    first: Option<String>,
    count: usize,
    all: BTreeSet<String>,
}

impl Words {
    fn of(text: &str) -> Self {
        let words: Vec<String> = strip_placeholders(text)
            .split(|c: char| !c.is_alphanumeric() && c != '-')
            .filter(|word| word.chars().count() >= 3)
            .map(str::to_lowercase)
            .collect();
        Self {
            first: words.first().cloned(),
            count: words.len(),
            all: words.into_iter().collect(),
        }
    }

    fn score(&self, other: &Self) -> f32 {
        let shared = self.all.intersection(&other.all).count();
        let union = self.all.union(&other.all).count();
        let overlap = if union == 0 {
            0.0
        } else {
            shared as f32 / union as f32
        };
        let same_verb = self.count >= 2 && other.count >= 2 && self.first == other.first;
        if same_verb {
            overlap.max(AT_LEAST)
        } else {
            overlap
        }
    }
}

fn strip_placeholders(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut depth = 0usize;
    for c in text.chars() {
        match c {
            '{' | '<' => depth += 1,
            '}' | '>' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXTS: &[&str] = &[
        "Delete Room",
        "Delete Message",
        "Show the room list",
        "Show the room list now",
        "Quit",
        "",
        "{name} left the room",
        "{other} left the room",
    ];

    #[test]
    fn same_first_word_counts() {
        assert_eq!(similar(TEXTS, 0, 8), vec![1]);
    }

    #[test]
    fn shared_words_rank_best_first() {
        assert_eq!(similar(TEXTS, 2, 8), vec![3]);
    }

    #[test]
    fn placeholders_do_not_count() {
        assert_eq!(similar(TEXTS, 6, 8), vec![7]);
    }

    #[test]
    fn unlike_text_has_none() {
        assert!(similar(TEXTS, 4, 8).is_empty());
        assert!(similar(TEXTS, 5, 8).is_empty());
        assert!(similar(TEXTS, 99, 8).is_empty());
        assert!(!similar(TEXTS, 0, 8).contains(&0));
    }

    #[test]
    fn max_limits_list() {
        let many = ["Open the file"; 5];
        assert_eq!(similar(&many, 0, 2), vec![1, 2]);
    }
}
