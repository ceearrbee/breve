// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Sorts the entries of a review by age, newest last. An entry's age is the time of the last commit that
//! changed a line holding it (`git blame -w`); an entry in several places takes its newest place.

use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

use crate::po::{references, Reference};

const UNCOMMITTED: i64 = i64::MAX;

/// `review` with its entries sorted oldest to newest; the header stays first. `time_of` gives the
/// commit time of one place. An uncommitted line is newer than every commit, and an entry with no known
/// time stays at the front. The sort is stable; entries of one age keep catalog order.
pub fn order(review: &str, mut time_of: impl FnMut(&Reference) -> Option<i64>) -> String {
    let blocks: Vec<&str> = review
        .split("\n\n")
        .map(|block| block.trim_matches('\n'))
        .filter(|block| !block.is_empty())
        .collect();
    let Some((header, entries)) = blocks.split_first() else {
        return review.to_owned();
    };
    let mut aged: Vec<(i64, &str)> = entries
        .iter()
        .map(|block| {
            let age = block
                .lines()
                .filter_map(|line| line.strip_prefix("#:"))
                .flat_map(references)
                .filter_map(|reference| time_of(&reference))
                .max()
                .unwrap_or(i64::MIN);
            (age, *block)
        })
        .collect();
    aged.sort_by_key(|(age, _)| *age);
    let mut out = String::with_capacity(review.len());
    out.push_str(header);
    for (_, block) in aged {
        out.push_str("\n\n");
        out.push_str(block);
    }
    out.push('\n');
    out
}

/// The commit time of each line of `file` under `root`, from one `git blame -w --line-porcelain`.
/// Index 0 is line 1. Empty where git can't say, such as an untracked file.
pub fn blame(root: &Path, file: &str) -> Vec<i64> {
    let Ok(output) = Command::new("git")
        .current_dir(root)
        .args(["blame", "-w", "--line-porcelain", "--", file])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    parse_blame(&String::from_utf8_lossy(&output.stdout))
}

fn parse_blame(porcelain: &str) -> Vec<i64> {
    let mut times = Vec::new();
    let mut time = 0;
    let mut uncommitted = false;
    for line in porcelain.lines() {
        if line.starts_with('\t') {
            times.push(if uncommitted { UNCOMMITTED } else { time });
            uncommitted = false;
        } else if let Some(value) = line.strip_prefix("committer-time ") {
            time = value.trim().parse().unwrap_or(0);
        } else if line.starts_with("0000000000000000000000000000000000000000 ") {
            uncommitted = true;
        }
    }
    times
}

pub fn blamer(root: &Path) -> impl FnMut(&Reference) -> Option<i64> + '_ {
    let mut cache: HashMap<String, Vec<i64>> = HashMap::new();
    move |reference| {
        let times = cache
            .entry(reference.file.clone())
            .or_insert_with(|| blame(root, &reference.file));
        times.get(reference.line.checked_sub(1)?).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REVIEW: &str = "msgid \"\"\nmsgstr \"\"\n\"Language: en\\n\"\n\n\
                          #: src/a.rs:1\nmsgid \"New\"\nmsgstr \"New\"\n\n\
                          #: src/a.rs:2\nmsgid \"Old\"\nmsgstr \"Old\"\n\n\
                          #: src/b.rs:1 src/a.rs:3\nmsgid \"Both\"\nmsgstr \"Both\"\n";

    fn times(reference: &Reference) -> Option<i64> {
        match (reference.file.as_str(), reference.line) {
            ("src/a.rs", 1) => Some(300),
            ("src/a.rs", 2) => Some(100),
            ("src/a.rs", 3) => Some(150),
            ("src/b.rs", 1) => Some(200),
            _ => None,
        }
    }

    fn ids(review: &str) -> Vec<String> {
        review
            .lines()
            .filter_map(|line| line.strip_prefix("msgid \""))
            .map(|id| id.trim_end_matches('"').to_owned())
            .collect()
    }

    #[test]
    fn newest_string_comes_last() {
        assert_eq!(ids(&order(REVIEW, times)), ["", "Old", "Both", "New"]);
    }

    #[test]
    fn entry_takes_newest_place() {
        let out = order(REVIEW, times);
        let both = out.find("\"Both\"").unwrap();
        let old = out.find("\"Old\"").unwrap();
        assert!(
            old < both,
            "Both is at 200 through src/b.rs, after Old at 100"
        );
    }

    #[test]
    fn untimed_entry_keeps_catalog_order() {
        let out = order(REVIEW, |_| None);
        assert_eq!(ids(&out), ["", "New", "Old", "Both"]);
    }

    #[test]
    fn second_run_changes_nothing() {
        let once = order(REVIEW, times);
        assert_eq!(order(&once, times), once);
    }

    #[test]
    fn blocks_keep_notes_blank_line() {
        let review = "msgid \"\"\nmsgstr \"\"\n\n#. Rust: in fn a.\n#: src/a.rs:2\nmsgid \"Old\"\nmsgstr \"Old\"\n";
        assert_eq!(order(review, times), review);
    }

    #[test]
    fn uncommitted_line_is_newest() {
        let porcelain = "\
1111111111111111111111111111111111111111 1 1 1\nauthor A\ncommitter-time 100\n\tfirst\n\
0000000000000000000000000000000000000000 2 2 1\nauthor Not Committed Yet\ncommitter-time 999\n\tsecond\n\
1111111111111111111111111111111111111111 3 3\nauthor A\ncommitter-time 100\n\tthird\n";
        assert_eq!(parse_blame(porcelain), vec![100, UNCOMMITTED, 100]);
    }
}
