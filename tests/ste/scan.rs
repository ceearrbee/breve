// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Which files each tier covers, and how to read them. A clean tier is added to
//! [`Tier::enforced`] so it stays clean.

use std::path::{Path, PathBuf};

use ste::extract::{self, Kind, Span};
use ste::rules::{self, Finding};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tier {
    Strings,
    Metadata,
    Help,
    Docs,
}

impl Tier {
    pub(crate) const ALL: [Self; 4] = [Self::Strings, Self::Metadata, Self::Help, Self::Docs];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Strings => "strings",
            Self::Metadata => "metadata",
            Self::Help => "help",
            Self::Docs => "docs",
        }
    }

    /// Whether a violation in this tier fails the gate; set `true` once the tier is clean.
    pub(crate) const fn enforced(self) -> bool {
        match self {
            Self::Strings | Self::Metadata | Self::Help | Self::Docs => true,
        }
    }

    pub(crate) fn findings(self) -> Vec<(String, Vec<Finding>)> {
        let canonical = ste::canonical::load(Path::new("docs/ste/canonical.txt"));
        let mut out = Vec::new();
        for path in self.files() {
            let Ok(source) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Some(kind) = Kind::of(&path.to_string_lossy()) else {
                continue;
            };
            let findings: Vec<Finding> = extract::spans(kind, &source)
                .iter()
                .filter(|span| self.covers(kind, span))
                .filter(|span| !canonical.contains(&span.text))
                .flat_map(rules::check)
                .collect();
            if !findings.is_empty() {
                out.push((display(&path), findings));
            }
        }
        out.sort_by(|left, right| left.0.cmp(&right.0));
        out
    }

    // Whether `span` is in this tier. Rust and Blueprint count only [`Span::procedural`] strings.
    fn covers(self, kind: Kind, span: &Span) -> bool {
        match self {
            // A blueprint file holds both `_()` strings and `//` comments.
            Self::Strings => matches!(kind, Kind::Rust | Kind::Blueprint) && span.procedural,
            // The two Markdown files (changelog, feature list) feed the metainfo notes and About.
            Self::Metadata => matches!(
                kind,
                Kind::Metainfo | Kind::Desktop | Kind::Markdown | Kind::Gschema
            ),
            Self::Help => kind == Kind::Mallard,
            Self::Docs => kind == Kind::Markdown,
        }
    }

    fn files(self) -> Vec<PathBuf> {
        match self {
            Self::Strings => walk(Path::new("src"), &["rs", "blp"]),
            Self::Metadata => {
                let mut files = walk(Path::new("data"), &["in", "gschema.xml"]);
                files.extend(PRODUCT_TEXT.iter().map(PathBuf::from));
                files
            }
            Self::Help => walk(Path::new("help"), &["page"]),
            Self::Docs => {
                let mut files = walk(Path::new("docs"), &["md"]);
                files.extend(ROOT_DOCS.iter().map(PathBuf::from));
                files
            }
        }
    }
}

const PRODUCT_TEXT: [&str; 2] = ["CHANGELOG.md", "FEATURES.md"];

// Root documents the rewrite covers. A vendored crate's `README.md` is not one of them.
const ROOT_DOCS: [&str; 5] = [
    "CODE_OF_CONDUCT.md",
    "CONTRIBUTING.md",
    "README.md",
    "SECURITY.md",
    "TOOLING.md",
];

const SKIP: [&str; 10] = [
    "_build",
    "_appimage",
    "_flatpak-build",
    "_flatpak-build-aarch64",
    ".flatpak-builder",
    ".pixiewood",
    "target",
    "element-web",
    ".git",
    "node_modules",
];

// Files under `root` with one of `extensions`, minus [`SKIP`]. Directory links aren't followed.
fn walk(root: &Path, extensions: &[&str]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            if !SKIP.contains(&name.as_str()) {
                out.extend(walk(&path, extensions));
            }
        } else if extensions
            .iter()
            .any(|extension| name.ends_with(&format!(".{extension}")))
        {
            out.push(path);
        }
    }
    out
}

fn display(path: &Path) -> String {
    path.strip_prefix("./")
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tier_has_distinct_name() {
        let mut names: Vec<&str> = Tier::ALL.iter().map(|tier| tier.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), Tier::ALL.len());
    }

    #[test]
    fn string_tier_reads_source_files() {
        assert!(!Tier::Strings.files().is_empty());
    }

    #[test]
    fn walk_skips_build_tree() {
        let files = walk(Path::new("."), &["rs"]);
        assert!(
            !files.iter().any(|path| path.starts_with("./_build")),
            "the build tree must not enter the gate"
        );
    }

    // The flatpak-builder ostree cache links to `/run`, and in a toolbox `/run/host` is the host
    // filesystem.
    #[test]
    fn walk_ignores_symlinks() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let outside = tempfile::tempdir().expect("a second temporary directory");
        std::fs::write(outside.path().join("far.rs"), "").expect("a file to find");
        std::os::unix::fs::symlink(outside.path(), root.path().join("link"))
            .expect("a link to a directory");
        assert!(walk(root.path(), &["rs"]).is_empty());
    }

    #[test]
    fn walk_skips_flatpak_cache() {
        assert!(SKIP.contains(&".flatpak-builder"));
    }

    #[test]
    fn own_documents_enter_doc_tier() {
        let files = Tier::Docs.files();
        assert!(files.iter().any(|path| path.ends_with("CONTRIBUTING.md")));
        assert!(
            files
                .iter()
                .all(|path| path.starts_with("docs") || path.parent() == Some(Path::new(""))),
            "only docs/ and the root documents"
        );
    }

    #[test]
    fn canonical_string_exempt() {
        let canonical = ste::canonical::parse("Simply click here\n");
        let span = Span {
            line: 1,
            text: "Simply click here".to_owned(),
            procedural: true,
        };
        assert!(canonical.contains(&span.text));
        assert!(!rules::check(&span).is_empty());
    }
}
