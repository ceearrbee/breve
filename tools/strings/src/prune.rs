// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Removes metainfo texts that aren't for translation. The `AppStream` namespace stops the ITS rules, and `xgettext`
//! then takes every text; a second extraction under `po/its/breve-metainfo.its` lists the places to keep.

use std::collections::HashSet;

use crate::po::references;

pub fn prune(catalog: &str, allowed: &str) -> String {
    let keep: HashSet<(String, usize)> =
        reference_lines(allowed).map(|r| (r.file, r.line)).collect();
    let governed: HashSet<&str> = keep.iter().map(|(file, _)| file.as_str()).collect();
    let mut out = String::with_capacity(catalog.len());
    for block in catalog.split_inclusive("\n\n") {
        let refs: Vec<_> = reference_lines(block).collect();
        if refs.is_empty() {
            out.push_str(block);
            continue;
        }
        let refs_len = refs.len();
        let kept: Vec<String> = refs
            .into_iter()
            .filter(|r| {
                !governed.contains(r.file.as_str()) || keep.contains(&(r.file.clone(), r.line))
            })
            .map(|r| format!("{}:{}", r.file, r.line))
            .collect();
        if kept.is_empty() {
            continue;
        }
        if kept.len() == refs_len {
            out.push_str(block);
            continue;
        }
        let mut written = false;
        for line in block.split_inclusive('\n') {
            if line.starts_with("#:") {
                if !written {
                    for place in &kept {
                        out.push_str("#: ");
                        out.push_str(place);
                        out.push('\n');
                    }
                    written = true;
                }
            } else {
                out.push_str(line);
            }
        }
    }
    out
}

fn reference_lines(text: &str) -> impl Iterator<Item = crate::po::Reference> + '_ {
    text.lines()
        .filter_map(|line| line.strip_prefix("#:"))
        .flat_map(references)
}

#[cfg(test)]
mod tests {
    use super::*;

    const META: &str = "data/app.metainfo.xml.in";

    fn catalog() -> String {
        format!(
            "msgid \"\"\nmsgstr \"\"\n\n\
             #: {META}:5 src/about.rs:9\nmsgid \"Breve\"\nmsgstr \"\"\n\n\
             #: {META}:70\nmsgid \"A release note.\"\nmsgstr \"\"\n\n\
             #: {META}:80 src/a.rs:2\nmsgid \"Open\"\nmsgstr \"\"\n\n\
             #: src/b.blp:3\nmsgid \"Close\"\nmsgstr \"\"\n"
        )
    }

    #[test]
    fn metainfo_place_needs_second_extraction() {
        let allowed = format!("#: {META}:5\nmsgid \"Breve\"\nmsgstr \"\"\n");
        let out = prune(&catalog(), &allowed);
        assert!(out.contains(&format!("#: {META}:5 src/about.rs:9\nmsgid \"Breve\"")));
        assert!(
            !out.contains("A release note."),
            "an entry with no place left goes"
        );
        assert!(
            out.contains("#: src/a.rs:2\nmsgid \"Open\""),
            "another file keeps its place"
        );
        assert!(!out.contains(&format!("{META}:80")));
        assert!(out.contains("#: src/b.blp:3\nmsgid \"Close\""));
        assert!(
            out.starts_with("msgid \"\"\nmsgstr \"\"\n\n"),
            "the header stays"
        );
    }

    #[test]
    fn empty_list_changes_nothing() {
        assert_eq!(prune(&catalog(), ""), catalog());
    }
}
