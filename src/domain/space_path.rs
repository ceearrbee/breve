//! Parents of a space, read from the rail order. The hierarchy is depth-first, which makes an
//! entry's parent the last earlier entry with a smaller depth.

/// Returns parents topmost first, or empty for a root or an unknown ID.
pub(crate) fn parents(hierarchy: &[(String, usize)], id: &str) -> Vec<String> {
    let Some(at) = hierarchy.iter().position(|(entry, _)| entry == id) else {
        return Vec::new();
    };
    let mut depth = hierarchy[at].1;
    let mut out = Vec::new();
    for (entry, level) in hierarchy[..at].iter().rev() {
        if depth == 0 {
            break;
        }
        if *level < depth {
            out.push(entry.clone());
            depth = *level;
        }
    }
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::parents;

    fn tree() -> Vec<(String, usize)> {
        [
            ("!games", 0),
            ("!tabletop", 1),
            ("!minis", 2),
            ("!video", 1),
            ("!weekly", 0),
        ]
        .into_iter()
        .map(|(id, depth)| (id.to_owned(), depth))
        .collect()
    }

    #[test]
    fn subspace_lists_parents_from_top() {
        assert_eq!(parents(&tree(), "!minis"), ["!games", "!tabletop"]);
        assert_eq!(parents(&tree(), "!video"), ["!games"]);
    }

    #[test]
    fn root_or_unknown_no_parent() {
        assert!(parents(&tree(), "!weekly").is_empty());
        assert!(parents(&tree(), "!games").is_empty());
        assert!(parents(&tree(), "!gone").is_empty());
        assert!(parents(&[], "!games").is_empty());
    }
}
