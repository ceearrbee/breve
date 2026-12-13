//! Case-insensitive subsequence matcher for the quick switcher, with bonuses for a prefix,
//! a word boundary and a contiguous run.

#[cfg(test)]
fn fuzzy_score(query: &str, candidate: &str) -> Option<i32> {
    score_folded(&needle_of(query), candidate)
}

fn needle_of(query: &str) -> Vec<char> {
    crate::support::casefold::key(query).chars().collect()
}

// `None` means `needle` is not a subsequence. An empty needle scores 0, and higher is better.
fn score_folded(needle: &[char], candidate: &str) -> Option<i32> {
    if needle.is_empty() {
        return Some(0);
    }
    let cand: Vec<char> = candidate
        .chars()
        .flat_map(crate::support::casefold::fold_char)
        .collect();

    let is_boundary = |i: usize| -> bool {
        if i == 0 {
            return true;
        }
        matches!(cand[i - 1], ' ' | '-' | '_' | ':' | '/' | '.' | '#')
    };

    let mut score = 0i32;
    let mut ni = 0usize;
    let mut prev_match: Option<usize> = None;
    for (i, &c) in cand.iter().enumerate() {
        if ni >= needle.len() {
            break;
        }
        if c == needle[ni] {
            score += 1;
            if is_boundary(i) {
                score += 8; // start-of-word / start-of-string match
            }
            match prev_match {
                Some(prev) if prev + 1 == i => score += 5, // contiguous run
                Some(prev) => score -= i32::try_from(i - prev - 1).unwrap_or(0).min(4), // gap
                None => {}
            }
            prev_match = Some(i);
            ni += 1;
        }
    }
    (ni == needle.len()).then_some(score)
}

/// IDs of the matching `(id, text)` items, best first. An empty query or a tie keeps input order.
pub(crate) fn rank<'a, I>(query: &str, items: I) -> Vec<&'a str>
where
    I: IntoIterator<Item = (&'a str, &'a str)>,
{
    if query.trim().is_empty() {
        return items.into_iter().map(|(id, _)| id).collect();
    }
    let needle = needle_of(query);
    let mut scored: Vec<(&str, i32)> = items
        .into_iter()
        .filter_map(|(id, text)| score_folded(&needle, text).map(|s| (id, s)))
        .collect();
    scored.sort_by_key(|&(_, score)| std::cmp::Reverse(score));
    scored.into_iter().map(|(id, _)| id).collect()
}

#[cfg(test)]
mod tests {
    use super::{fuzzy_score, rank};

    // Final sigma folds the same way in the query and the name.
    #[test]
    fn whole_greek_word_matches() {
        assert!(fuzzy_score("ΟΔΟΣ", "Οδος").is_some());
        assert!(fuzzy_score("φίλος", "ΦΊΛΟΣ").is_some());
    }

    #[test]
    fn fuzzy_ignores_case_rejects_misses() {
        assert_eq!(fuzzy_score("xyz", "General"), None);
        assert!(fuzzy_score("gen", "General").is_some());
        assert!(fuzzy_score("GEN", "general").is_some());
    }

    #[test]
    fn empty_query_matches_neutral() {
        assert_eq!(fuzzy_score("", "anything"), Some(0));
        assert_eq!(fuzzy_score("   ", "anything"), Some(0));
    }

    #[test]
    fn fuzzy_boundary_outranks_midword() {
        let start = fuzzy_score("dev", "dev-team").unwrap();
        let midword = fuzzy_score("dev", "codedev").unwrap();
        assert!(start > midword, "start {start} > midword {midword}");
        let boundary = fuzzy_score("team", "dev-team").unwrap();
        let inside = fuzzy_score("team", "steamboat").unwrap();
        assert!(boundary > inside, "boundary {boundary} > inside {inside}");
    }

    #[test]
    fn empty_rank_keeps_order() {
        let items = vec![
            ("!1", "random chat"),
            ("!2", "development"),
            ("!3", "dev-team"),
        ];
        let ranked = rank("dev", items.clone());
        assert!(ranked.contains(&"!2") && ranked.contains(&"!3"));
        assert!(!ranked.contains(&"!1"), "non-match dropped");
        assert_eq!(rank("", items), ["!1", "!2", "!3"]);
    }
}
